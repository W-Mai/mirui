//! Code generation for `ModelMap<K, M>` and `ModelSet<K>` (staged and live).

use miril::thir::{Expr, Ty};

use super::super::ConstSlot;
use super::super::ops::{self, ArithOp, CmpOp, Inst, NumKind, Op};
use super::{FnCx, R};

/// `CollectionError::Capacity` discriminant.
const ERR_CAPACITY: u32 = 0;

impl FnCx<'_, '_> {
    /// Push key slots for a `ModelMap` / `ModelSet` operation.
    /// Accepts owned `K`, `&K` (loaded via `RefLoad`), or `&str` (passed directly).
    fn push_collection_key(&mut self, arg: &Expr) -> R<u16> {
        match &arg.ty {
            Ty::Ref(_, inner) if **inner == Ty::Str => {
                self.expr_n(arg, 1)?;
                Ok(1)
            }
            Ty::Ref(_, inner) => {
                let kslots = self.slots(inner)?;
                let count = u8::try_from(kslots)
                    .map_err(|_| format!("collection key `{inner}` exceeds 255 slots"))?;
                self.expr_n(arg, 1)?;
                self.emit(Inst::new(Op::RefLoad, count, 0), 1, u32::from(kslots))?;
                Ok(kslots)
            }
            other => {
                let kslots = self.slots(other)?;
                self.expr_n(arg, kslots)?;
                Ok(kslots)
            }
        }
    }

    /// Populate a live `ModelMap` (`owner_handle_local`, `child_idx`) from a
    /// staged `ModelMap` `(cap, Vec<(K, M)>)` stored at `staged_map_local`.
    pub(super) fn populate_model_map(
        &mut self,
        owner_handle_local: u16,
        child_idx: u16,
        key_ty: &Ty,
        item_ty: &Ty,
        staged_map_local: u16,
    ) -> R {
        let Ty::Adt(item_adt) = *item_ty else {
            return Err(format!("`ModelMap` value `{item_ty}` is not a model"));
        };
        let key_slots = self.slots(key_ty)?;
        let item_slots = self.slots(item_ty)?;
        let pair_slots = key_slots + item_slots;
        let item_model_idx = self
            .m
            .model_slots(item_adt)
            .ok_or("map item model without a schema")?
            .selector;

        // 1. Reserve `cap` slots if `cap > 0`.
        self.load_local(staged_map_local, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Gt, NumKind::U32), 2, 1)?;
        let jmp_no_reserve = self.jump(Op::JumpIfFalse)?;
        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.load_local(staged_map_local, 1)?;
        self.intrinsic("ModelMap::reserve", 3, 2)?;
        self.pop_slots(2)?;
        self.patch_here(&[jmp_no_reserve])?;

        // 2. Move each staged `(key, item)` pair out of `vec` and insert it.
        let t_len = self.alloc_temp(1)?;
        let t_i = self.alloc_temp(1)?;
        let t_pair = self.alloc_temp(pair_slots)?;
        self.load_local(staged_map_local + 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;
        self.push_u32(0)?;
        self.store_local(t_i, 1)?;

        let loop_start = self.pc()?;
        self.load_local(t_i, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_done = self.jump(Op::JumpIfFalse)?;

        self.load_local(staged_map_local + 1, 1)?;
        self.load_local(t_i, 1)?;
        self.intrinsic("Vec::take_at", 2, pair_slots)?;
        self.store_local(t_pair, pair_slots)?;

        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.load_local(t_pair, key_slots)?;
        self.push_u32(u32::from(item_model_idx))?;
        let pushed = self.push_model_init_fields(item_adt, t_pair + key_slots)?;
        self.intrinsic("ModelMap::try_insert", 3 + key_slots + pushed, 2)?;

        if self.model_has_nested_lists(item_adt) {
            let t_res = self.alloc_temp(2)?;
            self.store_local(t_res, 2)?;
            self.load_local(t_res, 1)?;
            self.push_u32(0)?;
            self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
            let jmp_skip = self.jump(Op::JumpIfFalse)?;
            self.populate_nested_lists(item_adt, t_res + 1, t_pair + key_slots, true)?;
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

    /// Populate a live `ModelSet` (`owner_handle_local`, `child_idx`) from a
    /// staged `ModelSet` `(cap, Vec<K>)` stored at `staged_set_local`.
    pub(super) fn populate_model_set(
        &mut self,
        owner_handle_local: u16,
        child_idx: u16,
        key_ty: &Ty,
        staged_set_local: u16,
    ) -> R {
        let key_slots = self.slots(key_ty)?;

        // 1. Reserve `cap` slots if `cap > 0`.
        self.load_local(staged_set_local, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Gt, NumKind::U32), 2, 1)?;
        let jmp_no_reserve = self.jump(Op::JumpIfFalse)?;
        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.load_local(staged_set_local, 1)?;
        self.intrinsic("ModelSet::reserve", 3, 2)?;
        self.pop_slots(2)?;
        self.patch_here(&[jmp_no_reserve])?;

        // 2. Move each staged key out of `vec` and insert it.
        let t_len = self.alloc_temp(1)?;
        let t_i = self.alloc_temp(1)?;
        let t_key = self.alloc_temp(key_slots)?;
        self.load_local(staged_set_local + 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;
        self.push_u32(0)?;
        self.store_local(t_i, 1)?;

        let loop_start = self.pc()?;
        self.load_local(t_i, 1)?;
        self.load_local(t_len, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_done = self.jump(Op::JumpIfFalse)?;

        self.load_local(staged_set_local + 1, 1)?;
        self.load_local(t_i, 1)?;
        self.intrinsic("Vec::take_at", 2, key_slots)?;
        self.store_local(t_key, key_slots)?;

        self.load_local(owner_handle_local, 1)?;
        self.push_u32(u32::from(child_idx))?;
        self.load_local(t_key, key_slots)?;
        self.intrinsic("ModelSet::try_insert", 2 + key_slots, 2)?;
        self.pop_slots(2)?;

        self.load_local(t_i, 1)?;
        self.push_u32(1)?;
        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
        self.store_local(t_i, 1)?;
        self.emit(Inst::new(Op::Jump, 0, loop_start), 0, 0)?;
        self.patch_here(&[jmp_done])?;
        Ok(())
    }

    /// Emit code for any `ModelMap::*` or `ModelSet::*` intrinsic (live or staged).
    pub(super) fn model_collection_intrinsic(&mut self, name: &str, args: &[Expr], ret: &Ty) -> R {
        match name {
            // ---- Live ModelMap operations ----------------------------------
            "ModelMap::len" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::len", 2, 1)
            }
            "ModelMap::is_empty" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::is_empty", 2, 1)
            }
            "ModelMap::capacity" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::capacity", 2, 1)
            }
            "ModelMap::reserve" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::reserve", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelMap::contains_key" => {
                self.expr_n(&args[0], 2)?;
                let kslots = self.push_collection_key(&args[1])?;
                self.intrinsic("ModelMap::contains_key", 2 + kslots, 1)
            }
            "ModelMap::get" => {
                self.expr_n(&args[0], 2)?;
                let kslots = self.push_collection_key(&args[1])?;
                self.intrinsic("ModelMap::get", 2 + kslots, 2)
            }
            "ModelMap::get_by_id" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::get_by_id", 3, 2)
            }
            "ModelMap::id_of" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::id_of", 3, 2)
            }
            "ModelMap::key_at" => {
                let rets = self.slots(ret)?;
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::key_at", 3, rets)
            }
            "ModelMap::value_at" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::value_at", 3, 2)
            }
            "ModelMap::keys" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::keys", 2, 1)
            }
            "ModelMap::values" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::values", 2, 1)
            }
            "ModelMap::entries" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::entries", 2, 1)
            }
            "ModelMap::items" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::items", 2, 1)
            }
            "ModelMap::clear" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelMap::clear", 2, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelMap::retain" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelMap::retain", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelMap::try_insert" | "ModelMap::insert" => {
                self.model_map_insert(name == "ModelMap::insert", args, ret)
            }
            "ModelMap::remove" => self.model_map_remove(args, ret),

            // ---- Staged ModelMap operations (inside `Model::new()`) --------
            "ModelMap::staged_new" => {
                let (key_ty, item_ty) = match ret {
                    Ty::ModelMap(k, v, _) => (k.as_ref(), v.as_ref()),
                    _ => return Err("`ModelMap::new` result is not a `ModelMap`".into()),
                };
                let pair_ty = Ty::Tuple(vec![key_ty.clone(), item_ty.clone()]);
                let elem = self.slots(&pair_ty)?;
                let owns = self.m.layout.owns_heap(&pair_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.push_u32(0)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelMap::staged_with_capacity" => {
                let (key_ty, item_ty) = match ret {
                    Ty::ModelMap(k, v, _) => (k.as_ref(), v.as_ref()),
                    _ => return Err("`ModelMap::with_capacity` result is not a `ModelMap`".into()),
                };
                let pair_ty = Ty::Tuple(vec![key_ty.clone(), item_ty.clone()]);
                let elem = self.slots(&pair_ty)?;
                let owns = self.m.layout.owns_heap(&pair_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelMap::staged_len" | "ModelSet::staged_len" => {
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
                self.emit(Inst::op(Op::VecLen), 1, 1)
            }
            "ModelMap::staged_capacity" | "ModelSet::staged_capacity" => {
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)
            }
            "ModelMap::staged_reserve" | "ModelSet::staged_reserve" => {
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
            "ModelMap::staged_clear" | "ModelSet::staged_clear" => {
                self.expr_n(&args[0], 1)?;
                self.ref_add(1)?;
                self.intrinsic("Vec::clear", 1, 0)
            }
            "ModelMap::staged_try_insert" => self.staged_map_try_insert(args, ret),

            // ---- Live ModelSet operations ----------------------------------
            "ModelSet::len" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::len", 2, 1)
            }
            "ModelSet::is_empty" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::is_empty", 2, 1)
            }
            "ModelSet::capacity" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::capacity", 2, 1)
            }
            "ModelSet::contains" => {
                self.expr_n(&args[0], 2)?;
                let kslots = self.push_collection_key(&args[1])?;
                self.intrinsic("ModelSet::contains", 2 + kslots, 1)
            }
            "ModelSet::key_at" => {
                let rets = self.slots(ret)?;
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelSet::key_at", 3, rets)
            }
            "ModelSet::keys" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::keys", 2, 1)
            }
            "ModelSet::values" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::values", 2, 1)
            }
            "ModelSet::reserve" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelSet::reserve", 3, 2)?;
                self.emit_unit_result(ret)
            }
            "ModelSet::try_insert" | "ModelSet::insert" => {
                self.model_set_insert(name == "ModelSet::insert", args, ret)
            }
            "ModelSet::remove" => self.model_set_remove(args),
            "ModelSet::clear" => {
                self.expr_n(&args[0], 2)?;
                self.intrinsic("ModelSet::clear", 2, 2)?;
                self.pop_slots(2)
            }
            "ModelSet::retain" => {
                self.expr_n(&args[0], 2)?;
                self.expr_n(&args[1], 1)?;
                self.intrinsic("ModelSet::retain", 3, 2)?;
                self.pop_slots(2)
            }

            // ---- Staged ModelSet operations (inside `Model::new()`) --------
            "ModelSet::staged_new" => {
                let key_ty = match ret {
                    Ty::ModelSet(k, _) => k.as_ref(),
                    _ => return Err("`ModelSet::new` result is not a `ModelSet`".into()),
                };
                let elem = self.slots(key_ty)?;
                let owns = self.m.layout.owns_heap(key_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.push_u32(0)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelSet::staged_with_capacity" => {
                let key_ty = match ret {
                    Ty::ModelSet(k, _) => k.as_ref(),
                    _ => return Err("`ModelSet::with_capacity` result is not a `ModelSet`".into()),
                };
                let elem = self.slots(key_ty)?;
                let owns = self.m.layout.owns_heap(key_ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.expr_n(&args[0], 1)?;
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)
            }
            "ModelSet::staged_from_vec" => {
                let t_vec = self.alloc_temp(1)?;
                self.expr_n(&args[0], 1)?;
                self.store_local(t_vec, 1)?;
                self.load_local(t_vec, 1)?;
                self.emit(Inst::op(Op::VecLen), 1, 1)?;
                self.load_local(t_vec, 1)
            }
            "ModelSet::staged_try_insert" => self.staged_set_try_insert(args, ret),

            _ => Err(format!("unknown model collection intrinsic `{name}`")),
        }
    }

    fn model_map_insert(&mut self, auto_reserve: bool, args: &[Expr], ret: &Ty) -> R {
        let key_arg = &args[1];
        let item_arg = &args[2];
        let Ty::Adt(item_adt) = item_arg.ty else {
            return Err(format!("`ModelMap` value `{}` is not a model", item_arg.ty));
        };
        let key_slots = self.slots(&key_arg.ty)?;
        let item_slots = self.slots(&item_arg.ty)?;
        let ret_slots = self.slots(ret)?;
        let item_model_idx = self
            .m
            .model_slots(item_adt)
            .ok_or("map item model without a schema")?
            .selector;

        let t_map = self.alloc_temp(2)?;
        self.expr_n(&args[0], 2)?;
        self.store_local(t_map, 2)?;
        let t_key = self.alloc_temp(key_slots)?;
        self.expr_n(key_arg, key_slots)?;
        self.store_local(t_key, key_slots)?;
        let t_item = self.alloc_temp(item_slots)?;
        self.expr_n(item_arg, item_slots)?;
        self.store_local(t_item, item_slots)?;

        // 1. Check whether `key` already exists and snapshot its old fields
        //    before `try_insert`/`insert` overwrites them in place.
        let t_prev = self.alloc_temp(2)?;
        let t_old = self.alloc_temp(item_slots)?;
        self.load_local(t_map, 2)?;
        self.load_local(t_key, key_slots)?;
        self.intrinsic("ModelMap::get", 2 + key_slots, 2)?;
        self.store_local(t_prev, 2)?;

        self.load_local(t_prev, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        let jmp_no_prev = self.jump(Op::JumpIfFalse)?;
        self.extract_model_value(item_adt, t_prev + 1, t_old)?;
        self.patch_here(&[jmp_no_prev])?;

        // 2. Call VM `ModelMap::insert` / `ModelMap::try_insert`.
        self.load_local(t_map, 2)?;
        self.load_local(t_key, key_slots)?;
        self.push_u32(u32::from(item_model_idx))?;
        let pushed = self.push_model_init_fields(item_adt, t_item)?;
        let intr = if auto_reserve {
            "ModelMap::insert"
        } else {
            "ModelMap::try_insert"
        };
        self.intrinsic(intr, 3 + key_slots + pushed, 2)?;

        let t_res = self.alloc_temp(2)?;
        self.store_local(t_res, 2)?;

        let d0 = self.depth;
        self.load_local(t_res, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
        let jmp_err = self.jump(Op::JumpIfFalse)?;

        // Ok path: populate nested collections, resolve `ModelItemId`, return
        // `Ok((id, old_opt))`.
        if self.model_has_nested_lists(item_adt) {
            self.populate_nested_lists(item_adt, t_res + 1, t_item, true)?;
        }
        let t_id_opt = self.alloc_temp(2)?;
        self.load_local(t_map, 2)?;
        self.load_local(t_res + 1, 1)?;
        self.intrinsic("ModelMap::id_of", 3, 2)?;
        self.store_local(t_id_opt, 2)?;

        self.push_u32(0)?; // Result::Ok
        self.load_local(t_id_opt + 1, 1)?; // ModelItemId

        let d_opt = self.depth;
        self.load_local(t_prev, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        let jmp_opt_none = self.jump(Op::JumpIfFalse)?;
        self.push_u32(1)?; // Option::Some
        self.load_local(t_old, item_slots)?;
        let jmp_opt_done = self.jump(Op::Jump)?;
        self.patch_here(&[jmp_opt_none])?;
        self.depth = d_opt;
        self.push_u32(0)?; // Option::None
        for _ in 0..item_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        self.patch_here(&[jmp_opt_done])?;
        self.depth = d_opt + 1 + u32::from(item_slots);

        for _ in (3 + item_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done = self.jump(Op::Jump)?;

        // Err path: convert `CollectionError` enum to u32 and return `(err, key, item)`.
        self.patch_here(&[jmp_err])?;
        self.depth = d0;
        self.push_u32(1)?; // Result::Err
        self.load_local(t_res + 1, 1)?;
        self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
        self.load_local(t_key, key_slots)?;
        self.load_local(t_item, item_slots)?;
        for _ in (2 + key_slots + item_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&[jmp_done])?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn model_map_remove(&mut self, args: &[Expr], ret: &Ty) -> R {
        let is_result = matches!(ret, Ty::Result(..));
        let opt_ty = match ret {
            Ty::Result(ok, _) => ok.as_ref(),
            other => other,
        };
        let item_ty = match opt_ty {
            Ty::Option(inner) => inner.as_ref(),
            _ => return Err(format!("`ModelMap::remove` result `{ret}` is not Option")),
        };
        let Ty::Adt(item_adt) = *item_ty else {
            return Err(format!("`ModelMap` value `{item_ty}` is not a model"));
        };
        let item_slots = self.slots(item_ty)?;
        let ret_slots = self.slots(ret)?;

        let t_map = self.alloc_temp(2)?;
        self.expr_n(&args[0], 2)?;
        self.store_local(t_map, 2)?;
        let key_slots = self.push_collection_key(&args[1])?;
        let t_key = self.alloc_temp(key_slots)?;
        self.store_local(t_key, key_slots)?;

        // 1. Look up existing item handle before removing.
        let t_found = self.alloc_temp(2)?;
        let t_extracted = self.alloc_temp(item_slots)?;
        let t_rm = self.alloc_temp(2)?;
        self.load_local(t_map, 2)?;
        self.load_local(t_key, key_slots)?;
        self.intrinsic("ModelMap::get", 2 + key_slots, 2)?;
        self.store_local(t_found, 2)?;

        // 2. If found, extract and clone fields before `remove` frees the slot.
        self.load_local(t_found, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        let jmp_not_found = self.jump(Op::JumpIfFalse)?;
        self.extract_model_value(item_adt, t_found + 1, t_extracted)?;
        self.patch_here(&[jmp_not_found])?;

        // 3. Remove from VM map.
        self.load_local(t_map, 2)?;
        self.load_local(t_key, key_slots)?;
        self.intrinsic("ModelMap::remove", 2 + key_slots, 2)?;
        self.store_local(t_rm, 2)?;

        let d0 = self.depth;
        if is_result {
            self.load_local(t_rm, 1)?;
            self.push_u32(0)?;
            self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
            let jmp_err = self.jump(Op::JumpIfFalse)?;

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

    fn model_set_insert(&mut self, auto_reserve: bool, args: &[Expr], ret: &Ty) -> R {
        let key_arg = &args[1];
        let key_slots = self.slots(&key_arg.ty)?;
        let ret_slots = self.slots(ret)?;

        let t_set = self.alloc_temp(2)?;
        self.expr_n(&args[0], 2)?;
        self.store_local(t_set, 2)?;
        let t_key = self.alloc_temp(key_slots)?;
        self.expr_n(key_arg, key_slots)?;
        self.store_local(t_key, key_slots)?;

        self.load_local(t_set, 2)?;
        self.load_local(t_key, key_slots)?;
        let intr = if auto_reserve {
            "ModelSet::insert"
        } else {
            "ModelSet::try_insert"
        };
        self.intrinsic(intr, 2 + key_slots, 2)?;

        let t_res = self.alloc_temp(2)?;
        self.store_local(t_res, 2)?;

        let d0 = self.depth;
        self.load_local(t_res, 1)?;
        self.push_u32(0)?;
        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
        let jmp_err = self.jump(Op::JumpIfFalse)?;

        // Ok(inserted: bool)
        self.push_u32(0)?;
        self.load_local(t_res + 1, 1)?;
        for _ in 2..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done = self.jump(Op::Jump)?;

        // Err((err, key))
        self.patch_here(&[jmp_err])?;
        self.depth = d0;
        self.push_u32(1)?;
        self.load_local(t_res + 1, 1)?;
        self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
        self.load_local(t_key, key_slots)?;
        for _ in (2 + key_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&[jmp_done])?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn model_set_remove(&mut self, args: &[Expr]) -> R {
        self.expr_n(&args[0], 2)?;
        let kslots = self.push_collection_key(&args[1])?;
        self.intrinsic("ModelSet::remove", 2 + kslots, 2)?;
        let t_rm = self.alloc_temp(2)?;
        self.store_local(t_rm, 2)?;
        self.load_local(t_rm + 1, 1)
    }

    fn staged_map_try_insert(&mut self, args: &[Expr], ret: &Ty) -> R {
        let key_arg = &args[1];
        let item_arg = &args[2];
        let key_slots = self.slots(&key_arg.ty)?;
        let item_slots = self.slots(&item_arg.ty)?;
        let ret_slots = self.slots(ret)?;

        let t_ref = self.alloc_temp(1)?;
        self.expr_n(&args[0], 1)?;
        self.store_local(t_ref, 1)?;
        let t_key = self.alloc_temp(key_slots)?;
        self.expr_n(key_arg, key_slots)?;
        self.store_local(t_key, key_slots)?;
        let t_item = self.alloc_temp(item_slots)?;
        self.expr_n(item_arg, item_slots)?;
        self.store_local(t_item, item_slots)?;

        let t_len = self.alloc_temp(1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;

        let d0 = self.depth;
        self.load_local(t_len, 1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_cap_err = self.jump(Op::JumpIfFalse)?;

        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.load_local(t_key, key_slots)?;
        self.load_local(t_item, item_slots)?;
        self.intrinsic("vec::push_handle", 1 + key_slots + item_slots, 0)?;

        self.push_u32(0)?; // Result::Ok
        self.push_slot(ConstSlot::Unit)?; // placeholder ModelItemId
        self.push_u32(0)?; // Option::None
        for _ in 3..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done = self.jump(Op::Jump)?;

        self.patch_here(&[jmp_cap_err])?;
        self.depth = d0;
        self.push_u32(1)?; // Result::Err
        self.push_u32(ERR_CAPACITY)?;
        self.load_local(t_key, key_slots)?;
        self.load_local(t_item, item_slots)?;
        for _ in (2 + key_slots + item_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&[jmp_done])?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }

    fn staged_set_try_insert(&mut self, args: &[Expr], ret: &Ty) -> R {
        let key_arg = &args[1];
        let key_slots = self.slots(&key_arg.ty)?;
        let ret_slots = self.slots(ret)?;

        let t_ref = self.alloc_temp(1)?;
        self.expr_n(&args[0], 1)?;
        self.store_local(t_ref, 1)?;
        let t_key = self.alloc_temp(key_slots)?;
        self.expr_n(key_arg, key_slots)?;
        self.store_local(t_key, key_slots)?;

        let t_len = self.alloc_temp(1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.emit(Inst::op(Op::VecLen), 1, 1)?;
        self.store_local(t_len, 1)?;

        let d0 = self.depth;
        self.load_local(t_len, 1)?;
        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
        self.emit(ops::cmp(CmpOp::Lt, NumKind::U32), 2, 1)?;
        let jmp_cap_err = self.jump(Op::JumpIfFalse)?;

        self.load_local(t_ref, 1)?;
        self.emit(Inst::new(Op::RefLoad, 1, 1), 1, 1)?;
        self.load_local(t_key, key_slots)?;
        self.intrinsic("vec::push_handle", 1 + key_slots, 0)?;

        self.push_u32(0)?; // Result::Ok
        self.emit(Inst::op(Op::PushTrue), 0, 1)?;
        for _ in 2..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }
        let jmp_done = self.jump(Op::Jump)?;

        self.patch_here(&[jmp_cap_err])?;
        self.depth = d0;
        self.push_u32(1)?; // Result::Err
        self.push_u32(ERR_CAPACITY)?;
        self.load_local(t_key, key_slots)?;
        for _ in (2 + key_slots)..ret_slots {
            self.push_slot(ConstSlot::Unit)?;
        }

        self.patch_here(&[jmp_done])?;
        self.depth = d0 + u32::from(ret_slots);
        Ok(())
    }
}
