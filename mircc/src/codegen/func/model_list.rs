//! Code generation for `ModelList<M>` (staged and live) and dynamic model
//! handles (items owned by a `ModelList` and models owned by them).

use miril::hir::DefId;
use miril::thir::{AdtKind, Expr, ExprKind, Ty};

use super::super::ConstSlot;
use super::super::ops::{self, ArithOp, CmpOp, Inst, NumKind, Op};
use super::{FnCx, Place, R};

/// `CollectionError::Capacity` discriminant.
const ERR_CAPACITY: u32 = 0;
/// `CollectionError::Index` discriminant.
const ERR_INDEX: u32 = 3;

impl FnCx<'_, '_> {
    /// Push the 1-slot runtime handle of a model expression (`singleton` via
    /// `ReadModelBinding`, `dynamic` via its local handle or `Model::child`).
    pub(super) fn emit_model_handle(&mut self, e: &Expr) -> R {
        if let Some(adt) = self.model_of(e) {
            let slots = self.m.model_slots(adt).ok_or("model without a schema")?;
            if !slots.dynamic {
                let selector = slots.selector;
                self.model_effects(e)?;
                self.m.module.row_access = self
                    .m
                    .module
                    .row_access
                    .union(mirvm::format::CapabilityMask::ECS_SYSTEMS);
                return self.emit(
                    Inst::new(Op::ReadModelBinding, 0, u16::from(selector)),
                    0,
                    1,
                );
            }
        }
        match &e.kind {
            ExprKind::Deref(inner) | ExprKind::Ref(_, inner) => self.emit_model_handle(inner),
            ExprKind::Field(base, i) if self.model_of(base).is_some() => {
                let parent = self.model_of(base).ok_or("not a model")?;
                let child_idx = self
                    .m
                    .model_slots(parent)
                    .and_then(|s| s.children.get(*i as usize).copied().flatten())
                    .ok_or_else(|| {
                        format!(
                            "field #{i} of model `{}` is not an owned child model",
                            self.m.adt_name(parent)
                        )
                    })?;
                self.emit_model_handle(base)?;
                self.push_u32(u32::from(child_idx))?;
                self.intrinsic("Model::child", 2, 1)
            }
            ExprKind::Local(id) => {
                let (off, _) = self.local(*id)?;
                self.load_local(off, 1)
            }
            _ => self.expr_body(e),
        }
    }

    /// Dynamic model selector (`0x80 | local_idx`) for field reads/writes on a
    /// dynamic model expression `base`.
    pub(super) fn dynamic_selector(&mut self, base: &Expr) -> R<u8> {
        let mut cur = base;
        while let ExprKind::Deref(inner) | ExprKind::Ref(_, inner) = &cur.kind {
            cur = inner;
        }
        if let ExprKind::Local(id) = cur.kind {
            let (off, _) = self.local(id)?;
            if off < 127 {
                return Ok(0x80 | (off as u8));
            }
        }
        self.emit_model_handle(base)?;
        let slot = if self.next_local.get() < 127 {
            self.alloc_temp(1)?
        } else if let Some(ds) = self.dyn_scratch {
            ds
        } else {
            return Err(
                "dynamic model handle local slot exceeds 126; simplify the function".into(),
            );
        };
        self.store_local(slot, 1)?;
        Ok(0x80 | (slot as u8))
    }

    /// Whether `adt` or any single owned child model beneath it owns a
    /// `ModelList` field.
    pub(super) fn model_has_nested_lists(&self, adt: DefId) -> bool {
        let Some(ms) = self.m.model_slots(adt) else {
            return false;
        };
        let declared = self.m.adt_field_count(adt);
        for i in 0..declared {
            if ms.children.get(i).copied().flatten().is_none() {
                continue;
            }
            match self.m.adt_field_ty(adt, i as u32) {
                Some(Ty::ModelList(..) | Ty::ModelMap(..) | Ty::ModelSet(..)) => return true,
                Some(Ty::Adt(child)) if self.model_has_nested_lists(child) => return true,
                _ => {}
            }
        }
        false
    }

    /// Populate all owned `ModelList` fields of `adt` (and recursively of any
    /// dynamic single owned child models) from the staged struct at
    /// `staged_local` onto the live instance handle at `handle_local`.
    pub(super) fn populate_nested_lists(
        &mut self,
        adt: DefId,
        handle_local: u16,
        staged_local: u16,
        recurse_owned_children: bool,
    ) -> R {
        let ms = self
            .m
            .model_slots(adt)
            .ok_or("model without a schema")?
            .clone();
        let ty = Ty::Adt(adt);
        let declared = self.m.adt_field_count(adt);
        for i in 0..declared {
            let Some(child_idx) = ms.children.get(i).copied().flatten() else {
                continue;
            };
            let fty = self
                .m
                .adt_field_ty(adt, i as u32)
                .ok_or("model field out of range")?;
            let off = self.m.layout.field_offset(&ty, 0, i as u32)?;
            match fty {
                Ty::ModelList(item_ty, _) => {
                    self.populate_model_list(
                        handle_local,
                        child_idx,
                        &item_ty,
                        staged_local + off,
                    )?;
                }
                Ty::ModelMap(key_ty, item_ty, _) => {
                    self.populate_model_map(
                        handle_local,
                        child_idx,
                        &key_ty,
                        &item_ty,
                        staged_local + off,
                    )?;
                }
                Ty::ModelSet(key_ty, _) => {
                    self.populate_model_set(handle_local, child_idx, &key_ty, staged_local + off)?;
                }
                Ty::Adt(child_adt)
                    if recurse_owned_children && self.model_has_nested_lists(child_adt) =>
                {
                    self.load_local(handle_local, 1)?;
                    self.push_u32(u32::from(child_idx))?;
                    self.intrinsic("Model::child", 2, 1)?;
                    let t_child = self.alloc_temp(1)?;
                    self.store_local(t_child, 1)?;
                    self.populate_nested_lists(child_adt, t_child, staged_local + off, true)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Populate a live `ModelList` (`owner_handle_local`, `child_idx`) from a
    /// staged `ModelList` `(cap, vec)` stored at `staged_list_local`.
    pub(super) fn populate_model_list(
        &mut self,
        owner_handle_local: u16,
        child_idx: u16,
        item_ty: &Ty,
        staged_list_local: u16,
    ) -> R {
        let Ty::Adt(item_adt) = *item_ty else {
            return Err(format!("`ModelList` item `{item_ty}` is not a model"));
        };
        let item_slots = self.slots(item_ty)?;
        let item_model_idx = self
            .m
            .model_slots(item_adt)
            .ok_or("list item model without a schema")?
            .selector;

        // 1. Reserve `cap` slots if `cap > 0`.
        self.load_local(staged_list_local, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Gt, NumKind::U32), 2, 1)?;
        let jmp_no_reserve = self.jump(Op::JumpIfFalse)?;
        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.load_local(staged_list_local, 1)?;
        self.intrinsic("ModelList::reserve", 3, 2)?;
        self.pop_slots(2)?;
        self.patch_here(&[jmp_no_reserve])?;

        // 2. Move each staged element out of `vec` via `Vec::take_at` and push it.
        let t_len = self.alloc_temp(1)?;
        let t_i = self.alloc_temp(1)?;
        let t_elem = self.alloc_temp(item_slots)?;
        self.load_local(staged_list_local + 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;
        self.push_u32(0)?;
        self.store_local(t_i, 1)?;

        let loop_start = self.pc()?;
        self.load_local(t_i, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_done = self.jump(Op::JumpIfFalse)?;

        self.load_local(staged_list_local + 1, 1)?;
        self.load_local(t_i, 1)?;
        self.intrinsic("Vec::take_at", 2, item_slots)?;
        self.store_local(t_elem, item_slots)?;

        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.push_u32(u32::from(item_model_idx))?;
        let pushed = self.push_model_init_fields(item_adt, t_elem)?;
        self.intrinsic("ModelList::try_push", 3 + pushed, 2)?;

        if self.model_has_nested_lists(item_adt) {
            let t_res = self.alloc_temp(2)?;
            self.store_local(t_res, 2)?;
            self.load_local(t_res, 1)?;
            self.push_u32(0)?;
            self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
            let jmp_skip = self.jump(Op::JumpIfFalse)?;
            self.populate_nested_lists(item_adt, t_res + 1, t_elem, true)?;
            self.patch_here(&[jmp_skip])?;
        } else {
            self.pop_slots(2)?;
        }

        self.load_local(t_i, 1)?;
        self.push_u32(1)?;
        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
        self.store_local(t_i, 1)?;
        self.emit(Inst::new(Op::Jump, 0, loop_start), 0, 0)?;
        self.patch_here(&[jmp_done])?;
        Ok(())
    }

    /// Push all VM schema field operands for `adt` (and recursively its single
    /// owned child models in schema order) from the staged struct value stored
    /// at `base_local`. Returns total number of operand slots pushed.
    pub(super) fn push_model_init_fields(&mut self, adt: DefId, base_local: u16) -> R<u16> {
        let ms = self
            .m
            .model_slots(adt)
            .ok_or("model without a schema")?
            .clone();
        let ty = Ty::Adt(adt);
        let declared = self.m.adt_field_count(adt);
        let mut own_pushed = 0u16;
        for i in 0..declared {
            if ms.fields.get(i).copied().flatten().is_none() {
                continue;
            }
            let fty = self
                .m
                .adt_field_ty(adt, i as u32)
                .ok_or("model field out of range")?;
            let off = self.m.layout.field_offset(&ty, 0, i as u32)?;
            let k = self.slots(&fty)?;
            self.load_local(base_local + off, k)?;
            match self.m.field_storage(&fty)? {
                super::super::boundary::FieldStorage::Boxed(
                    super::super::boundary::Repr::Direct,
                )
                | super::super::boundary::FieldStorage::RawSlots(_) => {
                    own_pushed += k;
                }
                super::super::boundary::FieldStorage::Boxed(r) => {
                    self.boxed(&r)?;
                    own_pushed += 1;
                }
            }
        }
        // Pad any trailing watch revision slots with 0 words.
        while own_pushed < ms.schema_field_count {
            self.push_slot(ConstSlot::Word(0))?;
            own_pushed += 1;
        }
        let mut total = own_pushed;
        for i in 0..declared {
            if ms.children.get(i).copied().flatten().is_none() {
                continue;
            }
            let fty = self
                .m
                .adt_field_ty(adt, i as u32)
                .ok_or("model field out of range")?;
            if let Ty::Adt(child_adt) = fty {
                let off = self.m.layout.field_offset(&ty, 0, i as u32)?;
                total += self.push_model_init_fields(child_adt, base_local + off)?;
            }
        }
        Ok(total)
    }

    /// Read a live dynamic model's fields (and owned children/lists) from
    /// `handle_local` into a staged struct value at `dest_local`, cloning any
    /// heap-owned values so they outlive `release_item_slot`.
    pub(super) fn extract_model_value(
        &mut self,
        adt: DefId,
        handle_local: u16,
        dest_local: u16,
    ) -> R {
        let (selector, reload_scratch) = if handle_local < 127 {
            (0x80 | (handle_local as u8), None)
        } else if let Some(ds) = self.dyn_scratch {
            (0x80 | (ds as u8), Some(ds))
        } else {
            return Err(
                "dynamic model handle local slot exceeds 126; simplify the function".into(),
            );
        };
        let ms = self
            .m
            .model_slots(adt)
            .ok_or("model without a schema")?
            .clone();
        let ty = Ty::Adt(adt);
        let declared = self.m.adt_field_count(adt);
        for i in 0..declared {
            let fty = self
                .m
                .adt_field_ty(adt, i as u32)
                .ok_or("model field out of range")?;
            let off = self.m.layout.field_offset(&ty, 0, i as u32)?;
            if let Some(schema_field) = ms.fields.get(i).copied().flatten() {
                if let Some(ds) = reload_scratch {
                    self.load_local(handle_local, 1)?;
                    self.store_local(ds, 1)?;
                }
                let k = self.slots(&fty)?;
                match self.m.field_storage(&fty)? {
                    super::super::boundary::FieldStorage::Boxed(
                        super::super::boundary::Repr::Direct,
                    )
                    | super::super::boundary::FieldStorage::RawSlots(_) => {
                        for j in 0..k {
                            self.emit(
                                Inst::new(Op::ModelLoadFieldUntracked, selector, schema_field + j),
                                0,
                                1,
                            )?;
                        }
                    }
                    super::super::boundary::FieldStorage::Boxed(r) => {
                        self.emit(
                            Inst::new(Op::ModelLoadFieldUntracked, selector, schema_field),
                            0,
                            1,
                        )?;
                        self.unbox(&r)?;
                    }
                }
                self.store_local(dest_local + off, k)?;
                self.clone_heap_fields_in_place(&fty, dest_local + off)?;
            } else if let Some(child_idx) = ms.children.get(i).copied().flatten() {
                match fty {
                    Ty::Adt(child_adt) => {
                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.intrinsic("Model::child", 2, 1)?;
                        let t_child = self.alloc_temp(1)?;
                        self.store_local(t_child, 1)?;
                        self.extract_model_value(child_adt, t_child, dest_local + off)?;
                    }
                    Ty::ModelList(sub_item_ty, _) => {
                        let Ty::Adt(sub_adt) = *sub_item_ty else {
                            return Err(format!("`ModelList` item `{sub_item_ty}` is not a model"));
                        };
                        let sub_slots = self.slots(&sub_item_ty)?;
                        let owns = self.m.layout.owns_heap(&sub_item_ty)?;
                        let aux = if owns {
                            mirvm::heap::VEC_OWNS_ELEMENTS
                        } else {
                            0
                        };
                        // Build staged `(len, vec)` of extracted sub-items.
                        let t_len = self.alloc_temp(1)?;
                        let t_vec = self.alloc_temp(1)?;
                        let t_i = self.alloc_temp(1)?;
                        let t_opt = self.alloc_temp(2)?;
                        let t_sub = self.alloc_temp(sub_slots)?;
                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.intrinsic("ModelList::len", 2, 1)?;
                        self.store_local(t_len, 1)?;
                        self.emit(Inst::new(Op::VecNew, aux, sub_slots), 0, 1)?;
                        self.store_local(t_vec, 1)?;
                        self.push_u32(0)?;
                        self.store_local(t_i, 1)?;

                        let loop_start = self.pc()?;
                        self.load_local(t_i, 1)?;
                        self.load_local(t_len, 1)?;
                        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
                        let jmp_done = self.jump(Op::JumpIfFalse)?;

                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.load_local(t_i, 1)?;
                        self.intrinsic("ModelList::get", 3, 2)?;
                        self.store_local(t_opt, 2)?;

                        self.load_local(t_opt, 1)?;
                        self.push_u32(0)?;
                        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
                        let jmp_skip = self.jump(Op::JumpIfFalse)?;
                        self.extract_model_value(sub_adt, t_opt + 1, t_sub)?;
                        self.load_local(t_vec, 1)?;
                        self.load_local(t_sub, sub_slots)?;
                        self.intrinsic("vec::push_handle", 1 + sub_slots, 0)?;
                        self.patch_here(&[jmp_skip])?;

                        self.load_local(t_i, 1)?;
                        self.push_u32(1)?;
                        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
                        self.store_local(t_i, 1)?;
                        self.emit(Inst::new(Op::Jump, 0, loop_start), 0, 0)?;
                        self.patch_here(&[jmp_done])?;

                        self.load_local(t_len, 1)?;
                        self.store_local(dest_local + off, 1)?;
                        self.load_local(t_vec, 1)?;
                        self.store_local(dest_local + off + 1, 1)?;
                    }
                    Ty::ModelMap(key_ty, sub_item_ty, _) => {
                        let Ty::Adt(sub_adt) = *sub_item_ty else {
                            return Err(format!("`ModelMap` value `{sub_item_ty}` is not a model"));
                        };
                        let key_slots = self.slots(&key_ty)?;
                        let sub_slots = self.slots(&sub_item_ty)?;
                        let pair_ty = Ty::Tuple(vec![(*key_ty).clone(), (*sub_item_ty).clone()]);
                        let pair_slots = key_slots + sub_slots;
                        let owns = self.m.layout.owns_heap(&pair_ty)?;
                        let aux = if owns {
                            mirvm::heap::VEC_OWNS_ELEMENTS
                        } else {
                            0
                        };
                        let t_len = self.alloc_temp(1)?;
                        let t_vec = self.alloc_temp(1)?;
                        let t_i = self.alloc_temp(1)?;
                        let t_kopt = self.alloc_temp(1 + key_slots)?;
                        let t_vopt = self.alloc_temp(2)?;
                        let t_sub = self.alloc_temp(sub_slots)?;
                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.intrinsic("ModelMap::len", 2, 1)?;
                        self.store_local(t_len, 1)?;
                        self.emit(Inst::new(Op::VecNew, aux, pair_slots), 0, 1)?;
                        self.store_local(t_vec, 1)?;
                        self.push_u32(0)?;
                        self.store_local(t_i, 1)?;

                        let loop_start = self.pc()?;
                        self.load_local(t_i, 1)?;
                        self.load_local(t_len, 1)?;
                        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
                        let jmp_done = self.jump(Op::JumpIfFalse)?;

                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.load_local(t_i, 1)?;
                        self.intrinsic("ModelMap::key_at", 3, 1 + key_slots)?;
                        self.store_local(t_kopt, 1 + key_slots)?;

                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.load_local(t_i, 1)?;
                        self.intrinsic("ModelMap::value_at", 3, 2)?;
                        self.store_local(t_vopt, 2)?;

                        self.load_local(t_vopt, 1)?;
                        self.push_u32(0)?;
                        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
                        let jmp_skip = self.jump(Op::JumpIfFalse)?;
                        self.extract_model_value(sub_adt, t_vopt + 1, t_sub)?;
                        self.load_local(t_vec, 1)?;
                        self.load_local(t_kopt + 1, key_slots)?;
                        self.load_local(t_sub, sub_slots)?;
                        self.intrinsic("vec::push_handle", 1 + pair_slots, 0)?;
                        self.patch_here(&[jmp_skip])?;

                        self.load_local(t_i, 1)?;
                        self.push_u32(1)?;
                        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
                        self.store_local(t_i, 1)?;
                        self.emit(Inst::new(Op::Jump, 0, loop_start), 0, 0)?;
                        self.patch_here(&[jmp_done])?;

                        self.load_local(t_len, 1)?;
                        self.store_local(dest_local + off, 1)?;
                        self.load_local(t_vec, 1)?;
                        self.store_local(dest_local + off + 1, 1)?;
                    }
                    Ty::ModelSet(..) => {
                        let t_vec = self.alloc_temp(1)?;
                        self.load_local(handle_local, 1)?;
                        self.push_u32(u32::from(child_idx))?;
                        self.intrinsic("ModelSet::keys", 2, 1)?;
                        self.store_local(t_vec, 1)?;
                        self.load_local(t_vec, 1)?;
                        self.emit(Inst::op(Op::VecLen), 1, 1)?;
                        self.store_local(dest_local + off, 1)?;
                        self.load_local(t_vec, 1)?;
                        self.store_local(dest_local + off + 1, 1)?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Deep-clone any `String` or `Vec` handles inside the value of type `ty`
    /// stored at `local`, so they are owned by the current frame rather than
    /// aliasing a model item slot about to be released.
    fn clone_heap_fields_in_place(&mut self, ty: &Ty, local: u16) -> R {
        if !self.m.layout.owns_heap(ty)? {
            return Ok(());
        }
        match ty {
            Ty::String => {
                self.load_local(local, 1)?;
                self.intrinsic("String::clone", 1, 1)?;
                self.store_local(local, 1)?;
            }
            Ty::Vec(_) => {
                self.load_local(local, 1)?;
                self.intrinsic("Vec::clone", 1, 1)?;
                self.store_local(local, 1)?;
            }
            Ty::Tuple(ts) => {
                let mut off = 0u16;
                for t in ts {
                    self.clone_heap_fields_in_place(t, local + off)?;
                    off += self.slots(t)?;
                }
            }
            Ty::Array(elem, n) => {
                let es = self.slots(elem)?;
                for i in 0..*n {
                    self.clone_heap_fields_in_place(elem, local + (i as u16) * es)?;
                }
            }
            Ty::Option(inner) => {
                self.load_local(local, 1)?;
                self.push_u32(1)?;
                self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
                let jmp = self.jump(Op::JumpIfFalse)?;
                self.clone_heap_fields_in_place(inner, local + 1)?;
                self.patch_here(&[jmp])?;
            }
            Ty::Result(ok, err) => {
                self.load_local(local, 1)?;
                self.push_u32(0)?;
                self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
                let jmp_err = self.jump(Op::JumpIfFalse)?;
                self.clone_heap_fields_in_place(ok, local + 1)?;
                let jmp_done = self.jump(Op::Jump)?;
                self.patch_here(&[jmp_err])?;
                self.clone_heap_fields_in_place(err, local + 1)?;
                self.patch_here(&[jmp_done])?;
            }
            Ty::Adt(def) => {
                let adt = self.m.program().adt(*def).ok_or("unknown ADT")?.clone();
                if adt.kind == AdtKind::Struct {
                    for (i, f) in adt.variants[0].fields.iter().enumerate() {
                        let off = self.m.layout.field_offset(ty, 0, i as u32)?;
                        self.clone_heap_fields_in_place(&f.ty, local + off)?;
                    }
                } else {
                    for (vi, v) in adt.variants.iter().enumerate() {
                        if !v
                            .fields
                            .iter()
                            .any(|f| self.m.layout.owns_heap(&f.ty).unwrap_or(false))
                        {
                            continue;
                        }
                        self.load_local(local, 1)?;
                        self.push_u32(vi as u32)?;
                        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
                        let jmp = self.jump(Op::JumpIfFalse)?;
                        for (fi, f) in v.fields.iter().enumerate() {
                            let off = self.m.layout.field_offset(ty, vi as u32, fi as u32)?;
                            self.clone_heap_fields_in_place(&f.ty, local + off)?;
                        }
                        self.patch_here(&[jmp])?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Convert a VM `(tag, unit_or_enum_err)` on top of the stack into either
    /// `()` (popping both slots) or `Result<(), CollectionError>` (converting
    /// the error payload from `Val::enum_val` to `Val::u32` via
    /// `Op::EnumDiscriminant`).
    pub(super) fn emit_unit_result(&mut self, ret: &Ty) -> R {
        if *ret == Ty::Unit {
            return self.pop_slots(2);
        }
        let t = self.alloc_temp(2)?;
        self.store_local(t, 2)?;
        self.load_local(t, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        let jmp_ok = self.jump(Op::JumpIfFalse)?;
        self.load_local(t + 1, 1)?;
        self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
        self.store_local(t + 1, 1)?;
        self.patch_here(&[jmp_ok])?;
        self.load_local(t, 2)
    }

    /// Emit code for any `ModelList::*` intrinsic (live or staged).
    pub(super) fn model_list_intrinsic(&mut self, name: &str, args: &[Expr], ret: &Ty) -> R {
        match name {
            // ---- Live ModelList operations ----------------------------------
            "ModelList::len" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelList::len", 2, 1)
            }
            "ModelList::items" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelList::items", 2, 1)
            }
            "ModelList::get" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::get", 3, 2)
            }
            "ModelList::get_by_id" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::get_by_id", 3, 2)
            }
            "ModelList::id_of" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::id_of", 3, 2)
            }
            "ModelList::reserve" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::reserve", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::swap" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.expr_n(&args[2], 1)?;
                self.intrinsic("ModelList::swap", 4, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::rotate_left" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::rotate_left", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::clear" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelList::clear", 2, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::retain" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelList::retain", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::move_to" => {
                let t_list = self.alloc_temp(2)?;
                let t_id = self.alloc_temp(1)?;
                let t_idx = self.alloc_temp(1)?;
                let t_opt = self.alloc_temp(2)?;
                self.expr_n(&args[0], 2)?;
                self.store_local(t_list, 2)?;
                self.expr_n(&args[1], 1)?;
                self.store_local(t_id, 1)?;
                self.expr_n(&args[2], 1)?;
                self.store_local(t_idx, 1)?;

                self.load_local(t_list, 2)?;
                self.load_local(t_id, 1)?;
                self.intrinsic("ModelList::get_by_id", 3, 2)?;
                self.store_local(t_opt, 2)?;

                self.load_local(t_list, 2)?;
                self.load_local(t_opt + 1, 1)?;
                self.load_local(t_idx, 1)?;
                self.intrinsic("ModelList::move_to", 4, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelList::try_push" | "ModelList::try_insert" => {
                self.model_list_add(name == "ModelList::try_insert", args, ret)
            }
            "ModelList::remove" => self.model_list_remove(args, ret),

            // ---- Staged ModelList operations (inside `Model::new()`) --------
            "ModelList::staged_new" => {
                let item_ty = match ret {
                    Ty::ModelList(t, _) => t.as_ref(),
                    _ => return Err("`ModelList::new` result is not a `ModelList`".into()),
                };
                let elem = self.slots(item_ty)?;
                let owns = self.m.layout.owns_heap(item_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.push_u32(0)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelList::staged_with_capacity" => {
                let item_ty = match ret {
                    Ty::ModelList(t, _) => t.as_ref(),
                    _ => {
                        return Err("`ModelList::with_capacity` result is not a `ModelList`".into());
                    }
                };
                let elem = self.slots(item_ty)?;
                let owns = self.m.layout.owns_heap(item_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelList::staged_from_vec" => {
                let t_vec = self.alloc_temp(1)?;
                self.expr_n(&args[0], 1)?;
                self.store_local(t_vec, 1)?;
                self.load_local(t_vec, 1)?;
                self.emit(Inst::op(Op::VecLen), 1, 1)?;
                self.load_local(t_vec, 1)
            }
            "ModelList::staged_len" => {
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
                self.emit(Inst::op(Op::VecLen), 1, 1)
            }
            "ModelList::staged_capacity" => {
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)
            }
            "ModelList::staged_reserve" => {
                let t_ref = self.alloc_temp(1)?;
                let t_needed = self.alloc_temp(1)?;
                self.expr_n(&args[0], 1)?;
                self.store_local(t_ref, 1)?;
                self.load_local(t_ref, 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
                self.emit(Inst::op(Op::VecLen), 1, 1)?;
                self.expr_n(&args[1], 1)?;
                self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
                self.store_local(t_needed, 1)?;

                self.load_local(t_needed, 1)?;
                self.load_local(t_ref, 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
                self.emit(ops::cmp(CmpOp::Gt, NumKind::U32), 2, 1)?;
                let jmp_ok = self.jump(Op::JumpIfFalse)?;
                self.load_local(t_ref, 1)?;
                self.load_local(t_needed, 1)?;
                self.emit(Inst::new(Op::RefStore, 1, 0), 2, 0)?;
                self.patch_here(&[jmp_ok])?;

                self.push_u32(0)?;
                self.push_slot(ConstSlot::Unit)
            }
            "ModelList::staged_clear" => {
                self.expr_n(&args[0], 1)?;
                self.ref_add(1)?;
                self.intrinsic("Vec::clear", 1, 0)
            }
            "ModelList::staged_try_push" => self.staged_add(false, args, ret),
            "ModelList::staged_try_insert" => self.staged_add(true, args, ret),
            "ModelList::staged_swap" => self.staged_swap(args),
            "ModelList::staged_rotate_left" => self.staged_rotate_left(args),
            _ => Err(format!("unknown `ModelList` intrinsic `{name}`")),
        }
    }

    fn model_list_add(&mut self, at_index: bool, args: &[Expr], ret: &Ty) -> R {
        let item_arg = if at_index { &args[2] } else { &args[1] };
        let Ty::Adt(item_adt) = item_arg.ty else {
            return Err(format!("`ModelList` item `{}` is not a model", item_arg.ty));
        };
        let item_slots = self.slots(&item_arg.ty)?;
        let ret_slots = self.slots(ret)?;
        let item_model_idx = self
            .m
            .model_slots(item_adt)
            .ok_or("list item model without a schema")?
            .selector;

        let t_list = self.alloc_temp(2)?;
        self.expr_n(&args[0], 2)?;
        self.store_local(t_list, 2)?;
        let t_idx = if at_index {
            let t = self.alloc_temp(1)?;
            self.expr_n(&args[1], 1)?;
            self.store_local(t, 1)?;
            Some(t)
        } else {
            None
        };
        let t_item = self.alloc_temp(item_slots)?;
        self.expr_n(item_arg, item_slots)?;
        self.store_local(t_item, item_slots)?;

        self.load_local(t_list, 2)?;
        if let Some(t) = t_idx {
            self.load_local(t, 1)?;
        }
        self.push_u32(u32::from(item_model_idx))?;
        let pushed = self.push_model_init_fields(item_adt, t_item)?;
        let (intr, base_args) = if at_index {
            ("ModelList::try_insert", 4u16)
        } else {
            ("ModelList::try_push", 3u16)
        };
        self.intrinsic(intr, base_args + pushed, 2)?;

        let t_res = self.alloc_temp(2)?;
        self.store_local(t_res, 2)?;

        let d0 = self.depth;
        self.load_local(t_res, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
        let jmp_err = self.jump(Op::JumpIfFalse)?;

        // Ok path: populate any nested lists on the newly inserted item, then
        // resolve its stable `ModelItemId` via `ModelList::id_of`.
        if self.model_has_nested_lists(item_adt) {
            self.populate_nested_lists(item_adt, t_res + 1, t_item, true)?;
        }
        let t_id_opt = self.alloc_temp(2)?;
        self.load_local(t_list, 2)?;
        self.load_local(t_res + 1, 1)?;
        self.intrinsic("ModelList::id_of", 3, 2)?;
        self.store_local(t_id_opt, 2)?;

        self.push_u32(0)?;
        self.load_local(t_id_opt + 1, 1)?;
        for _ in 2..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done = self.jump(Op::Jump)?;

        // Err path: convert `CollectionError` enum to u32 and return `(err, item)`.
        self.patch_here(&[jmp_err])?;
        self.depth = d0;
        self.push_u32(1)?;
        self.load_local(t_res + 1, 1)?;
        self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
        self.load_local(t_item, item_slots)?;
        for _ in (2 + item_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&[jmp_done])?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn model_list_remove(&mut self, args: &[Expr], ret: &Ty) -> R {
        let is_result = matches!(ret, Ty::Result(..));
        let opt_ty = match ret {
            Ty::Result(ok, _) => ok.as_ref(),
            other => other,
        };
        let item_ty = match opt_ty {
            Ty::Option(inner) => inner.as_ref(),
            _ => return Err(format!("`ModelList::remove` result `{ret}` is not Option")),
        };
        let Ty::Adt(item_adt) = *item_ty else {
            return Err(format!("`ModelList` item `{item_ty}` is not a model"));
        };
        let item_slots = self.slots(item_ty)?;
        let ret_slots = self.slots(ret)?;

        let t_list = self.alloc_temp(2)?;
        let t_id = self.alloc_temp(1)?;
        let t_found = self.alloc_temp(2)?;
        let t_extracted = self.alloc_temp(item_slots)?;
        let t_rm = self.alloc_temp(2)?;

        self.expr_n(&args[0], 2)?;
        self.store_local(t_list, 2)?;
        self.expr_n(&args[1], 1)?;
        self.store_local(t_id, 1)?;

        // 1. Resolve id -> item handle before removing (so we can read fields).
        self.load_local(t_list, 2)?;
        self.load_local(t_id, 1)?;
        self.intrinsic("ModelList::get_by_id", 3, 2)?;
        self.store_local(t_found, 2)?;

        // 2. If found, extract and clone fields before `remove` frees the slot.
        self.load_local(t_found, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        let jmp_not_found = self.jump(Op::JumpIfFalse)?;
        self.extract_model_value(item_adt, t_found + 1, t_extracted)?;
        self.patch_here(&[jmp_not_found])?;

        // 3. Remove from VM list (still runs even if not found, to check handle errors).
        self.load_local(t_list, 2)?;
        self.load_local(t_found + 1, 1)?;
        self.intrinsic("ModelList::remove", 3, 2)?;
        self.store_local(t_rm, 2)?;

        let d0 = self.depth;
        if is_result {
            self.load_local(t_rm, 1)?;
            self.push_u32(0)?;
            self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
            let jmp_err = self.jump(Op::JumpIfFalse)?;

            // Ok(Some(item)) or Ok(None)
            self.load_local(t_rm + 1, 1)?;
            let jmp_none = self.jump(Op::JumpIfFalse)?;
            self.push_u32(0)?; // Result::Ok
            self.push_u32(1)?; // Option::Some
            self.load_local(t_extracted, item_slots)?;
            for _ in (2 + item_slots)..ret_slots {
                self.push_slot(ConstSlot::Unit)?;
            }
            let jmp_done_1 = self.jump(Op::Jump)?;

            self.patch_here(&[jmp_none])?;
            self.depth = d0;
            self.push_u32(0)?; // Result::Ok
            self.push_u32(0)?; // Option::None
            for _ in 2..ret_slots {
                self.push_slot(ConstSlot::Unit)?;
            }
            let jmp_done_2 = self.jump(Op::Jump)?;

            self.patch_here(&[jmp_err])?;
            self.depth = d0;
            self.push_u32(1)?; // Result::Err
            self.load_local(t_rm + 1, 1)?;
            self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
            for _ in 2..ret_slots {
                self.push_slot(ConstSlot::Unit)?;
            }

            self.patch_here(&[jmp_done_1, jmp_done_2])?;
        } else {
            // Option<Item>
            self.load_local(t_rm + 1, 1)?;
            let jmp_none = self.jump(Op::JumpIfFalse)?;
            self.push_u32(1)?; // Option::Some
            self.load_local(t_extracted, item_slots)?;
            let jmp_done = self.jump(Op::Jump)?;

            self.patch_here(&[jmp_none])?;
            self.depth = d0;
            self.push_u32(0)?; // Option::None
            for _ in 1..ret_slots {
                self.push_slot(ConstSlot::Unit)?;
            }
            self.patch_here(&[jmp_done])?;
        }
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn staged_add(&mut self, at_index: bool, args: &[Expr], ret: &Ty) -> R {
        let item_arg = if at_index { &args[2] } else { &args[1] };
        let item_slots = self.slots(&item_arg.ty)?;
        let ret_slots = self.slots(ret)?;

        let t_ref = self.alloc_temp(1)?;
        self.expr_n(&args[0], 1)?;
        self.store_local(t_ref, 1)?;
        let t_idx = if at_index {
            let t = self.alloc_temp(1)?;
            self.expr_n(&args[1], 1)?;
            self.store_local(t, 1)?;
            Some(t)
        } else {
            None
        };
        let t_item = self.alloc_temp(item_slots)?;
        self.expr_n(item_arg, item_slots)?;
        self.store_local(t_item, item_slots)?;

        let t_len = self.alloc_temp(1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;

        let d0 = self.depth;
        let mut jmp_idx_err = None;
        if let Some(t_idx) = t_idx {
            self.load_local(t_idx, 1)?;
            self.load_local(t_len, 1)?;
            self.emit(ops::cmp(CmpOp::Le, NumKind::U32), 2, 1)?;
            jmp_idx_err = Some(self.jump(Op::JumpIfFalse)?);
        }

        // Check `len < cap`
        self.load_local(t_len, 1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_cap_err = self.jump(Op::JumpIfFalse)?;

        // Ok path
        if let Some(t_idx) = t_idx {
            self.load_local(t_ref, 1)?;
            self.ref_add(1)?;
            self.load_local(t_idx, 1)?;
            self.load_local(t_item, item_slots)?;
            self.intrinsic("Vec::insert", 2 + item_slots, 0)?;
        } else {
            self.load_local(t_ref, 1)?;
            self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
            self.load_local(t_item, item_slots)?;
            self.intrinsic("vec::push_handle", 1 + item_slots, 0)?;
        }
        self.push_u32(0)?; // Result::Ok
        for _ in 1..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done_ok = self.jump(Op::Jump)?;

        let mut done_jumps = vec![jmp_done_ok];
        if let Some(jmp_idx) = jmp_idx_err {
            self.patch_here(&[jmp_idx])?;
            self.depth = d0;
            self.push_u32(1)?;
            self.push_u32(ERR_INDEX)?;
            self.load_local(t_item, item_slots)?;
            for _ in (2 + item_slots)..ret_slots {
                self.push_slot(ConstSlot::Unit)?;
            }
            done_jumps.push(self.jump(Op::Jump)?);
        }

        self.patch_here(&[jmp_cap_err])?;
        self.depth = d0;
        self.push_u32(1)?;
        self.push_u32(ERR_CAPACITY)?;
        self.load_local(t_item, item_slots)?;
        for _ in (2 + item_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&done_jumps)?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn staged_swap(&mut self, args: &[Expr]) -> R {
        let item_ty = match args[0].ty.peel_refs() {
            Ty::ModelList(t, _) => t.as_ref(),
            t => return Err(format!("`staged_swap` receiver `{t}` is not a `ModelList`")),
        };
        let item_slots = self.slots(item_ty)?;
        let t_ref = self.alloc_temp(1)?;
        let t_a = self.alloc_temp(1)?;
        let t_b = self.alloc_temp(1)?;
        let t_len = self.alloc_temp(1)?;
        self.expr_n(&args[0], 1)?;
        self.store_local(t_ref, 1)?;
        self.expr_n(&args[1], 1)?;
        self.store_local(t_a, 1)?;
        self.expr_n(&args[2], 1)?;
        self.store_local(t_b, 1)?;

        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;

        let d0 = self.depth;
        self.load_local(t_a, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_err1 = self.jump(Op::JumpIfFalse)?;
        self.load_local(t_b, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_err2 = self.jump(Op::JumpIfFalse)?;

        if item_slots > 0 {
            let t_tmp = self.alloc_temp(item_slots)?;
            let t_pa = self.alloc_temp(1)?;
            let t_pb = self.alloc_temp(1)?;
            // pa = &mut vec[a], pb = &mut vec[b]
            self.load_local(t_ref, 1)?;
            self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
            self.load_local(t_a, 1)?;
            self.intrinsic("Vec::index_mut", 2, 1)?;
            self.store_local(t_pa, 1)?;

            self.load_local(t_ref, 1)?;
            self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
            self.load_local(t_b, 1)?;
            self.intrinsic("Vec::index_mut", 2, 1)?;
            self.store_local(t_pb, 1)?;

            // tmp = *pa
            self.load_local(t_pa, 1)?;
            self.load(Place::Ref(0), item_slots, 0)?;
            self.store_local(t_tmp, item_slots)?;
            // *pa = *pb
            self.load_local(t_pa, 1)?;
            self.load_local(t_pb, 1)?;
            self.load(Place::Ref(0), item_slots, 0)?;
            self.store(Place::Ref(0), item_slots)?;
            // *pb = tmp
            self.load_local(t_pb, 1)?;
            self.load_local(t_tmp, item_slots)?;
            self.store(Place::Ref(0), item_slots)?;
        }
        self.push_u32(0)?;
        self.push_slot(ConstSlot::Unit)?;
        let jmp_done = self.jump(Op::Jump)?;

        self.patch_here(&[jmp_err1, jmp_err2])?;
        self.depth = d0;
        self.push_u32(1)?;
        self.push_u32(ERR_INDEX)?;
        self.patch_here(&[jmp_done])?;
        self.depth = d0 + 2;
        Ok(())
    }

    fn staged_rotate_left(&mut self, args: &[Expr]) -> R {
        let item_ty = match args[0].ty.peel_refs() {
            Ty::ModelList(t, _) => t.as_ref(),
            t => {
                return Err(format!(
                    "`staged_rotate_left` receiver `{t}` is not a `ModelList`"
                ));
            }
        };
        let item_slots = self.slots(item_ty)?;
        let t_ref = self.alloc_temp(1)?;
        let t_amt = self.alloc_temp(1)?;
        let t_len = self.alloc_temp(1)?;
        self.expr_n(&args[0], 1)?;
        self.store_local(t_ref, 1)?;
        self.expr_n(&args[1], 1)?;
        self.store_local(t_amt, 1)?;

        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;

        let d0 = self.depth;
        self.load_local(t_amt, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Le, NumKind::U32), 2, 1)?;
        let jmp_err = self.jump(Op::JumpIfFalse)?;

        let t_i = self.alloc_temp(1)?;
        let t_elem = self.alloc_temp(item_slots)?;
        self.push_u32(0)?;
        self.store_local(t_i, 1)?;
        let loop_start = self.pc()?;
        self.load_local(t_i, 1)?;
        self.load_local(t_amt, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_loop_done = self.jump(Op::JumpIfFalse)?;

        self.load_local(t_ref, 1)?;
        self.ref_add(1)?;
        self.push_u32(0)?;
        self.intrinsic("Vec::remove", 2, item_slots)?;
        self.store_local(t_elem, item_slots)?;

        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.load_local(t_elem, item_slots)?;
        self.intrinsic("vec::push_handle", 1 + item_slots, 0)?;

        self.load_local(t_i, 1)?;
        self.push_u32(1)?;
        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
        self.store_local(t_i, 1)?;
        self.emit(Inst::new(Op::Jump, 0, loop_start), 0, 0)?;
        self.patch_here(&[jmp_loop_done])?;

        self.push_u32(0)?;
        self.push_slot(ConstSlot::Unit)?;
        let jmp_done = self.jump(Op::Jump)?;

        self.patch_here(&[jmp_err])?;
        self.depth = d0;
        self.push_u32(1)?;
        self.push_u32(ERR_INDEX)?;
        self.patch_here(&[jmp_done])?;
        self.depth = d0 + 2;
        Ok(())
    }
}
