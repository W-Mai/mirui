//! Expression code generation for one function.

use miril::thir::{
    AdtKind, BinOp, Block, Callee, CompRef, ConstValue, Expr, ExprKind, FnId, LabelId, Lit,
    LocalId, LogicOp, NativeComp, Stmt, TrapKind, Ty, UnOp,
};

use super::intrinsics::{LANG_NAMESPACE, intrinsic_id};
use super::ops::{self, ArithOp, CmpOp, Inst, NumKind, Op, UnaryOp, trap};
use super::{CodegenFn, ConstSlot, ModCx, SCOPED_STRINGS};

pub(super) mod compose;
mod model_collection;
mod model_list;

pub(super) type R<T = ()> = Result<T, String>;

/// Where a place lives once its address computation has been emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Frame local at this slot offset.
    Local(u16),
    /// Constant data at this slot offset (read-only).
    Const(u16),
    /// A reference value is on top of the stack; the place is at this extra
    /// slot offset from it.
    Ref(u16),
    /// Field slots of a module model: `selector` as in `ModelLoadField`,
    /// `field` the schema index (one schema field per slot).
    Model { selector: u8, field: u16 },
    /// A model field held in one boxed wire `Val`
    /// ([`super::boundary::Repr`] at index `repr`), `off` slots into it.
    Boxed {
        selector: u8,
        field: u16,
        repr: u16,
        off: u16,
    },
    /// Field `field` of the module-local component `comp` on the entity in
    /// the local at slot offset `entity` (one schema field per field).
    Component { entity: u16, comp: u16, field: u8 },
    /// A field (or the whole value) of a described component on the entity
    /// in the local at slot offset `entity`, or of a described resource
    /// (`entity: None`): native callable `get` reads its `slots` slots and
    /// `set` replaces them in place; the place is `off` slots into them.
    NativeComp {
        entity: Option<u16>,
        namespace: &'static str,
        get: u16,
        set: u16,
        slots: u16,
        off: u16,
    },
}

impl Place {
    pub fn shift(self, k: u16) -> R<Place> {
        let add = |o: u16| {
            o.checked_add(k)
                .ok_or_else(|| "slot offset overflow".to_string())
        };
        Ok(match self {
            // Each slot of a component field is its own schema field.
            Place::Component {
                entity,
                comp,
                field,
            } => Place::Component {
                entity,
                comp,
                field: u8::try_from(u16::from(field) + k).map_err(|_| "component field index")?,
            },
            Place::NativeComp {
                entity,
                namespace,
                get,
                set,
                slots,
                off,
            } => Place::NativeComp {
                entity,
                namespace,
                get,
                set,
                slots,
                off: add(off)?,
            },
            Place::Local(o) => Place::Local(add(o)?),
            Place::Const(o) => Place::Const(add(o)?),
            Place::Ref(o) => Place::Ref(add(o)?),
            Place::Model { selector, field } => Place::Model {
                selector,
                field: add(field)?,
            },
            Place::Boxed {
                selector,
                field,
                repr,
                off,
            } => Place::Boxed {
                selector,
                field,
                repr,
                off: add(off)?,
            },
        })
    }
}

/// The receiver of a method on a registered `#[model]` struct: singleton
/// models take no slot; dynamic models (items of a `ModelList`/`ModelMap`) pass
/// their 1-slot handle in local 0 (`selector = 0x80`).
#[derive(Clone, Copy)]
struct ModelSelf {
    local: LocalId,
    selector: u8,
    mutable: bool,
    dynamic: bool,
    /// The method returns `Result`: an `Err` discards its transaction.
    result: bool,
}

struct LoopCx {
    label: LabelId,
    start: u16,
    depth: u32,
    result: Option<(u16, u16)>,
    breaks: Vec<usize>,
    /// Query cursors open in the loop's body: those from this count on
    /// are closed when `break` or `continue` leaves it.
    queries: u8,
    /// Pending mutable component-field write-backs open when entering the loop.
    comp_writebacks: usize,
}

pub(super) struct FnCx<'m, 'p> {
    pub m: &'m mut ModCx<'p>,
    // Preserve the outer expression while evaluating a call's arguments.
    site: miril::diag::Span,
    pub code: Vec<Inst>,
    pub depth: u32,
    max_depth: u32,
    /// Each local's first slot; `u16::MAX` until a compose frame's local
    /// is first used, when it gets its slots.
    local_off: std::cell::RefCell<Vec<u16>>,
    /// Allocated `(start, len)` ranges for locals and compiler temporaries,
    /// used by the peephole pass to bound `LocalRef` aliasing precisely.
    slot_ranges: std::cell::RefCell<Vec<(u16, u16)>>,
    next_local: std::cell::Cell<u32>,
    loops: Vec<LoopCx>,
    /// Whether the next emitted instruction can execute.
    pub reachable: bool,
    ret_slots: u16,
    locals_ty: Vec<Ty>,
    model_self: Option<ModelSelf>,
    /// Whether any function parameter is `&mut M` for a module `#[model]`
    /// (e.g., `ModelCodec::apply(&self, model: &mut M, prepared: M)`).
    has_mut_model_param: bool,
    /// Query cursors open at this point (cursor `i` is the `i`-th
    /// enclosing query loop).
    queries: u8,
    /// Optional low local slot (`< 127`) reserved right after parameters for
    /// addressing dynamic model handles when a large function's frame exceeds
    /// 126 slots.
    pub(super) dyn_scratch: Option<u16>,
    /// Active mutable borrows of `Place::Component` / `Place::NativeComp`
    /// copied into temp locals `(place, temp_local, slot_count)` to be written
    /// back when the enclosing call or block exits.
    comp_writebacks: Vec<(Place, u16, u16)>,
    /// Whether `&mut` of a component place may copy-in / write-back in the
    /// current call or non-ref-returning block.
    can_writeback_comp_ref: bool,
}

pub(super) fn compile_fn(m: &mut ModCx<'_>, id: FnId) -> R<CodegenFn> {
    let def = m.program().func(id);
    let body = &def.body;
    let mut local_off = vec![u16::MAX; body.locals.len()];
    let mut next: u32 = 0;
    let model_self = m
        .model_receiver(def)
        .map(|(_, selector, mutable, dynamic)| ModelSelf {
            local: body.params[0],
            selector,
            mutable,
            dynamic,
            result: matches!(def.ret, Ty::Result(..)),
        });
    let has_mut_model_param = body.params.iter().any(|l| {
        body.locals
            .get(l.0 as usize)
            .is_some_and(|d| matches!(&d.ty, Ty::Ref(true, _)) && m.handle_model(&d.ty).is_some())
    });
    let mut order: Vec<LocalId> = body.params.clone();
    let mut non_params: Vec<LocalId> = (0..body.locals.len() as u32)
        .map(LocalId)
        .filter(|l| !body.params.contains(l))
        .collect();
    // Place dynamic model handle locals first (slots 0..127), then small locals
    // (<= 8 slots) before large aggregates like `[i32; 256]` so scalar loop
    // counters and iterator locals fit in `LoadLocal`/`StoreLocal` (0..255).
    non_params.sort_by_key(|l| {
        let decl = body.locals.get(l.0 as usize);
        let is_dyn_handle = m.has_dynamic_models()
            && decl
                .and_then(|d| m.handle_model(&d.ty))
                .is_some_and(|a| m.model_slots(a).is_some_and(|s| s.dynamic));
        if is_dyn_handle {
            0u8
        } else if decl.and_then(|d| m.slots(&d.ty).ok()).unwrap_or(0) <= 8 {
            1u8
        } else {
            2u8
        }
    });
    order.extend(non_params);
    let mut param_slots = 0u32;
    let mut dyn_scratch = None;
    let mut slot_ranges = Vec::with_capacity(order.len() + 1);
    for (n, l) in order.iter().enumerate() {
        if n == body.params.len() && m.has_dynamic_models() && next < 127 {
            dyn_scratch = Some(next as u16);
            slot_ranges.push((next as u16, 1));
            next += 1;
        }
        let decl = body
            .locals
            .get(l.0 as usize)
            .ok_or_else(|| format!("unknown local #{}", l.0))?;
        let s = if model_self.is_some_and(|ms| ms.local == *l && !ms.dynamic) {
            0
        } else {
            u32::from(m.slots(&decl.ty)?)
        };
        let off = u16::try_from(next).map_err(|_| "more than 65535 local slots".to_string())?;
        local_off[l.0 as usize] = off;
        if s > 0 {
            slot_ranges.push((off, s as u16));
        }
        next += s;
        if n < body.params.len() {
            param_slots += s;
        }
    }
    if dyn_scratch.is_none() && m.has_dynamic_models() && next < 127 {
        dyn_scratch = Some(next as u16);
        slot_ranges.push((next as u16, 1));
        next += 1;
    }
    let ret_slots = m.slots(&def.ret)?;
    let mut cx = FnCx {
        site: Default::default(),
        m,
        code: Vec::new(),
        depth: 0,
        max_depth: 0,
        local_off: std::cell::RefCell::new(local_off),
        slot_ranges: std::cell::RefCell::new(slot_ranges),
        next_local: std::cell::Cell::new(next),
        loops: Vec::new(),
        reachable: true,
        ret_slots,
        locals_ty: body.locals.iter().map(|l| l.ty.clone()).collect(),
        model_self,
        has_mut_model_param,
        queries: 0,
        dyn_scratch,
        comp_writebacks: Vec::new(),
        can_writeback_comp_ref: false,
    };
    cx.expr_n(&body.value, ret_slots)?;
    if cx.reachable {
        cx.ret()?;
    }
    let local_slots = u16::try_from(cx.next_local.get())
        .map_err(|_| "more than 65535 local slots".to_string())?;
    let max_stack =
        u16::try_from(cx.max_depth).map_err(|_| "operand stack too deep".to_string())?;
    let param_slots = u16::try_from(param_slots).map_err(|_| "too many parameter slots")?;
    super::peephole::optimize(
        &mut cx.code,
        local_slots,
        param_slots,
        &cx.slot_ranges.borrow(),
    );
    Ok(CodegenFn {
        name: def.name.clone(),
        source: id,
        flags: SCOPED_STRINGS,
        param_slots,
        ret_slots,
        local_slots,
        max_stack,
        code: cx.code,
    })
}

/// Wrapper entry point invoked across the single-`Val` host/runtime ABI: it
/// unpacks the arguments, calls `id`, and packs the result.
pub(super) fn compile_role_entry(
    m: &mut ModCx<'_>,
    id: FnId,
    params: &[super::boundary::Repr],
    ret: &super::boundary::Repr,
) -> R<CodegenFn> {
    let def = m.program().func(id);
    let name = def.name.clone();
    let inner_ret = m.slots(&def.ret)?;
    let outer_ret = u16::from(inner_ret > 0);
    let arity = u16::try_from(params.len()).map_err(|_| "too many parameters")?;
    let target = m.fn_index(id)?;
    let mut cx = FnCx {
        site: Default::default(),
        m,
        code: Vec::new(),
        depth: 0,
        max_depth: 0,
        local_off: Default::default(),
        slot_ranges: Default::default(),
        next_local: std::cell::Cell::new(u32::from(arity)),
        loops: Vec::new(),
        reachable: true,
        ret_slots: outer_ret,
        locals_ty: Vec::new(),
        model_self: None,
        has_mut_model_param: false,
        queries: 0,
        dyn_scratch: None,
        comp_writebacks: Vec::new(),
        can_writeback_comp_ref: false,
    };
    for (i, r) in params.iter().enumerate() {
        cx.load_local(i as u16, 1)?;
        cx.unbox(r)?;
    }
    let pushed = cx.depth;
    cx.emit(
        Inst::new(Op::CallN, 0, target),
        pushed,
        u32::from(inner_ret),
    )?;
    if inner_ret > 0 {
        cx.boxed(ret)?;
    }
    cx.emit(Inst::op(Op::Ret), u32::from(outer_ret), 0)?;
    let local_slots = u16::try_from(cx.next_local.get())
        .map_err(|_| "more than 65535 local slots".to_string())?;
    let max_stack =
        u16::try_from(cx.max_depth).map_err(|_| "operand stack too deep".to_string())?;
    super::peephole::optimize(&mut cx.code, local_slots, arity, &cx.slot_ranges.borrow());
    Ok(CodegenFn {
        name,
        source: id,
        flags: SCOPED_STRINGS,
        param_slots: arity,
        ret_slots: outer_ret,
        local_slots,
        max_stack,
        code: cx.code,
    })
}

/// The init function of model `adt`: call `new` and store each field of
/// the returned value into the new instance, untracked. The instance is
/// addressed by the model's selector, as in its methods.
/// Fields without schema slots (owned child models) are dropped; the
/// child's own init fills it.
pub(super) fn compile_model_init(
    m: &mut ModCx<'_>,
    adt: miril::hir::DefId,
    new: FnId,
) -> R<CodegenFn> {
    let ty = Ty::Adt(adt);
    let n = m.slots(&ty)?;
    let target = m.fn_index(new)?;
    let mut cx = FnCx {
        site: Default::default(),
        m,
        code: Vec::new(),
        depth: 0,
        max_depth: 0,
        local_off: Default::default(),
        slot_ranges: Default::default(),
        next_local: Default::default(),
        loops: Vec::new(),
        reachable: true,
        ret_slots: 0,
        locals_ty: Vec::new(),
        model_self: None,
        has_mut_model_param: false,
        queries: 0,
        dyn_scratch: None,
        comp_writebacks: Vec::new(),
        can_writeback_comp_ref: false,
    };
    cx.emit(Inst::new(Op::CallN, 0, target), 0, u32::from(n))?;
    let t = cx.alloc_temp(n)?;
    cx.store_local(t, n)?;
    cx.initialize_model(adt, t)?;
    cx.emit(Inst::op(Op::Ret), 0, 0)?;
    let local_slots = u16::try_from(cx.next_local.get())
        .map_err(|_| "more than 65535 local slots".to_string())?;
    let max_stack =
        u16::try_from(cx.max_depth).map_err(|_| "operand stack too deep".to_string())?;
    super::peephole::optimize(&mut cx.code, local_slots, 0, &cx.slot_ranges.borrow());
    let name = format!("{}#init", cx.m.adt_name(adt));
    Ok(CodegenFn {
        name,
        source: new,
        flags: SCOPED_STRINGS,
        param_slots: 0,
        ret_slots: 0,
        local_slots,
        max_stack,
        code: cx.code,
    })
}

fn u8_count(n: u16) -> R<u8> {
    u8::try_from(n).map_err(|_| format!("{n} slots exceed one instruction (255)"))
}

impl FnCx<'_, '_> {
    /// Use the same field layout and boxed representations for a module
    /// initializer and for a value constructed in a preview entry.
    fn initialize_model(&mut self, adt: miril::hir::DefId, t: u16) -> R {
        let ty = Ty::Adt(adt);
        let slots = self.m.model_slots(adt).ok_or("model without a schema")?;
        let (selector, fields) = (slots.selector, slots.fields.clone());
        // Watch revisions after the declared fields are the VM's.
        let declared = self.m.adt_field_count(adt);
        for (i, field) in fields.iter().enumerate().take(declared) {
            let Some(field) = *field else { continue };
            let fty = self
                .m
                .adt_field_ty(adt, i as u32)
                .ok_or("model field out of range")?;
            let off = self.m.layout.field_offset(&ty, 0, i as u32)?;
            let k = self.slots(&fty)?;
            self.load_local(t + off, k)?;
            match self.m.field_storage(&fty)? {
                super::boundary::FieldStorage::Boxed(super::boundary::Repr::Direct)
                | super::boundary::FieldStorage::RawSlots(_) => {
                    for j in (0..k).rev() {
                        self.emit(Inst::new(Op::ModelStoreField, selector, field + j), 1, 0)?;
                    }
                }
                super::boundary::FieldStorage::Boxed(r) => {
                    self.boxed(&r)?;
                    self.emit(Inst::new(Op::ModelStoreField, selector, field), 1, 0)?;
                }
            }
        }
        // Populate any direct owned `ModelList`, `ModelMap`, or `ModelSet` fields on this singleton model.
        let has_direct_collections = (0..declared).any(|i| {
            self.m
                .model_slots(adt)
                .and_then(|s| s.children.get(i).copied().flatten())
                .is_some()
                && matches!(
                    self.m.adt_field_ty(adt, i as u32),
                    Some(Ty::ModelList(..) | Ty::ModelMap(..) | Ty::ModelSet(..))
                )
        });
        if has_direct_collections {
            self.m.module.row_access = self
                .m
                .module
                .row_access
                .union(mirvm::format::CapabilityMask::ECS_SYSTEMS);
            let t_owner = self.alloc_temp(1)?;
            self.emit(
                Inst::new(Op::ReadModelBinding, 0, u16::from(selector)),
                0,
                1,
            )?;
            self.store_local(t_owner, 1)?;
            self.populate_nested_lists(adt, t_owner, t, false)?;
        }
        Ok(())
    }

    // ---- emission primitives -------------------------------------------------

    pub fn pc(&self) -> R<u16> {
        u16::try_from(self.code.len()).map_err(|_| "function longer than 65535 instructions".into())
    }

    pub fn emit(&mut self, inst: Inst, pops: u32, pushes: u32) -> R {
        if self.depth < pops {
            if self.reachable {
                return Err(format!(
                    "operand stack underflow at {:?} (depth {}, pops {pops})",
                    inst.op, self.depth
                ));
            }
            self.depth = pops;
        }
        self.depth = self.depth - pops + pushes;
        self.max_depth = self.max_depth.max(self.depth);
        self.pc()?;
        self.code.push(inst);
        // Initializers and direct field access can run without a compose export.
        if matches!(inst.op, Op::LocalCompLoadField | Op::LocalCompStoreField) {
            let access = &mut self.m.module.row_access;
            *access = access.union(mirvm::format::CapabilityMask::UI_TREE);
        }
        if matches!(inst.op, Op::Jump | Op::Ret | Op::Trap) {
            self.reachable = false;
        }
        Ok(())
    }

    /// Emit a forward jump; returns its position for [`Self::patch_here`].
    pub fn jump(&mut self, op: Op) -> R<usize> {
        let at = self.code.len();
        let pops = u32::from(op == Op::JumpIfFalse || op == Op::JumpIfTrue);
        self.emit(Inst::new(op, 0, 0), pops, 0)?;
        Ok(at)
    }

    /// Point the given jumps at the next instruction; it becomes reachable
    /// when any of them was.
    pub fn patch_here(&mut self, jumps: &[usize]) -> R {
        let pc = self.pc()?;
        for &j in jumps {
            self.code[j].imm = pc;
        }
        if !jumps.is_empty() {
            self.reachable = true;
        }
        Ok(())
    }

    pub fn alloc_temp(&mut self, slots: u16) -> R<u16> {
        let next = self.next_local.get();
        let o = u16::try_from(next).map_err(|_| "more than 65535 local slots")?;
        if slots > 0 {
            self.slot_ranges.borrow_mut().push((o, slots));
        }
        self.next_local.set(next + u32::from(slots));
        Ok(o)
    }

    pub fn local(&self, id: LocalId) -> R<(u16, &Ty)> {
        let unknown = || format!("unknown local #{}", id.0);
        let t = self.locals_ty.get(id.0 as usize).ok_or_else(unknown)?;
        let mut offsets = self.local_off.borrow_mut();
        let o = offsets.get_mut(id.0 as usize).ok_or_else(unknown)?;
        if *o == u16::MAX {
            let next = self.next_local.get();
            let s = self.m.slots(t)?;
            *o = u16::try_from(next).map_err(|_| "more than 65535 local slots")?;
            if s > 0 {
                self.slot_ranges.borrow_mut().push((*o, s));
            }
            self.next_local.set(next + u32::from(s));
        }
        Ok((*o, t))
    }

    pub fn slots(&self, ty: &Ty) -> R<u16> {
        self.m.slots(ty)
    }

    pub fn push_small(&mut self, v: i16) -> R {
        self.emit(Inst::new(Op::PushSmallI32, 0, v as u16), 0, 1)
    }

    pub fn push_u32(&mut self, v: u32) -> R {
        self.push_slot(ConstSlot::U32(v))
    }

    pub fn push_slot(&mut self, s: ConstSlot) -> R {
        match s {
            ConstSlot::Unit => self.emit(Inst::op(Op::PushUnit), 0, 1),
            ConstSlot::Bool(true) => self.emit(Inst::op(Op::PushTrue), 0, 1),
            ConstSlot::Bool(false) => self.emit(Inst::op(Op::PushFalse), 0, 1),
            ConstSlot::I32(v) if i16::try_from(v).is_ok() => self.push_small(v as i16),
            ConstSlot::FnRef(i) => self.emit(Inst::new(Op::PushFn, 0, i), 0, 1),
            ConstSlot::ConstRef(o) => self.emit(Inst::new(Op::ConstRef, 0, o), 0, 1),
            other => {
                let i = self.m.pool(other)?;
                self.emit(Inst::new(Op::PushConst, 0, i), 0, 1)
            }
        }
    }

    /// Push constant slots: one slot inline, more through constant data.
    pub fn push_slots(&mut self, slots: Vec<ConstSlot>) -> R {
        match slots.len() {
            0 => Ok(()),
            1 => self.push_slot(slots[0]),
            n => {
                let n = u16::try_from(n).map_err(|_| "constant too large")?;
                let o = self.m.data(slots)?;
                self.const_load(o, n)
            }
        }
    }

    fn const_load(&mut self, mut o: u16, mut n: u16) -> R {
        while n > 0 {
            let c = n.min(255);
            self.emit(Inst::new(Op::ConstLoad, c as u8, o), 0, u32::from(c))?;
            o += c;
            n -= c;
        }
        Ok(())
    }

    pub fn pop_slots(&mut self, mut n: u32) -> R {
        while n > 0 {
            let c = n.min(255);
            if c == 1 {
                self.emit(Inst::op(Op::Pop), 1, 0)?;
            } else {
                self.emit(Inst::new(Op::PopSlots, c as u8, 0), c, 0)?;
            }
            n -= c;
        }
        Ok(())
    }

    pub fn load_local(&mut self, mut o: u16, mut n: u16) -> R {
        while n > 0 {
            let c = n.min(255);
            if c == 1 && o <= u16::from(u8::MAX) {
                self.emit(Inst::new(Op::LoadLocal, o as u8, 0), 0, 1)?;
            } else {
                self.emit(Inst::new(Op::LoadSlots, c as u8, o), 0, u32::from(c))?;
            }
            o += c;
            n -= c;
        }
        Ok(())
    }

    pub fn store_local(&mut self, o: u16, n: u16) -> R {
        // The highest slots are on top: store the last chunk first.
        let mut rest = n;
        while rest > 0 {
            let c = if rest % 255 == 0 { 255 } else { rest % 255 };
            rest -= c;
            let slot = o + rest;
            if c == 1 && slot <= u16::from(u8::MAX) {
                self.emit(Inst::new(Op::StoreLocal, slot as u8, 0), 1, 0)?;
            } else {
                self.emit(Inst::new(Op::StoreSlots, c as u8, slot), u32::from(c), 0)?;
            }
        }
        Ok(())
    }

    pub fn trap(&mut self, code: u16) -> R {
        self.emit(Inst::new(Op::Trap, 0, code), 0, 0)
    }

    // ---- places ----------------------------------------------------------------

    /// Add `k` slots to the reference on top of the stack.
    pub fn ref_add(&mut self, k: u16) -> R {
        if k > 0 {
            self.emit(Inst::new(Op::RefOffset, 0, k), 1, 1)?;
        }
        Ok(())
    }

    /// Turn a place into a reference value on the stack.
    pub fn place_ref(&mut self, p: Place) -> R {
        match p {
            Place::Local(o) => {
                // Zero-sized locals/temps may sit at offset == next_local; ensure
                // the frame includes slot `o` so `LocalRef(o)` passes verification.
                if u32::from(o) >= self.next_local.get() {
                    self.next_local.set(u32::from(o) + 1);
                }
                self.emit(Inst::new(Op::LocalRef, 0, o), 0, 1)
            }
            Place::Const(o) => self.emit(Inst::new(Op::ConstRef, 0, o), 0, 1),
            Place::Ref(k) => self.ref_add(k),
            Place::Model { selector, field } => {
                self.emit(Inst::new(Op::ModelRef, selector, field), 0, 1)
            }
            Place::Boxed { .. } => {
                // Shared borrows read an unpacked copy.
                let o = self.unbox_field(p)?;
                self.emit(Inst::new(Op::LocalRef, 0, o), 0, 1)
            }
            Place::Component { .. } | Place::NativeComp { .. } => {
                Err("a component field is not borrowed; copy it into a local first".into())
            }
        }
    }

    /// Unpack a boxed model field into a temporary; the local offset of the
    /// place inside it.
    pub(super) fn unbox_field(&mut self, p: Place) -> R<u16> {
        let Place::Boxed {
            selector,
            field,
            repr,
            off,
        } = p
        else {
            return Err("not a boxed field".into());
        };
        let r = self.m.reprs[usize::from(repr)].clone();
        self.emit(Inst::new(self.model_load_op(), selector, field), 0, 1)?;
        let before = self.depth;
        self.unbox(&r)?;
        let n = u16::try_from(self.depth + 1 - before).map_err(|_| "field too large")?;
        let t = self.alloc_temp(n)?;
        self.store_local(t, n)?;
        Ok(t + off)
    }

    fn model_load_op(&self) -> Op {
        if self.model_self.is_some_and(|ms| ms.mutable) {
            Op::ModelLoadFieldUntracked
        } else {
            Op::ModelLoadField
        }
    }

    /// Return the `ret_slots` on top of the stack; a `&mut self` model
    /// method publishes its field writes first.
    fn ret(&mut self) -> R {
        if let Some(ms) = self.model_self
            && ms.mutable
        {
            let imm = if ms.result { Inst::COMMIT_RESULT } else { 0 };
            self.emit(Inst::new(Op::ModelCommit, ms.selector, imm), 0, 0)?;
        }
        self.emit(Inst::op(Op::Ret), u32::from(self.ret_slots), 0)
    }

    /// The `#[model]` struct an expression denotes: the receiver of a model
    /// method, or an owned child model reached through its fields.
    ///
    /// A reference to a laid-out model is a handle to its one registered
    /// instance, wherever it is held (a parameter, a struct or component
    /// field, a result): its fields are read through the model's selector.
    fn model_of(&self, e: &Expr) -> Option<miril::hir::DefId> {
        if let Some(adt) = self.handle_model(&e.ty) {
            return Some(adt);
        }
        match &e.kind {
            ExprKind::Deref(x) | ExprKind::Ref(_, x) => self.model_of(x),
            ExprKind::Field(base, i) => {
                let parent = self.model_of(base)?;
                match self.m.adt_field_ty(parent, *i)? {
                    Ty::Adt(child) if self.m.model_slots(child).is_some() => Some(child),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The laid-out model a reference type points at, through any number
    /// of references.
    fn handle_model(&self, ty: &Ty) -> Option<miril::hir::DefId> {
        self.m.handle_model(ty)
    }

    /// Evaluate, for its effects only, an expression that denotes a model
    /// through its handle: the model is reached through its selector, but a
    /// call computing the handle still runs.
    pub(super) fn model_effects(&mut self, e: &Expr) -> R {
        match &e.kind {
            ExprKind::Local(_)
            | ExprKind::ComponentRow { .. }
            | ExprKind::Static(_)
            | ExprKind::ModelHandle(_) => Ok(()),
            ExprKind::Deref(x) | ExprKind::Ref(_, x) | ExprKind::Field(x, _) => {
                self.model_effects(x)
            }
            _ => {
                let n = self.slots(&e.ty)?;
                self.expr_body(e)?;
                self.pop_slots(u32::from(n))
            }
        }
    }

    /// Load `n` slots at offset `k` of a place (consumes a `Place::Ref`).
    pub fn load(&mut self, p: Place, n: u16, k: u16) -> R {
        let p = p.shift(k)?;
        match p {
            Place::Local(o) => self.load_local(o, n),
            Place::Const(o) => self.const_load(o, n),
            Place::Ref(x) if n <= 255 => {
                self.emit(Inst::new(Op::RefLoad, n as u8, x), 1, u32::from(n))
            }
            Place::Model { selector, field } => {
                let op = self.model_load_op();
                for j in 0..n {
                    self.emit(Inst::new(op, selector, field + j), 0, 1)?;
                }
                Ok(())
            }
            Place::Boxed { .. } => {
                let o = self.unbox_field(p)?;
                self.load_local(o, n)
            }
            Place::Component {
                entity,
                comp,
                field,
            } => {
                for j in 0..n {
                    let field =
                        u8::try_from(u16::from(field) + j).map_err(|_| "component field index")?;
                    self.load_local(entity, 1)?;
                    self.emit(Inst::new(Op::LocalCompLoadField, field, comp), 1, 1)?;
                }
                Ok(())
            }
            Place::NativeComp {
                entity,
                namespace,
                get,
                slots,
                off,
                ..
            } => {
                self.native_comp_get(entity, namespace, get, slots)?;
                if off == 0 && n == slots {
                    return Ok(());
                }
                let t = self.alloc_temp(slots)?;
                self.store_local(t, slots)?;
                self.load_local(t + off, n)
            }
            Place::Ref(x) => {
                let t = self.alloc_temp(1)?;
                self.store_local(t, 1)?;
                let mut done = 0;
                while done < n {
                    let c = (n - done).min(255);
                    self.load_local(t, 1)?;
                    self.emit(Inst::new(Op::RefLoad, c as u8, x + done), 1, u32::from(c))?;
                    done += c;
                }
                Ok(())
            }
        }
    }

    /// Store `n` slots from the top of the stack into a place (for a
    /// `Place::Ref` the reference is below the value).
    pub fn store(&mut self, p: Place, n: u16) -> R {
        match p {
            Place::Local(o) => self.store_local(o, n),
            Place::Const(_) => Err("assignment to a constant or static place".into()),
            Place::Model { .. } | Place::Boxed { .. }
                if !self.model_self.is_some_and(|ms| ms.mutable) && !self.has_mut_model_param =>
            {
                Err("a model changes through its methods".into())
            }
            Place::Model { selector, field } => {
                for j in (0..n).rev() {
                    self.emit(Inst::new(Op::ModelStoreField, selector, field + j), 1, 0)?;
                }
                Ok(())
            }
            Place::Boxed {
                selector,
                field,
                repr,
                off,
            } => {
                if off != 0 {
                    return Err(
                        "a model field of this type is assigned as a whole, not in part".into(),
                    );
                }
                let r = self.m.reprs[usize::from(repr)].clone();
                self.boxed(&r)?;
                self.emit(Inst::new(Op::ModelStoreField, selector, field), 1, 0)
            }
            Place::Ref(x) => {
                let c = u8_count(n)?;
                self.emit(Inst::new(Op::RefStore, c, x), 1 + u32::from(n), 0)
            }
            Place::Component {
                entity,
                comp,
                field,
            } => {
                let t = self.alloc_temp(n)?;
                self.store_local(t, n)?;
                for j in 0..n {
                    let field =
                        u8::try_from(u16::from(field) + j).map_err(|_| "component field index")?;
                    self.load_local(entity, 1)?;
                    self.load_local(t + j, 1)?;
                    self.emit(Inst::new(Op::LocalCompStoreField, field, comp), 2, 0)?;
                }
                Ok(())
            }
            Place::NativeComp {
                entity,
                namespace,
                get,
                set,
                slots,
                off,
            } => {
                let v = self.alloc_temp(n)?;
                self.store_local(v, n)?;
                let whole = if off == 0 && n == slots {
                    v
                } else {
                    // Part of the field: read it, patch the part, write it.
                    self.native_comp_get(entity, namespace, get, slots)?;
                    let f = self.alloc_temp(slots)?;
                    self.store_local(f, slots)?;
                    self.load_local(v, n)?;
                    self.store_local(f + off, n)?;
                    f
                };
                let args = u16::from(entity.is_some()) + slots;
                if let Some(entity) = entity {
                    self.load_local(entity, 1)?;
                }
                self.load_local(whole, slots)?;
                let i = self.m.import(namespace, set, args, 0, self.site)?;
                self.emit(Inst::new(Op::NativeCall, 0, i), u32::from(args), 0)
            }
        }
    }

    /// Push the `slots` slots native callable `get` reads from the
    /// component on the entity in local `entity`, or from the resource.
    fn native_comp_get(&mut self, entity: Option<u16>, namespace: &str, get: u16, slots: u16) -> R {
        let args = u16::from(entity.is_some());
        if let Some(entity) = entity {
            self.load_local(entity, 1)?;
        }
        let i = self.m.import(namespace, get, args, slots, self.site)?;
        self.emit(
            Inst::new(Op::NativeCall, 0, i),
            u32::from(args),
            u32::from(slots),
        )
    }

    /// A described resource a `res!(mut T)` names, as the place of its
    /// whole value; fields are places into it.
    fn native_resource_place(&mut self, e: &Expr) -> R<Option<Place>> {
        match &e.kind {
            ExprKind::ResourceRow { namespace, get } => {
                let value_ty = match &e.ty {
                    Ty::Ref(_, inner) => (**inner).clone(),
                    t => t.clone(),
                };
                Ok(Some(Place::NativeComp {
                    entity: None,
                    namespace,
                    get: *get,
                    set: *get + 1,
                    slots: self.slots(&value_ty)?,
                    off: 0,
                }))
            }
            ExprKind::Deref(x) if matches!(x.kind, ExprKind::ResourceRow { .. }) => {
                self.native_resource_place(x)
            }
            _ => Ok(None),
        }
    }

    /// The module-local component a query row expression names: the entity
    /// local and the component struct.
    fn component_of(&self, e: &Expr) -> Option<(LocalId, miril::hir::DefId)> {
        match &e.kind {
            ExprKind::ComponentRow {
                entity,
                comp: CompRef::Local(comp),
            } => Some((*entity, *comp)),
            ExprKind::Deref(x) => self.component_of(x),
            _ => None,
        }
    }

    /// The described component a query row expression names: the entity
    /// local and the component.
    fn native_component_of(&self, e: &Expr) -> Option<(LocalId, NativeComp)> {
        match &e.kind {
            ExprKind::ComponentRow {
                entity,
                comp: CompRef::Native(comp),
            } => Some((*entity, *comp)),
            ExprKind::Deref(x) => self.native_component_of(x),
            _ => None,
        }
    }

    /// A field of a described component row, or the whole row, as a place.
    fn native_component_place(&mut self, e: &Expr) -> R<Option<Place>> {
        if let ExprKind::Field(base, i) = &e.kind
            && let Some((entity, comp)) = self.native_component_of(base)
        {
            let index = u16::try_from(*i).map_err(|_| "component field index")?;
            let get = comp.id + comp.desc.field_offset(index);
            return Ok(Some(Place::NativeComp {
                entity: Some(self.local(entity)?.0),
                namespace: comp.namespace,
                get,
                set: get + 1,
                slots: self.slots(&e.ty)?,
                off: 0,
            }));
        }
        let Some((entity, comp)) = self.native_component_of(e) else {
            return Ok(None);
        };
        let value_ty = match &e.ty {
            Ty::Ref(_, inner) => (**inner).clone(),
            t => t.clone(),
        };
        Ok(Some(Place::NativeComp {
            entity: Some(self.local(entity)?.0),
            namespace: comp.namespace,
            get: comp.id + comp.desc.get_offset(),
            set: comp.id + comp.desc.write_offset(),
            slots: self.slots(&value_ty)?,
            off: 0,
        }))
    }

    /// Emit the address computation of `e`. A non-place operand is evaluated
    /// into a temporary.
    pub fn place(&mut self, e: &Expr) -> R<Place> {
        self.place_in(e, false)
    }

    /// [`Self::place`] of a place the code writes or borrows mutably: an
    /// element of a vector held in a model field is reached through the
    /// field, so the write updates the model.
    pub fn place_mut(&mut self, e: &Expr) -> R<Place> {
        self.place_in(e, true)
    }

    fn place_in(&mut self, e: &Expr, write: bool) -> R<Place> {
        if let ExprKind::Field(base, i) = &e.kind
            && let Some(adt) = self.model_of(base)
        {
            let (dynamic, static_selector, field_slot) = {
                let slots = self.m.model_slots(adt).ok_or("model without a schema")?;
                (
                    slots.dynamic,
                    slots.selector,
                    slots.fields.get(*i as usize).copied().flatten(),
                )
            };
            let selector = if dynamic {
                self.dynamic_selector(base)?
            } else {
                self.model_effects(base)?;
                static_selector
            };
            return match field_slot {
                Some(field) => match self.m.field_storage(&e.ty)? {
                    super::boundary::FieldStorage::Boxed(super::boundary::Repr::Direct)
                    | super::boundary::FieldStorage::RawSlots(_) => {
                        Ok(Place::Model { selector, field })
                    }
                    super::boundary::FieldStorage::Boxed(r) => {
                        let repr = u16::try_from(self.m.reprs.len())
                            .map_err(|_| "too many boxed fields")?;
                        self.m.reprs.push(r);
                        Ok(Place::Boxed {
                            selector,
                            field,
                            repr,
                            off: 0,
                        })
                    }
                },
                None => Err(format!(
                    "field #{i} of model `{}` is an owned model or document, not a value",
                    self.m.adt_name(adt)
                )),
            };
        }
        if self
            .model_of(e)
            .is_some_and(|adt| !self.m.model_slots(adt).is_some_and(|s| s.dynamic))
        {
            return Err("a model is not a value; use its fields and methods".into());
        }
        if let Some(p) = self.native_component_place(e)? {
            return Ok(p);
        }
        if let Some(p) = self.native_resource_place(e)? {
            return Ok(p);
        }
        if let ExprKind::Field(base, i) = &e.kind
            && let Some((entity, adt)) = self.component_of(base)
        {
            if !self.m.is_plain_component_field(&e.ty)
                && matches!(self.m.repr(&e.ty), Ok(r) if r != super::boundary::Repr::Direct)
            {
                return Err(format!(
                    "field #{i} of component `{}` is held in a form typed code does not read yet",
                    self.m.adt_name(adt)
                ));
            }
            let comp = self.m.component_id(adt)?;
            let field = self.m.component_field_offset(adt, *i)?;
            let entity = self.local(entity)?.0;
            return Ok(Place::Component {
                entity,
                comp,
                field,
            });
        }
        if self.component_of(e).is_some() {
            return Err("a query row is used through its fields".into());
        }
        match &e.kind {
            ExprKind::Local(id) => Ok(Place::Local(self.local(*id)?.0)),
            ExprKind::Static(def) => Ok(Place::Const(self.m.item_data(*def)?)),
            ExprKind::Field(base, i) => {
                let (p, ty) = match &base.ty {
                    Ty::Ref(_, inner) => {
                        self.expr(base)?;
                        (Place::Ref(0), (**inner).clone())
                    }
                    t => (self.place_in(base, write)?, t.clone()),
                };
                let off = self.m.layout.field_offset(&ty, 0, *i)?;
                p.shift(off)
            }
            ExprKind::Index(base, idx) => self.index_place(base, idx, write),
            ExprKind::Deref(inner) => match &inner.ty {
                Ty::Ref(_, t) if !matches!(**t, Ty::Str | Ty::Slice(_)) => {
                    self.expr(inner)?;
                    Ok(Place::Ref(0))
                }
                t => Err(format!("dereference of `{t}` is not a sized place")),
            },
            _ => {
                let n = self.slots(&e.ty)?;
                self.expr_n(e, n)?;
                let t = self.alloc_temp(n)?;
                self.store_local(t, n)?;
                Ok(Place::Local(t))
            }
        }
    }

    /// Push the (reference, length) pair of a slice operand: `base` of type
    /// `[T]` (through `Deref`) or `&[T]`.
    fn slice_parts(&mut self, base: &Expr) -> R<Option<Ty>> {
        match (&base.kind, &base.ty) {
            (ExprKind::Deref(inner), Ty::Slice(t)) => {
                self.expr_n(inner, 2)?;
                Ok(Some((**t).clone()))
            }
            (_, Ty::Ref(_, s)) => match &**s {
                Ty::Slice(t) => {
                    self.expr_n(base, 2)?;
                    Ok(Some((**t).clone()))
                }
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn elem_slots(&self, t: &Ty) -> R<u8> {
        let e = self.slots(t)?;
        if e == 0 {
            return Err("indexing a sequence of zero-sized elements".into());
        }
        u8_count(e)
    }

    fn index_place(&mut self, base: &Expr, idx: &Expr, write: bool) -> R<Place> {
        let arr = match &base.ty {
            Ty::Array(t, n) => Some((false, (**t).clone(), *n)),
            Ty::Ref(_, inner) => match &**inner {
                Ty::Array(t, n) => Some((true, (**t).clone(), *n)),
                _ => None,
            },
            _ => None,
        };
        if let Some((through_ref, t, n)) = arr {
            let e = self.elem_slots(&t)?;
            let base_place = if through_ref {
                self.expr(base)?;
                Place::Ref(0)
            } else {
                self.place_in(base, write)?
            };
            if let ExprKind::Lit(Lit::Int(i)) = idx.kind
                && i >= 0
                && i < i128::from(n)
            {
                return base_place.shift(u16::from(e) * i as u16);
            }
            self.place_ref(base_place)?;
            self.expr_n(idx, 1)?;
            let len = u16::try_from(n).map_err(|_| "array longer than 65535")?;
            self.emit(Inst::new(Op::IndexRef, e, len), 2, 1)?;
            return Ok(Place::Ref(0));
        }
        if let Some(t) = self.slice_parts(base)? {
            let e = self.elem_slots(&t)?;
            self.expr_n(idx, 1)?;
            self.emit(Inst::new(Op::IndexRefDyn, e, 0), 3, 1)?;
            return Ok(Place::Ref(0));
        }
        if matches!(base.ty.peel_refs(), Ty::Vec(_)) {
            if write {
                // The vector by reference: through a model field, the
                // element write updates the model.
                match &base.ty {
                    Ty::Vec(_) => match self.place_in(base, true)? {
                        p @ Place::Model { .. } => self.place_ref(p)?,
                        p => self.load(p, 1, 0)?,
                    },
                    _ => self.expr(base)?,
                }
                self.expr_n(idx, 1)?;
                self.intrinsic("Vec::index_mut", 2, 1)?;
                return Ok(Place::Ref(0));
            }
            self.handle(base)?;
            self.expr_n(idx, 1)?;
            self.intrinsic("Vec::index_ref", 2, 1)?;
            return Ok(Place::Ref(0));
        }
        Err(format!("cannot index a value of type `{}`", base.ty))
    }

    /// Push the one-slot handle of a `String` / `&str` / `Vec` operand,
    /// loading through references.
    pub fn handle(&mut self, e: &Expr) -> R {
        if let (ExprKind::Deref(inner), Ty::Str) = (&e.kind, &e.ty) {
            return self.expr_n(inner, 1);
        }
        self.expr(e)?;
        let mut ty = &e.ty;
        while let Ty::Ref(_, inner) = ty {
            if **inner == Ty::Str {
                break;
            }
            self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
            ty = inner;
        }
        Ok(())
    }

    /// Element slots of a `Vec` type and whether its elements own strings
    /// or vectors.
    fn vec_elem(&self, ty: &Ty) -> R<(u16, bool)> {
        let Ty::Vec(t) = ty else {
            return Err(format!("`{ty}` is not a `Vec`"));
        };
        Ok((self.slots(t)?, self.m.layout.owns_heap(t)?))
    }

    fn intrinsic(&mut self, name: &str, params: u16, rets: u16) -> R {
        let id = intrinsic_id(name).ok_or_else(|| format!("unknown intrinsic `{name}`"))?;
        let i = self.m.import(LANG_NAMESPACE, id, params, rets, self.site)?;
        self.emit(
            Inst::new(Op::NativeCall, 0, i),
            u32::from(params),
            u32::from(rets),
        )
    }

    // ---- expressions -------------------------------------------------------

    /// Evaluate `e` straight into the local slots starting at `off`.
    /// Aggregate literals are written field by field so that large values
    /// never sit on the operand stack as a whole. `e` must not read the
    /// destination (used for fresh `let` bindings).
    pub fn expr_into(&mut self, e: &Expr, off: u16) -> R {
        let at = |base: u16, k: u16| {
            base.checked_add(k)
                .ok_or_else(|| "slot offset overflow".to_string())
        };
        match &e.kind {
            ExprKind::Adt {
                ty,
                variant,
                fields,
            } => self.variant_into(ty, *variant, &fields.iter().collect::<Vec<_>>(), off),
            ExprKind::LangVariant { variant, value } => {
                let fields: Vec<&Expr> = value.iter().map(|b| &**b).collect();
                self.variant_into(&e.ty, *variant, &fields, off)
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
                let mut k = 0u16;
                for x in xs {
                    self.expr_into(x, at(off, k)?)?;
                    k = at(k, self.slots(&x.ty)?)?;
                }
                Ok(())
            }
            ExprKind::Repeat(x, count) if *count > 0 => {
                let n = self.slots(&x.ty)?;
                self.expr_into(x, off)?;
                if n == 0 || *count == 1 {
                    return Ok(());
                }
                let total_slots = u16::try_from(*count)
                    .ok()
                    .and_then(|c| c.checked_mul(n))
                    .ok_or("array too long")?;
                // Copy via doubling chunks bounded by remaining stack headroom so
                // large repeat initializers like `[0; 256]` emit O(count / chunk)
                // bulk copies without exceeding `MAX_STACK_DEPTH`.
                let max_chunk = (mirvm::format::MAX_STACK_DEPTH as u32)
                    .saturating_sub(self.depth)
                    .min(32) as u16;
                if n <= max_chunk {
                    let mut filled = n;
                    while filled < total_slots {
                        let remaining = total_slots - filled;
                        let chunk = filled.min(remaining).min(max_chunk);
                        self.load_local(off, chunk)?;
                        self.store_local(at(off, filled)?, chunk)?;
                        filled += chunk;
                    }
                } else {
                    for i in 1..*count {
                        let i = u16::try_from(i).map_err(|_| "array too long")?;
                        self.load_local(off, n)?;
                        self.store_local(at(off, i.checked_mul(n).ok_or("array too long")?)?, n)?;
                    }
                }
                Ok(())
            }
            _ => {
                let n = self.slots(&e.ty)?;
                self.expr_n(e, n)?;
                self.store_local(off, n)
            }
        }
    }

    fn variant_into(&mut self, ty: &Ty, variant: u32, fields: &[&Expr], off: u16) -> R {
        let is_enum = self.m.layout.is_enum(ty)?;
        if is_enum {
            self.push_u32(variant)?;
            self.store_local(off, 1)?;
        }
        let mut used = u16::from(is_enum);
        for (i, f) in fields.iter().enumerate() {
            let fo = self.m.layout.field_offset(ty, variant, i as u32)?;
            let at = off
                .checked_add(fo)
                .ok_or_else(|| "slot offset overflow".to_string())?;
            self.expr_into(f, at)?;
            used = used.max(fo.saturating_add(self.slots(&f.ty)?));
        }
        if is_enum {
            let total = self.slots(ty)?;
            for k in used..total {
                self.emit(Inst::op(Op::PushUnit), 0, 1)?;
                self.store_local(
                    off.checked_add(k)
                        .ok_or_else(|| "slot offset overflow".to_string())?,
                    1,
                )?;
            }
        }
        Ok(())
    }

    /// Compile `e`, which must leave `want` slots (diverging code is allowed
    /// to leave anything).
    pub fn expr_n(&mut self, e: &Expr, want: u16) -> R {
        let d0 = self.depth;
        self.expr(e)?;
        let target = d0 + u32::from(want);
        if self.depth != target {
            if self.reachable {
                return Err(format!(
                    "expression of type `{}` left {} slots, expected {want}",
                    e.ty,
                    i64::from(self.depth) - i64::from(d0)
                ));
            }
            self.depth = target;
        }
        Ok(())
    }

    /// Compile `e`, pushing `slots(e.ty)` slots.
    pub fn expr(&mut self, e: &Expr) -> R {
        // Generated defaults such as TextInput::new() have an empty call
        // site. Attribute those to the nearest enclosing authored expression.
        let previous = self.site;
        if !e.span.is_empty() {
            self.site = e.span;
        }
        let result = self.expr_kind(e);
        self.site = previous;
        result?;
        if e.ty == Ty::Never && self.reachable {
            self.trap(trap::UNREACHABLE)?;
        }
        Ok(())
    }

    fn expr_kind(&mut self, e: &Expr) -> R {
        // A live `ModelListHandle<M>`, `ModelMapHandle<K, M>`, or `ModelSetHandle<K>`
        // accessed from a model field (`owner.list`, `self.map`, `self.set`) is
        // the 2-slot pair `(owner_handle, child_idx)`.
        if matches!(
            e.ty,
            Ty::ModelList(_, true) | Ty::ModelMap(_, _, true) | Ty::ModelSet(_, true)
        ) && let ExprKind::Field(base, i) = &e.kind
            && let Some(owner_adt) = self.model_of(base)
        {
            let child_idx = self
                .m
                .model_slots(owner_adt)
                .and_then(|s| s.children.get(*i as usize).copied().flatten())
                .ok_or_else(|| {
                    format!(
                        "field #{i} of model `{}` is not an owned model list",
                        self.m.adt_name(owner_adt)
                    )
                })?;
            self.emit_model_handle(base)?;
            return self.push_u32(u32::from(child_idx));
        }
        // A model handle is the `ModelSlot` handle of the module's registered
        // instance (singleton via `ReadModelBinding`, dynamic via runtime
        // handle or `Model::child`).
        if let Some(adt) = self.handle_model(&e.ty) {
            let dynamic = self
                .m
                .model_slots(adt)
                .ok_or("model without a schema")?
                .dynamic;
            if dynamic {
                return self.emit_model_handle(e);
            }
            self.model_effects(e)?;
            let selector = self
                .m
                .model_slots(adt)
                .ok_or("model without a schema")?
                .selector;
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
        self.expr_body(e)
    }

    /// [`Self::expr_kind`] of an expression, a model handle computed as
    /// written.
    fn expr_body(&mut self, e: &Expr) -> R {
        match &e.kind {
            ExprKind::Lit(l) => self.lit(l, &e.ty),
            ExprKind::Index(base, idx) => {
                if let ExprKind::Lit(Lit::Int(i)) = idx.kind
                    && i >= 0
                    && let Some(bs) = self.const_bytes(base)
                    && let Ok(index) = usize::try_from(i)
                    && let Some(&b) = bs.get(index)
                {
                    return self.push_u32(u32::from(b));
                }
                let n = self.slots(&e.ty)?;
                let p = self.place(e)?;
                self.load(p, n, 0)
            }
            ExprKind::Local(_) | ExprKind::Static(_) | ExprKind::Field(..) => {
                let n = self.slots(&e.ty)?;
                let p = self.place(e)?;
                self.load(p, n, 0)
            }
            ExprKind::Deref(_) => {
                let n = self.slots(&e.ty)?;
                let p = self.place(e)?;
                self.load(p, n, 0)
            }
            ExprKind::Const(def) => {
                let c = self
                    .m
                    .program()
                    .konst(*def)
                    .ok_or_else(|| format!("unknown constant #{}", def.0))?;
                let slots = self.m.const_slots(&c.value, &c.ty)?;
                if slots.len() <= 1 {
                    self.push_slots(slots)
                } else {
                    let n = u16::try_from(slots.len()).map_err(|_| "constant too large")?;
                    let o = self.m.item_data(*def)?;
                    self.const_load(o, n)
                }
            }
            ExprKind::FnPtr(id) => {
                let i = self.m.fn_index(*id)?;
                self.emit(Inst::new(Op::PushFn, 0, i), 0, 1)
            }
            ExprKind::Unary(op, a) => self.unary(*op, a, &e.ty),
            ExprKind::Binary(op, a, b) => self.binary(*op, a, b, &e.ty),
            ExprKind::Logic(op, a, b) => self.logic(*op, a, b),
            ExprKind::Assign(lhs, rhs) => {
                if let Some(adt) = self.model_of(lhs)
                    && matches!(rhs.ty, Ty::Adt(r) if r == adt)
                {
                    return self.assign_model_value(lhs, adt, rhs);
                }
                let n = self.slots(&lhs.ty)?;
                let p = self.place_mut(lhs)?;
                self.expr_n(rhs, n)?;
                self.store(p, n)
            }
            ExprKind::AssignOp(op, lhs, rhs) => self.assign_op(*op, lhs, rhs),
            ExprKind::Cast(a) => self.cast(a, &e.ty),
            ExprKind::Call { callee, args } => self.call(callee, args, &e.ty),
            ExprKind::SubSlice {
                base,
                start,
                end,
                inclusive,
            } => self.sub_slice(base, start.as_deref(), end.as_deref(), *inclusive, &e.ty),
            ExprKind::Ref(false, x) if matches!(x.kind, ExprKind::Deref(_)) => {
                match self.component_of(x) {
                    Some((entity, adt)) => self.row_copy_ref(entity, adt),
                    None => self.reference(x, false),
                }
            }
            ExprKind::Ref(mutable, x) => self.reference(x, *mutable),
            ExprKind::Unsize(x) => match &x.ty {
                Ty::Ref(_, inner) => match &**inner {
                    Ty::Array(_, n) => {
                        self.expr_n(x, 1)?;
                        self.push_u32(*n)
                    }
                    // The elements in the vector's storage and their count.
                    Ty::Vec(_) => {
                        self.handle(x)?;
                        self.emit(Inst::op(Op::VecData), 1, 2)
                    }
                    t => Err(format!("unsizing `&{t}` is not supported")),
                },
                t => Err(format!("unsizing `{t}` is not supported")),
            },
            ExprKind::Adt {
                ty,
                variant,
                fields,
            } => {
                let fields: Vec<&Expr> = fields.iter().collect();
                self.variant(ty, *variant, &fields)
            }
            ExprKind::LangVariant { variant, value } => {
                let fields: Vec<&Expr> = value.iter().map(|b| &**b).collect();
                self.variant(&e.ty, *variant, &fields)
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
                for x in xs {
                    let n = self.slots(&x.ty)?;
                    self.expr_n(x, n)?;
                }
                Ok(())
            }
            ExprKind::Repeat(x, count) => {
                let n = self.slots(&x.ty)?;
                self.expr_n(x, n)?;
                if *count == 0 {
                    return self.pop_slots(u32::from(n));
                }
                if n > 0 {
                    let c = u8_count(n)?;
                    for _ in 1..*count {
                        let inst = if c == 1 {
                            Inst::op(Op::Dup)
                        } else {
                            Inst::new(Op::DupSlots, c, 0)
                        };
                        self.emit(inst, u32::from(n), 2 * u32::from(n))?;
                    }
                }
                Ok(())
            }
            ExprKind::VecLit(xs) => {
                let (elem, owns) = self.vec_elem(&e.ty)?;
                let aux = if owns {
                    mirvm::heap::VEC_OWNS_ELEMENTS
                } else {
                    0
                };
                self.emit(Inst::new(Op::VecNew, aux, elem), 0, 1)?;
                for x in xs {
                    let n = self.slots(&x.ty)?;
                    self.emit(Inst::op(Op::Dup), 1, 2)?;
                    self.expr_n(x, n)?;
                    self.intrinsic("vec::push_handle", 1 + n, 0)?;
                }
                Ok(())
            }
            ExprKind::VecRepeat(x, count) => {
                let n = self.slots(&x.ty)?;
                let (_, owns) = self.vec_elem(&e.ty)?;
                self.expr_n(x, n)?;
                self.expr_n(count, 1)?;
                self.push_u32(u32::from(owns))?;
                self.intrinsic("vec::from_elem", n + 2, 1)
            }
            ExprKind::VariantIndex(x) => {
                let p = self.place(x)?;
                if self.m.layout.is_enum(&x.ty)? {
                    self.load(p, 1, 0)
                } else {
                    if let Place::Ref(_) = p {
                        self.pop_slots(1)?;
                    }
                    self.push_u32(0)
                }
            }
            ExprKind::Len(x) => self.len(x),
            ExprKind::Block(b) => self.block(b, &e.ty),
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => self.if_expr(cond, then, otherwise.as_deref(), &e.ty),
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, &e.ty),
            ExprKind::Loop { label, body } => self.loop_expr(*label, body, &e.ty),
            ExprKind::Query {
                filter,
                entity,
                label,
                body,
            } => self.query_loop(filter, *entity, *label, body),
            ExprKind::ComponentRow {
                entity,
                comp: CompRef::Local(adt),
            } if matches!(e.ty, Ty::Ref(false, _)) => self.row_copy_ref(*entity, *adt),
            ExprKind::ComponentRow { .. } => Err("a query row is used through its fields".into()),
            ExprKind::ResourceRow { .. } => {
                Err("a `res!(mut ..)` resource is used through its fields or `*`".into())
            }
            ExprKind::HasComponent { entity, comp } => {
                self.m.module.row_access = self
                    .m
                    .module
                    .row_access
                    .union(mirvm::format::CapabilityMask::ECS_SYSTEMS);
                let (entity, _) = self.local(*entity)?;
                self.load_local(entity, 1)?;
                let id = self.query_operand(*comp)?;
                self.emit(Inst::new(Op::HasComponent, 0, id), 1, 1)
            }
            ExprKind::Command { op, args, .. } => self.command(*op, args),
            ExprKind::Ui(_) => Err("`ui!` is only the body of a `#[compose]`".into()),
            ExprKind::ModuleEvent(adt) => {
                self.one_slot_fields(*adt, "event")?;
                for i in 0..self.m.adt_field_count(*adt) {
                    let i = u16::try_from(i).map_err(|_| "too many event fields")?;
                    self.emit(Inst::new(Op::LoadEventSlot, 0, i), 0, 1)?;
                }
                Ok(())
            }
            ExprKind::ModelHandle(adt) => {
                let selector = self
                    .m
                    .model_slots(*adt)
                    .ok_or("model without a schema")?
                    .selector;
                self.m.module.row_access = self
                    .m
                    .module
                    .row_access
                    .union(mirvm::format::CapabilityMask::ECS_SYSTEMS);
                self.emit(
                    Inst::new(Op::ReadModelBinding, 0, u16::from(selector)),
                    0,
                    1,
                )
            }
            ExprKind::Break { label, value } => {
                let i = self.loop_index(*label)?;
                if let Some(v) = value {
                    let n = self.slots(&v.ty)?;
                    self.expr_n(v, n)?;
                    if let Some((t, rn)) = self.loops[i].result {
                        self.store_local(t, rn)?;
                    } else {
                        self.pop_slots(u32::from(n))?;
                    }
                }
                let extra = self.depth.saturating_sub(self.loops[i].depth);
                self.pop_slots(extra)?;
                self.flush_comp_writebacks(self.loops[i].comp_writebacks)?;
                self.close_queries(self.loops[i].queries)?;
                let j = self.jump(Op::Jump)?;
                self.loops[i].breaks.push(j);
                Ok(())
            }
            ExprKind::Continue(label) => {
                let i = self.loop_index(*label)?;
                let extra = self.depth.saturating_sub(self.loops[i].depth);
                self.pop_slots(extra)?;
                self.flush_comp_writebacks(self.loops[i].comp_writebacks)?;
                self.close_queries(self.loops[i].queries)?;
                let start = self.loops[i].start;
                self.emit(Inst::new(Op::Jump, 0, start), 0, 0)
            }
            ExprKind::Return(v) => {
                if let Some(v) = v {
                    self.expr_n(v, self.ret_slots)?;
                } else if self.ret_slots != 0 {
                    return Err("`return` without value in a function returning a value".into());
                }
                self.flush_comp_writebacks(0)?;
                self.close_queries(0)?;
                self.ret()
            }
            ExprKind::Trap(kind, msg) => {
                let code = match kind {
                    TrapKind::Panic | TrapKind::Expect => trap::PANIC,
                    TrapKind::UnwrapNone => trap::UNWRAP_NONE,
                    TrapKind::UnwrapErr => trap::UNWRAP_ERR,
                    TrapKind::AssertFailed => trap::ASSERT,
                    TrapKind::Unreachable => trap::UNREACHABLE,
                    TrapKind::Todo => trap::TODO,
                };
                match msg {
                    // The message string sits on top of the stack (`aux = 1`).
                    Some(m) => {
                        self.expr_n(m, 1)?;
                        self.emit(Inst::new(Op::Trap, 1, code), 1, 0)
                    }
                    None => self.trap(code),
                }
            }
            ExprKind::Error => Err("error expression reached code generation".into()),
        }
    }

    fn lit(&mut self, l: &Lit, ty: &Ty) -> R {
        let v = match l {
            Lit::Bool(b) => ConstValue::Bool(*b),
            Lit::Int(i) => ConstValue::Int(*i),
            Lit::Float(f) => ConstValue::Float(*f),
            Lit::Char(c) => ConstValue::Char(*c),
            Lit::Str(s) => ConstValue::Str(s.clone()),
            Lit::Bytes(bs) => ConstValue::Bytes(bs.clone()),
            Lit::Unit => ConstValue::Unit,
        };
        if let (Lit::Int(i), Some(NumKind::I8 | NumKind::I16 | NumKind::I32)) =
            (l, ops::num_kind(ty))
            && let Ok(small) = i16::try_from(*i)
        {
            return self.push_small(small);
        }
        let slots = self.m.const_slots(&v, ty)?;
        self.push_slots(slots)
    }

    fn kind_of(&self, ty: &Ty) -> R<NumKind> {
        ops::num_kind(ty).ok_or_else(|| format!("`{ty}` is not a numeric type"))
    }

    fn unary(&mut self, op: UnOp, a: &Expr, ty: &Ty) -> R {
        let n = self.slots(ty)?;
        self.expr_n(a, n)?;
        let n = u32::from(n);
        match (op, ty) {
            (UnOp::Not, Ty::Bool) => self.emit(Inst::op(Op::Not), 1, 1),
            (UnOp::Not, _) => {
                let k = self.kind_of(ty)?;
                self.emit(ops::unary(UnaryOp::Not, k), n, n)
            }
            (UnOp::Neg, _) => {
                let k = self.kind_of(ty)?;
                self.emit(ops::unary(UnaryOp::Neg, k), n, n)
            }
        }
    }

    fn binary(&mut self, op: BinOp, a: &Expr, b: &Expr, ty: &Ty) -> R {
        if op.is_comparison() {
            return self.compare(op, a, b);
        }
        let k = self.kind_of(&a.ty)?;
        let n = u32::from(k.slots());
        self.expr_n(a, k.slots())?;
        let aop = match op {
            BinOp::Add => ArithOp::Add,
            BinOp::Sub => ArithOp::Sub,
            BinOp::Mul => ArithOp::Mul,
            BinOp::Div => ArithOp::Div,
            BinOp::Rem => ArithOp::Rem,
            BinOp::BitAnd => ArithOp::And,
            BinOp::BitOr => ArithOp::Or,
            BinOp::BitXor => ArithOp::Xor,
            BinOp::Shl => ArithOp::Shl,
            BinOp::Shr => ArithOp::Shr,
            _ => unreachable!("comparisons handled above"),
        };
        let rhs = if matches!(aop, ArithOp::Shl | ArithOp::Shr) {
            let bk = self.kind_of(&b.ty)?;
            self.expr_n(b, bk.slots())?;
            if bk.slots() == 2 {
                self.emit(ops::cast(bk, NumKind::U32), 2, 1)?;
            }
            1
        } else {
            self.expr_n(b, k.slots())?;
            n
        };
        self.emit(ops::arith(aop, k), n + rhs, n)?;
        if *ty == Ty::Bool {
            // Bitwise ops on bools produce an integer; turn it back into a Bool.
            self.push_small(0)?;
            self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        }
        Ok(())
    }

    fn compare(&mut self, op: BinOp, a: &Expr, b: &Expr) -> R {
        let cop = match op {
            BinOp::Eq => CmpOp::Eq,
            BinOp::Ne => CmpOp::Ne,
            BinOp::Lt => CmpOp::Lt,
            BinOp::Le => CmpOp::Le,
            BinOp::Gt => CmpOp::Gt,
            _ => CmpOp::Ge,
        };
        if let Some(k) = ops::num_kind(&a.ty) {
            self.expr_n(a, k.slots())?;
            self.expr_n(b, k.slots())?;
            return self.emit(ops::cmp(cop, k), 2 * u32::from(k.slots()), 1);
        }
        if is_string_like(&a.ty) && matches!(cop, CmpOp::Eq | CmpOp::Ne) {
            self.handle(a)?;
            self.handle(b)?;
            self.emit(Inst::op(Op::StrEq), 2, 1)?;
            if cop == CmpOp::Ne {
                self.emit(Inst::op(Op::Not), 1, 1)?;
            }
            return Ok(());
        }
        // A fieldless native enum is its tag.
        if let Ty::Extern(x) = &a.ty
            && let mirui_schema::api::TypeKind::Enum { variants } = x.desc.kind
            && variants.iter().all(|v| v.fields.is_empty())
            && matches!(cop, CmpOp::Eq | CmpOp::Ne)
        {
            self.expr_n(a, 1)?;
            self.expr_n(b, 1)?;
            return self.emit(ops::cmp(cop, NumKind::U32), 2, 1);
        }
        if self.slots(&a.ty)? == 0 {
            self.expr_n(a, 0)?;
            self.expr_n(b, 0)?;
            let eq = matches!(cop, CmpOp::Eq | CmpOp::Le | CmpOp::Ge);
            return self.push_slot(ConstSlot::Bool(eq));
        }
        Err(format!(
            "comparison `{}` on `{}` must be a trait call",
            op.symbol(),
            a.ty
        ))
    }

    fn logic(&mut self, op: LogicOp, a: &Expr, b: &Expr) -> R {
        self.expr_n(a, 1)?;
        let short = self.jump(match op {
            LogicOp::And => Op::JumpIfFalse,
            LogicOp::Or => Op::JumpIfTrue,
        })?;
        self.expr_n(b, 1)?;
        let end = self.jump(Op::Jump)?;
        let d = self.depth;
        self.patch_here(&[short])?;
        self.depth = d - 1;
        self.push_slot(ConstSlot::Bool(op == LogicOp::Or))?;
        self.patch_here(&[end])
    }

    fn assign_op(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) -> R {
        let k = self.kind_of(&lhs.ty)?;
        let n = k.slots();
        let p = self.place_mut(lhs)?;
        if let Place::Ref(_) = p {
            self.emit(Inst::op(Op::Dup), 1, 2)?;
        }
        self.load(p, n, 0)?;
        let aop = match op {
            BinOp::Add => ArithOp::Add,
            BinOp::Sub => ArithOp::Sub,
            BinOp::Mul => ArithOp::Mul,
            BinOp::Div => ArithOp::Div,
            BinOp::Rem => ArithOp::Rem,
            BinOp::BitAnd => ArithOp::And,
            BinOp::BitOr => ArithOp::Or,
            BinOp::BitXor => ArithOp::Xor,
            BinOp::Shl => ArithOp::Shl,
            BinOp::Shr => ArithOp::Shr,
            other => return Err(format!("`{}=` is not an operator", other.symbol())),
        };
        let rhs_slots = if matches!(aop, ArithOp::Shl | ArithOp::Shr) {
            let bk = self.kind_of(&rhs.ty)?;
            self.expr_n(rhs, bk.slots())?;
            if bk.slots() == 2 {
                self.emit(ops::cast(bk, NumKind::U32), 2, 1)?;
            }
            1
        } else {
            self.expr_n(rhs, n)?;
            u32::from(n)
        };
        self.emit(ops::arith(aop, k), u32::from(n) + rhs_slots, u32::from(n))?;
        if lhs.ty == Ty::Bool {
            self.push_small(0)?;
            self.emit(ops::cmp(CmpOp::Ne, NumKind::U32), 2, 1)?;
        }
        self.store(p, n)
    }

    fn cast(&mut self, a: &Expr, to_ty: &Ty) -> R {
        let to = self.kind_of(to_ty)?;
        if let Ty::Adt(def) = &a.ty {
            let adt = self
                .m
                .program()
                .adt(*def)
                .ok_or_else(|| format!("unknown ADT #{}", def.0))?;
            if adt.kind != AdtKind::Enum {
                return Err(format!("cannot cast struct `{}`", adt.name));
            }
            let discs: Vec<i128> = adt.variants.iter().map(|v| v.discriminant).collect();
            let p = self.place(a)?;
            self.load(p, 1, 0)?;
            if discs.iter().enumerate().all(|(i, d)| *d == i as i128) {
                if to != NumKind::U32 {
                    self.emit(ops::cast(NumKind::U32, to), 1, u32::from(to.slots()))?;
                }
                return Ok(());
            }
            let wide = discs.iter().any(|d| i32::try_from(*d).is_err());
            let (kind, table): (NumKind, Vec<ConstSlot>) = if wide {
                (
                    NumKind::I64,
                    discs
                        .iter()
                        .flat_map(|d| {
                            let b = *d as u64;
                            [ConstSlot::Word(b as u32), ConstSlot::Word((b >> 32) as u32)]
                        })
                        .collect(),
                )
            } else {
                (
                    NumKind::I32,
                    discs.iter().map(|d| ConstSlot::I32(*d as i32)).collect(),
                )
            };
            let o = self.m.data(table)?;
            let tag = self.alloc_temp(1)?;
            self.store_local(tag, 1)?;
            self.emit(Inst::new(Op::ConstRef, 0, o), 0, 1)?;
            self.load_local(tag, 1)?;
            let len = u16::try_from(discs.len()).map_err(|_| "too many variants")?;
            self.emit(Inst::new(Op::IndexRef, kind.slots() as u8, len), 2, 1)?;
            let ks = kind.slots();
            self.emit(Inst::new(Op::RefLoad, ks as u8, 0), 1, u32::from(ks))?;
            if kind != to {
                self.emit(ops::cast(kind, to), u32::from(ks), u32::from(to.slots()))?;
            }
            return Ok(());
        }
        let from = self.kind_of(&a.ty)?;
        self.expr_n(a, from.slots())?;
        if from != to {
            self.emit(
                ops::cast(from, to),
                u32::from(from.slots()),
                u32::from(to.slots()),
            )?;
        }
        Ok(())
    }

    fn call(&mut self, callee: &Callee, args: &[Expr], ret: &Ty) -> R {
        if let Callee::Intrinsic(name) = callee
            && let Some(key) = name.strip_prefix("style::constant::")
            && let [initializer] = args
        {
            // Never evaluate the initializer on the other arm of an if or match.
            // Both edges of the join leave one ordinary scoped native handle.
            let Ok(key) = key.parse::<u16>() else {
                return self.expr_n(initializer, 1);
            };
            self.emit(Inst::new(Op::LoadPreset, 0, key), 0, 2)?;
            let hit = self.jump(Op::JumpIfTrue)?;
            self.pop_slots(1)?;
            self.expr_n(initializer, 1)?;
            self.emit(Inst::new(Op::KeepPreset, 0, key), 1, 1)?;
            return self.patch_here(&[hit]);
        }
        // A module model as a typed installer passes it to a registration:
        // its model-slot handle.
        if let Callee::Intrinsic(name) = callee
            && let Some(adt) = name.strip_prefix("setup::model::")
        {
            let adt = miril::hir::DefId(adt.parse().map_err(|_| "malformed `setup::model`")?);
            let selector = self
                .m
                .model_slots(adt)
                .ok_or("an installer registers only module models")?
                .selector;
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
        if let Callee::Intrinsic(name) = callee
            && let Some(read) = name.strip_prefix("compose::animated")
        {
            return self.animated(read, args, ret);
        }
        if let Callee::Intrinsic(name) = callee
            && name == "event::self_entity"
        {
            return self.emit(Inst::op(Op::ReadSelfEntity), 0, 1);
        }
        if let Callee::Intrinsic(name) = callee
            && name.starts_with("ModelList::")
        {
            return self.model_list_intrinsic(name, args, ret);
        }
        if let Callee::Intrinsic(name) = callee
            && (name.starts_with("ModelMap::") || name.starts_with("ModelSet::"))
        {
            return self.model_collection_intrinsic(name, args, ret);
        }
        let rets = self.slots(ret)?;
        if let Callee::Indirect(f) = callee {
            self.expr_n(f, 1)?;
        }
        // A singleton model method's receiver names a module model; it is not
        // passed. A dynamic model method passes its 1-slot handle in local 0.
        let skip = match callee {
            Callee::Fn(id) => usize::from(
                self.m
                    .model_receiver(self.m.program().func(*id))
                    .is_some_and(|(_, _, _, dynamic)| !dynamic),
            ),
            _ => 0,
        };
        if skip == 1
            && let Some(recv) = args.first()
        {
            self.model_effects(recv)?;
        }
        // An erased callable's arguments and result cross padded to the
        // erased width of each type parameter.
        let erased = match callee {
            Callee::Native { item, .. } => erased_fn(item),
            _ => None,
        };
        if let Callee::Native {
            namespace,
            id,
            item,
            ..
        } = callee
            && let Some((recv, rest)) = args.split_first()
            && native_by_ref(item).is_some()
        {
            return self.native_ref_call(namespace, *id, item, recv, rest, ret);
        }
        let native = matches!(callee, Callee::Native { .. });
        let wb_base = self.comp_writebacks.len();
        let saved_wb = self.can_writeback_comp_ref;
        if !native {
            self.can_writeback_comp_ref = true;
        }
        let mut params = 0u32;
        // The places of `&mut T` arguments of a native callee, with the
        // local holding the reference of a place behind one.
        let mut in_out: Vec<(Place, Option<u16>, u16)> = Vec::new();
        for (i, a) in args[skip.min(args.len())..].iter().enumerate() {
            let n = if native && let Some(inner) = in_out_ref(&a.ty) {
                let n = self.slots(inner)?;
                in_out.push(self.in_out_arg(a, n)?);
                n
            } else if native {
                let n = self.native_arg_slots(&a.ty)?;
                self.native_arg(a, n)?;
                n
            } else {
                let n = self.slots(&a.ty)?;
                self.expr_n(a, n)?;
                n
            };
            params += u32::from(n);
            if let Some(desc) = erased
                && let Some(p) = desc.params.get(i)
            {
                let pad = self.erased_pad(&p.ty, &a.ty)?;
                for _ in 0..pad {
                    self.emit(Inst::op(Op::PushUnit), 0, 1)?;
                }
                params += u32::from(pad);
            }
        }
        self.can_writeback_comp_ref = saved_wb;
        let ret_pad = match erased {
            Some(desc) => self.erased_pad(&desc.ret, ret)?,
            None => 0,
        };
        let rets = rets + ret_pad;
        let p16 = u16::try_from(params).map_err(|_| "too many argument slots")?;
        let res = match callee {
            Callee::Fn(id) => {
                let i = self.m.fn_index(*id)?;
                let def = self.m.program().func(*id);
                let mut want = 0u32;
                for t in &def.params[skip..] {
                    want += u32::from(self.slots(t)?);
                }
                if want != params {
                    return Err(format!(
                        "call to `{}` passes {params} slots, expected {want}",
                        def.name
                    ));
                }
                self.emit(Inst::new(Op::CallN, 0, i), params, u32::from(rets))
            }
            Callee::Native { namespace, id, .. } => {
                let back: u16 = in_out.iter().map(|&(_, _, n)| n).sum();
                let i = self.m.import(namespace, *id, p16, rets + back, self.site)?;
                self.emit(
                    Inst::new(Op::NativeCall, 0, i),
                    params,
                    u32::from(rets + back),
                )?;
                // The updated values follow the result, last on top: each
                // goes back to its place.
                for (place, reference, n) in in_out.into_iter().rev() {
                    match reference {
                        Some(r) => {
                            let t = self.alloc_temp(n)?;
                            self.store_local(t, n)?;
                            self.load_local(r, 1)?;
                            self.load_local(t, n)?;
                            self.store(place, n)?;
                        }
                        None => self.store(place, n)?,
                    }
                }
                for _ in 0..ret_pad {
                    self.emit(Inst::op(Op::Pop), 1, 0)?;
                }
                Ok(())
            }
            Callee::Intrinsic(name) if name == "slice::try_into_array" => {
                let Ty::Result(ok, _) = ret else {
                    return Err("`slice::try_into_array` expects a `Result<[T; N], _>`".into());
                };
                let Ty::Array(_, n) = ok.as_ref() else {
                    return Err(
                        "`[T]::try_into` currently only converts to fixed-size arrays `[T; N]`"
                            .into(),
                    );
                };
                self.push_u32(*n)?;
                self.intrinsic(name, p16 + 1, rets)
            }
            Callee::Intrinsic(name) if name == "Vec::from_array" => {
                let (elem, owns) = self.vec_elem(ret)?;
                self.push_u32(u32::from(elem))?;
                self.push_u32(u32::from(owns))?;
                self.intrinsic(name, p16 + 2, rets)
            }
            Callee::Intrinsic(name) if name == "Vec::try_reserve" => {
                let vec = args.first().map(|a| match &a.ty {
                    Ty::Ref(_, inner) => (**inner).clone(),
                    other => other.clone(),
                });
                let (elem, _) = self.vec_elem(&vec.ok_or("`Vec::try_reserve` takes a vector")?)?;
                self.push_u32(u32::from(elem))?;
                self.intrinsic(name, p16 + 1, rets)
            }
            Callee::Intrinsic(name) if name == "setup::style_sheet" => {
                // The installer's native sheet moves out of its handle.
                self.emit(Inst::new(Op::SetupInstallStyleSheet, 1, 0), params, 0)
            }
            Callee::Intrinsic(name) if name.starts_with("setup::") => {
                // A typed installer's registration: the descriptor with its
                // installation arguments.
                let rest = &name["setup::".len()..];
                let (kind, path) = rest.split_once("::").ok_or("malformed registration")?;
                let timer = kind == "timer";
                let &(index, _) = self
                    .m
                    .scheduled
                    .get(path)
                    .filter(|(_, t)| *t == timer)
                    .ok_or_else(|| format!("`{path}` is not a `#[{kind}]` of this module"))?;
                let op = if timer {
                    Op::SetupAddTimer
                } else {
                    Op::SetupAddSystem
                };
                let argc = u8::try_from(params).map_err(|_| "too many installation arguments")?;
                self.emit(Inst::new(op, argc, index), params, 0)
            }
            Callee::Intrinsic(name) => self.intrinsic(name, p16, rets),
            Callee::Indirect(_) => {
                let p = u8_count(p16)?;
                self.emit(
                    Inst::new(Op::CallIndirect, p, rets),
                    params + 1,
                    u32::from(rets),
                )
            }
        };
        res?;
        if self.reachable && self.comp_writebacks.len() > wb_base {
            self.flush_comp_writebacks(wb_base)?;
        }
        self.comp_writebacks.truncate(wb_base);
        Ok(())
    }

    /// `animated!(transition, value)` (`read` empty) as the compose's entry
    /// runs it: a slot the blueprint binds to the signal's owner, the
    /// transition and the value evaluated there. `v.get()` (`read` is
    /// `_get`): the signal's moving value, read where the compose's
    /// bindings are evaluated.
    fn animated(&mut self, read: &str, args: &[Expr], ret: &Ty) -> R {
        if read.is_empty() {
            return self.push_u32(0);
        }
        let [
            Expr {
                kind: ExprKind::Local(local),
                ..
            },
        ] = args
        else {
            return Err("malformed animated read".into());
        };
        let &(_, arg, kind) = self
            .m
            .compose_animated
            .iter()
            .find(|(l, _, _)| l == local)
            .ok_or("an `animated!` value is read in the `ui!` bindings of its compose")?;
        let slots = self.slots(ret)?;
        self.emit(
            Inst::new(Op::ReadAnimatedSignal, arg, u16::from(kind)),
            0,
            u32::from(slots),
        )
    }

    /// The slots padding a value of `vm` crossing as `desc`, an erased
    /// parameter or result: the erased width less the module type's own.
    fn erased_pad(&mut self, desc: &mirui_schema::api::TyRef, vm: &Ty) -> Result<u16, String> {
        match erased_at_tail(desc) {
            None => return Ok(0),
            Some(false) => {
                return Err(
                    "an erased type parameter must end the layout of the value it is part of"
                        .into(),
                );
            }
            Some(true) => {}
        }
        if !self.m.layout.is_plain(vm)? {
            return Err(format!(
                "`{vm}` cannot fill an erased type parameter: it holds a string, a vector, a reference, a closure, a model handle or a native object"
            ));
        }
        let width = self.m.layout.tyref_slots(desc)?;
        let own = self.slots(vm)?;
        width.checked_sub(own).ok_or_else(|| {
            format!(
                "`{vm}` takes {own} slots, more than an erased type parameter's {}",
                mirui::api::MAX_ERASED_SLOTS
            )
        })
    }

    /// A native method whose `&self` / `&mut self` receiver crosses as a
    /// value; with `write_back` the callee returns the updated receiver
    /// ahead of its result, and it is stored back into the place.
    fn native_ref_call(
        &mut self,
        namespace: &str,
        id: u16,
        item: &mirui_schema::api::CallableRef,
        recv: &Expr,
        rest: &[Expr],
        ret: &Ty,
    ) -> R {
        let write_back = native_by_ref(item).unwrap_or(false);
        let erased = erased_fn(item);
        let rets = self.slots(ret)?;
        let inner_ty = match &recv.ty {
            Ty::Ref(_, t) => (**t).clone(),
            t => return Err(format!("native receiver of type `{t}` is not a reference")),
        };
        if rest.iter().any(|a| in_out_ref(&a.ty).is_some()) {
            return Err("a native method with a `&self` or `&mut self` receiver and a `&mut` parameter is not supported yet".into());
        }
        let n = self.slots(&inner_ty)?;
        let ret_pad = match erased {
            Some(desc) => self.erased_pad(&desc.ret, ret)?,
            None => 0,
        };
        let p = match &recv.kind {
            ExprKind::Ref(mutable, inner) => self.place_in(inner, *mutable)?,
            ExprKind::ComponentRow { .. } | ExprKind::ResourceRow { .. } => self.place(recv)?,
            _ => {
                self.expr(recv)?;
                Place::Ref(0)
            }
        };
        // An opaque receiver is borrowed where it lives: the callee gets
        // its handle, or the entity of a query row, and changes it in
        // place; the receiver slot it hands back is dropped.
        if opaque(&inner_ty) {
            match p {
                Place::NativeComp {
                    entity: Some(entity),
                    off: 0,
                    ..
                } => {
                    let access = if write_back {
                        mirvm::format::CapabilityMask::HOST_WRITE
                    } else {
                        mirvm::format::CapabilityMask::HOST_READ
                    };
                    self.m.module.row_access = self.m.module.row_access.union(access);
                    self.load_local(entity, 1)?
                }
                p => self.load(p, n, 0)?,
            }
            let mut params = u32::from(n);
            for (i, a) in rest.iter().enumerate() {
                let k = self.native_arg_slots(&a.ty)?;
                self.native_arg(a, k)?;
                params += u32::from(k);
                if let Some(desc) = erased
                    && let Some(param) = desc.params.get(i)
                {
                    let pad = self.erased_pad(&param.ty, &a.ty)?;
                    for _ in 0..pad {
                        self.emit(Inst::op(Op::PushUnit), 0, 1)?;
                    }
                    params += u32::from(pad);
                }
            }
            let p16 = u16::try_from(params).map_err(|_| "too many argument slots")?;
            let outs = if write_back {
                n + rets + ret_pad
            } else {
                rets + ret_pad
            };
            let i = self.m.import(namespace, id, p16, outs, self.site)?;
            self.emit(Inst::new(Op::NativeCall, 0, i), params, u32::from(outs))?;
            for _ in 0..ret_pad {
                self.emit(Inst::op(Op::Pop), 1, 0)?;
            }
            if write_back {
                let t = self.alloc_temp(rets)?;
                self.store_local(t, rets)?;
                self.emit(Inst::op(Op::Pop), 1, 0)?;
                self.load_local(t, rets)?;
            }
            return Ok(());
        }
        if write_back && let Place::Ref(_) = p {
            self.emit(Inst::op(Op::Dup), 1, 2)?;
        }
        self.load(p, n, 0)?;
        let mut params = u32::from(n);
        for (i, a) in rest.iter().enumerate() {
            let k = self.native_arg_slots(&a.ty)?;
            self.native_arg(a, k)?;
            params += u32::from(k);
            if let Some(desc) = erased
                && let Some(param) = desc.params.get(i)
            {
                let pad = self.erased_pad(&param.ty, &a.ty)?;
                for _ in 0..pad {
                    self.emit(Inst::op(Op::PushUnit), 0, 1)?;
                }
                params += u32::from(pad);
            }
        }
        let p16 = u16::try_from(params).map_err(|_| "too many argument slots")?;
        let outs = if write_back {
            n + rets + ret_pad
        } else {
            rets + ret_pad
        };
        let i = self.m.import(namespace, id, p16, outs, self.site)?;
        self.emit(Inst::new(Op::NativeCall, 0, i), params, u32::from(outs))?;
        for _ in 0..ret_pad {
            self.emit(Inst::op(Op::Pop), 1, 0)?;
        }
        if write_back {
            let t = self.alloc_temp(rets)?;
            self.store_local(t, rets)?;
            self.store(p, n)?;
            self.load_local(t, rets)?;
        }
        Ok(())
    }

    /// One argument of a native call. A `&T` / `&mut T` of an opaque type
    /// crosses as the object's handle, which the callee borrows in place,
    /// not as the address of the place holding it.
    /// The slots a native argument of type `t` takes: a reference to a
    /// described value type crosses as the value it refers to.
    fn native_arg_slots(&self, t: &Ty) -> R<u16> {
        match by_value_ref(t) {
            Some(inner) => self.slots(inner),
            None => self.slots(t),
        }
    }

    /// Load a `&mut T` argument's value, `n` slots, for a native callee
    /// that hands back the updated value: the place it is stored to then,
    /// and the local holding the reference when the place is behind one.
    fn in_out_arg(&mut self, a: &Expr, n: u16) -> R<(Place, Option<u16>, u16)> {
        let place = match &a.kind {
            ExprKind::Ref(_, inner) => self.place_mut(inner)?,
            _ => {
                self.expr(a)?;
                Place::Ref(0)
            }
        };
        let reference = if let Place::Ref(_) = place {
            let r = self.alloc_temp(1)?;
            self.store_local(r, 1)?;
            self.load_local(r, 1)?;
            Some(r)
        } else {
            None
        };
        self.load(place, n, 0)?;
        Ok((place, reference, n))
    }

    fn native_arg(&mut self, a: &Expr, n: u16) -> R {
        if by_value_ref(&a.ty).is_some() {
            return match &a.kind {
                ExprKind::Ref(_, place) => self.expr_n(place, n),
                _ => {
                    self.expr(a)?;
                    self.load(Place::Ref(0), n, 0)
                }
            };
        }
        if let Ty::Ref(_, inner) = &a.ty
            && opaque(inner)
        {
            return match &a.kind {
                // `&*h` where `h` is a described `static` (`Callee::Native`
                // returning `&Opaque`) yields the handle directly; any other
                // `&*x` (such as reborrowing a local `&Opaque`) dereferences
                // the `Val::Ref` to load the handle.
                ExprKind::Ref(_, place) => match &place.kind {
                    ExprKind::Deref(handle)
                        if matches!(handle.ty, Ty::Ref(..))
                            && matches!(
                                handle.kind,
                                ExprKind::Call {
                                    callee: Callee::Native { .. },
                                    ..
                                }
                            ) =>
                    {
                        self.expr_n(handle, 1)
                    }
                    _ => self.expr_n(place, 1),
                },
                _ => {
                    self.expr(a)?;
                    self.load(Place::Ref(0), 1, 0)
                }
            };
        }
        self.expr_n(a, n)
    }

    fn flush_comp_writebacks(&mut self, down_to: usize) -> R {
        let items: Vec<(Place, u16, u16)> = self.comp_writebacks[down_to..].to_vec();
        for (place, temp, n) in items.into_iter().rev() {
            self.load_local(temp, n)?;
            self.store(place, n)?;
        }
        Ok(())
    }

    fn reference(&mut self, x: &Expr, mutable: bool) -> R {
        match (&x.kind, &x.ty) {
            (ExprKind::Deref(inner), Ty::Str) => self.expr_n(inner, 1),
            (ExprKind::Deref(inner), Ty::Slice(_)) => self.expr_n(inner, 2),
            (_, Ty::Str | Ty::Slice(_)) => Err(format!("reference to unsized `{}`", x.ty)),
            _ => {
                let p = self.place_in(x, mutable)?;
                if matches!(p, Place::Component { .. } | Place::NativeComp { .. })
                    && (!mutable || self.can_writeback_comp_ref)
                {
                    let n = self.slots(&x.ty)?;
                    self.load(p, n, 0)?;
                    let t = self.alloc_temp(n)?;
                    self.store_local(t, n)?;
                    if mutable {
                        self.comp_writebacks.push((p, t, n));
                    }
                    return self.place_ref(Place::Local(t));
                }
                self.place_ref(p)
            }
        }
    }

    fn const_bytes<'b>(&'b self, e: &'b Expr) -> Option<&'b [u8]> {
        match &e.kind {
            ExprKind::Lit(Lit::Bytes(bs)) => Some(bs.as_slice()),
            ExprKind::Const(def) => match &self.m.program().konst(*def)?.value {
                ConstValue::Bytes(bs) => Some(bs.as_slice()),
                ConstValue::Ref(inner) => match &**inner {
                    ConstValue::Bytes(bs) => Some(bs.as_slice()),
                    _ => None,
                },
                _ => None,
            },
            ExprKind::Unsize(inner) | ExprKind::Deref(inner) => self.const_bytes(inner),
            _ => None,
        }
    }

    fn len(&mut self, x: &Expr) -> R {
        match &x.ty {
            Ty::Array(_, n) => return self.push_u32(*n),
            Ty::Ref(_, inner) => {
                if let Ty::Array(_, n) = &**inner {
                    return self.push_u32(*n);
                }
            }
            _ => {}
        }
        if let Some(bs) = self.const_bytes(x) {
            let n = u32::try_from(bs.len()).map_err(|_| "byte slice too large")?;
            return self.push_u32(n);
        }
        if self.slice_parts(x)?.is_some() {
            let t = self.alloc_temp(2)?;
            self.store_local(t, 2)?;
            return self.load_local(t + 1, 1);
        }
        match x.ty.peel_refs() {
            Ty::Str | Ty::String => {
                self.handle(x)?;
                self.emit(Inst::op(Op::StrLen), 1, 1)
            }
            Ty::Vec(_) => {
                self.handle(x)?;
                self.intrinsic("Vec::len", 1, 1)
            }
            t => Err(format!("`len` of `{t}`")),
        }
    }

    fn sub_slice(
        &mut self,
        base: &Expr,
        start: Option<&Expr>,
        end: Option<&Expr>,
        inclusive: bool,
        ty: &Ty,
    ) -> R {
        if matches!(base.ty.peel_refs(), Ty::Str | Ty::String) {
            let h = self.alloc_temp(1)?;
            self.handle(base)?;
            self.store_local(h, 1)?;
            self.load_local(h, 1)?;
            match start {
                Some(s) => self.expr_n(s, 1)?,
                None => self.push_u32(0)?,
            }
            match end {
                Some(e) => {
                    self.expr_n(e, 1)?;
                    if inclusive {
                        self.push_u32(1)?;
                        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
                    }
                }
                None => {
                    self.load_local(h, 1)?;
                    self.emit(Inst::op(Op::StrLen), 1, 1)?;
                }
            }
            return self.intrinsic("str::slice", 3, 1);
        }
        // (ref, len) of the source in temps R, L.
        let rl = self.alloc_temp(2)?;
        let elem = match &base.ty {
            Ty::Array(t, n) => {
                let p = self.place(base)?;
                self.place_ref(p)?;
                self.push_u32(*n)?;
                (**t).clone()
            }
            Ty::Ref(_, inner) if matches!(**inner, Ty::Array(..)) => {
                let Ty::Array(t, n) = &**inner else {
                    unreachable!()
                };
                self.expr_n(base, 1)?;
                self.push_u32(*n)?;
                (**t).clone()
            }
            // The elements in the vector's storage and their count.
            Ty::Vec(t) => {
                self.handle(base)?;
                self.emit(Inst::op(Op::VecData), 1, 2)?;
                (**t).clone()
            }
            Ty::Ref(_, inner) if matches!(**inner, Ty::Vec(_)) => {
                let Ty::Vec(t) = &**inner else { unreachable!() };
                self.handle(base)?;
                self.emit(Inst::op(Op::VecData), 1, 2)?;
                (**t).clone()
            }
            _ => self
                .slice_parts(base)?
                .ok_or_else(|| format!("cannot slice `{}` (result `{ty}`)", base.ty))?,
        };
        let e = self.elem_slots(&elem)?;
        self.store_local(rl, 2)?;
        let (r, l) = (rl, rl + 1);
        let se = self.alloc_temp(2)?;
        let (s, en) = (se, se + 1);
        match start {
            Some(x) => self.expr_n(x, 1)?,
            None => self.push_u32(0)?,
        }
        self.store_local(s, 1)?;
        match end {
            Some(x) => {
                self.expr_n(x, 1)?;
                if inclusive {
                    self.push_u32(1)?;
                    self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
                }
            }
            None => self.load_local(l, 1)?,
        }
        self.store_local(en, 1)?;
        // Check end <= len.
        self.load_local(r, 1)?;
        self.load_local(l, 1)?;
        self.push_u32(1)?;
        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
        self.load_local(en, 1)?;
        self.emit(Inst::new(Op::IndexRefDyn, 1, 0), 3, 1)?;
        self.pop_slots(1)?;
        // ref + start * elem, checking start <= end.
        self.load_local(r, 1)?;
        self.load_local(en, 1)?;
        self.push_u32(1)?;
        self.emit(ops::arith(ArithOp::Add, NumKind::U32), 2, 1)?;
        self.load_local(s, 1)?;
        self.emit(Inst::new(Op::IndexRefDyn, e, 0), 3, 1)?;
        // len = end - start
        self.load_local(en, 1)?;
        self.load_local(s, 1)?;
        self.emit(ops::arith(ArithOp::Sub, NumKind::U32), 2, 1)
    }

    fn field_native_slots(&self, e: &Expr) -> Option<u32> {
        let is_resource = matches!(e.kind, ExprKind::ResourceRow { .. })
            || matches!(&e.kind, ExprKind::Deref(x) if matches!(x.kind, ExprKind::ResourceRow { .. }));
        if self.native_component_of(e).is_some() || is_resource {
            let value_ty = match &e.ty {
                Ty::Ref(_, inner) => inner,
                t => t,
            };
            return Some(self.slots(value_ty).map(u32::from).unwrap_or(2));
        }
        if let ExprKind::Field(base, _) = &e.kind {
            if self.native_component_of(base).is_some() {
                return Some(self.slots(&e.ty).map(u32::from).unwrap_or(2));
            }
            return self.field_native_slots(base);
        }
        None
    }

    fn expr_peak_slots(&self, e: &Expr) -> u32 {
        let own = self.slots(&e.ty).map(u32::from).unwrap_or(2);
        match &e.kind {
            ExprKind::Lit(_)
            | ExprKind::Local(_)
            | ExprKind::Static(_)
            | ExprKind::Const(_)
            | ExprKind::FnPtr(_) => own.max(1),
            ExprKind::Field(base, _) => {
                if let Some(native_slots) = self.field_native_slots(e) {
                    native_slots.max(own)
                } else if matches!(base.kind, ExprKind::Local(_) | ExprKind::Static(_)) {
                    own.max(1)
                } else {
                    self.expr_peak_slots(base).max(own)
                }
            }
            ExprKind::Unary(_, a)
            | ExprKind::Cast(a)
            | ExprKind::Deref(a)
            | ExprKind::Ref(_, a)
            | ExprKind::Unsize(a) => self.expr_peak_slots(a).max(own) + 1,
            ExprKind::Binary(_, a, b) | ExprKind::Logic(_, a, b) => {
                let a_slots = self.slots(&a.ty).map(u32::from).unwrap_or(2);
                self.expr_peak_slots(a)
                    .max(a_slots + self.expr_peak_slots(b))
                    .max(own)
            }
            ExprKind::Call { args, .. } => {
                let mut acc = 0u32;
                let mut max_p = own;
                for arg in args {
                    max_p = max_p.max(acc + self.expr_peak_slots(arg));
                    acc += self.slots(&arg.ty).map(u32::from).unwrap_or(2);
                }
                max_p.max(acc) + 2
            }
            ExprKind::Adt { fields, .. } => {
                let mut acc = u32::from(self.m.layout.is_enum(&e.ty).unwrap_or(false));
                let mut max_p = own;
                for f in fields {
                    max_p = max_p.max(acc + self.expr_peak_slots(f));
                    acc += self.slots(&f.ty).map(u32::from).unwrap_or(2);
                }
                max_p.max(acc)
            }
            ExprKind::LangVariant { value, .. } => {
                let mut max_p = own;
                if let Some(f) = value {
                    max_p = max_p.max(1 + self.expr_peak_slots(f));
                }
                max_p
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) | ExprKind::VecLit(xs) => {
                let mut acc = 0u32;
                let mut max_p = own;
                for x in xs {
                    max_p = max_p.max(acc + self.expr_peak_slots(x));
                    acc += self.slots(&x.ty).map(u32::from).unwrap_or(2);
                }
                max_p.max(acc) + 1
            }
            ExprKind::Repeat(x, count) => {
                let elem = self.slots(&x.ty).map(u32::from).unwrap_or(2);
                self.expr_peak_slots(x)
                    .max(elem.saturating_mul(*count))
                    .max(own)
                    + 1
            }
            ExprKind::Block(b) => {
                let mut max_p = own;
                for s in &b.stmts {
                    match s {
                        Stmt::Expr(x) => max_p = max_p.max(self.expr_peak_slots(x)),
                        Stmt::Let {
                            init, otherwise, ..
                        } => {
                            if let Some(x) = init {
                                max_p = max_p.max(self.expr_peak_slots(x));
                            }
                            if let Some(x) = otherwise {
                                max_p = max_p.max(self.expr_peak_slots(x));
                            }
                        }
                    }
                }
                if let Some(t) = &b.tail {
                    max_p = max_p.max(self.expr_peak_slots(t));
                }
                max_p
            }
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                let mut max_p = own
                    .max(self.expr_peak_slots(cond))
                    .max(self.expr_peak_slots(then));
                if let Some(o) = otherwise {
                    max_p = max_p.max(self.expr_peak_slots(o));
                }
                max_p
            }
            ExprKind::Match { scrutinee, arms } => {
                let mut max_p = own.max(self.expr_peak_slots(scrutinee));
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        max_p = max_p.max(self.expr_peak_slots(g));
                    }
                    max_p = max_p.max(self.expr_peak_slots(&arm.body));
                }
                max_p + 2
            }
            _ => mirvm::format::MAX_STACK_DEPTH as u32 + 1,
        }
    }

    fn variant(&mut self, ty: &Ty, variant: u32, fields: &[&Expr]) -> R {
        let total = self.slots(ty)?;
        let is_enum = self.m.layout.is_enum(ty)?;
        if !fields.is_empty() {
            let mut acc = self.depth + u32::from(is_enum);
            let mut spills = false;
            for f in fields {
                if acc + self.expr_peak_slots(f) > mirvm::format::MAX_STACK_DEPTH as u32 {
                    spills = true;
                    break;
                }
                acc += u32::from(self.slots(&f.ty)?);
            }
            if spills {
                let tmp = self.alloc_temp(total)?;
                self.variant_into(ty, variant, fields, tmp)?;
                return self.load_local(tmp, total);
            }
        }
        let d0 = self.depth;
        if is_enum {
            self.push_u32(variant)?;
        }
        for f in fields {
            let n = self.slots(&f.ty)?;
            self.expr_n(f, n)?;
        }
        let used = self.depth - d0;
        for _ in used..u32::from(total) {
            self.emit(Inst::op(Op::PushUnit), 0, 1)?;
        }
        Ok(())
    }

    pub fn block(&mut self, b: &Block, ty: &Ty) -> R {
        let want = self.slots(ty)?;
        let wb_base = self.comp_writebacks.len();
        let saved_wb = self.can_writeback_comp_ref;
        let returns_mut_ref = matches!(ty, Ty::Ref(true, _));
        if !returns_mut_ref {
            self.can_writeback_comp_ref = true;
        }
        for s in &b.stmts {
            match s {
                Stmt::Expr(x) => {
                    let n = self.slots(&x.ty)?;
                    self.expr_n(x, n)?;
                    self.pop_slots(u32::from(n))?;
                }
                Stmt::Let {
                    pat,
                    init,
                    otherwise,
                    ..
                } => self.let_stmt(pat, init.as_ref(), otherwise.as_deref())?,
            }
        }
        if returns_mut_ref {
            self.can_writeback_comp_ref = saved_wb;
        }
        let res = match &b.tail {
            Some(t) => self.expr_n(t, want),
            None if want == 0 || !self.reachable => {
                self.depth += u32::from(want);
                Ok(())
            }
            None => Err(format!("block of type `{ty}` has no value")),
        };
        self.can_writeback_comp_ref = saved_wb;
        res?;
        if self.reachable && self.comp_writebacks.len() > wb_base {
            self.flush_comp_writebacks(wb_base)?;
        }
        self.comp_writebacks.truncate(wb_base);
        Ok(())
    }

    fn if_expr(&mut self, cond: &Expr, then: &Expr, otherwise: Option<&Expr>, ty: &Ty) -> R {
        let n = self.slots(ty)?;
        self.expr_n(cond, 1)?;
        let d0 = self.depth - 1;
        let else_j = self.jump(Op::JumpIfFalse)?;
        let entry_reachable = self.reachable;
        self.expr_n(then, n)?;
        let mut ends = Vec::new();
        if self.reachable {
            ends.push(self.jump(Op::Jump)?);
        }
        self.depth = d0;
        self.patch_here(&[else_j])?;
        self.reachable = entry_reachable;
        match otherwise {
            Some(o) => self.expr_n(o, n)?,
            None if n == 0 => {}
            None => return Err(format!("`if` of type `{ty}` without `else`")),
        }
        let else_reachable = self.reachable;
        self.patch_here(&ends)?;
        self.reachable |= else_reachable;
        self.depth = d0 + u32::from(n);
        Ok(())
    }

    fn loop_index(&self, label: LabelId) -> R<usize> {
        self.loops
            .iter()
            .rposition(|l| l.label == label)
            .ok_or_else(|| format!("`break` / `continue` to unknown loop {}", label.0))
    }

    /// Stage a `commands!` call: the entity, then for an insert the
    /// component's fields, one schema value each.
    fn command(&mut self, op: miril::thir::CommandOp, args: &[Expr]) -> R {
        use miril::thir::CommandOp;
        let (entity, rest) = args.split_first().ok_or("a command without its entity")?;
        self.expr_n(entity, 1)?;
        match op {
            CommandOp::Despawn => self.emit(Inst::op(Op::CmdDespawn), 1, 0),
            CommandOp::Remove(adt) => {
                let id = self.m.component_id(adt)?;
                self.emit(Inst::new(Op::CmdRemoveComp, 0, id), 1, 0)
            }
            CommandOp::Insert(adt) | CommandOp::Emit(adt) => {
                let (what, op, id) = match op {
                    CommandOp::Emit(_) => ("event", Op::CmdEmit, self.m.event_index(adt)?),
                    _ => (
                        "component",
                        Op::CmdInsertLocalComp,
                        self.m.component_id(adt)?,
                    ),
                };
                let value = rest.first().ok_or("a command without its value")?;
                let n = self.one_slot_fields(adt, what)?;
                self.expr_n(value, u16::from(n))?;
                self.emit(Inst::new(op, n, id), 1 + u32::from(n), 0)
            }
        }
    }

    /// The schema value count of a component or event struct: one per
    /// field the VM holds as one value, and for a component one per slot
    /// of a multi-slot plain field (see `component_field_offset`).
    pub(super) fn one_slot_fields(&mut self, adt: miril::hir::DefId, what: &str) -> R<u8> {
        let fields = self.m.adt_field_count(adt);
        let mut count = 0u16;
        for i in 0..fields {
            let ty = self.m.adt_field_ty(adt, i as u32).ok_or("struct field")?;
            if what == "component" && self.m.is_plain_component_field(&ty) {
                count += self.slots(&ty)?;
                continue;
            }
            count += match self.m.repr(&ty) {
                Ok(super::boundary::Repr::Direct) => 1,
                _ => {
                    return Err(format!(
                        "field #{i} of {what} `{}` is held in a form typed code does not handle yet",
                        self.m.adt_name(adt)
                    ));
                }
            };
        }
        u8::try_from(count).map_err(|_| format!("too many {what} fields"))
    }

    /// A shared borrow of a whole module component row: a reference to a
    /// copy of its fields, as a shared borrow of a boxed model field reads
    /// an unpacked copy.
    fn assign_model_value(&mut self, lhs: &Expr, adt: miril::hir::DefId, rhs: &Expr) -> R {
        if !self.model_self.is_some_and(|ms| ms.mutable) && !self.has_mut_model_param {
            return Err("a model changes through its methods".into());
        }
        let declared = self.m.adt_field_count(adt);
        let (dynamic, static_selector, field_slots) = {
            let slots = self.m.model_slots(adt).ok_or("model without a schema")?;
            if slots.children.iter().any(Option::is_some)
                || slots.fields.iter().take(declared).any(Option::is_none)
            {
                return Err(format!(
                    "whole-model assignment to `{}` is not supported because it declares owned \
                     child models or collections; update scalar fields individually and mutate \
                     owned children through their own methods",
                    self.m.adt_name(adt)
                ));
            }
            if slots.fields.len() > declared {
                return Err(format!(
                    "whole-model assignment to `{}` is not supported because it declares \
                     `watch(...)` revisions; update fields individually",
                    self.m.adt_name(adt)
                ));
            }
            (slots.dynamic, slots.selector, slots.fields.clone())
        };
        let selector = if dynamic {
            self.dynamic_selector(lhs)?
        } else {
            self.model_effects(lhs)?;
            static_selector
        };
        let total = self.slots(&rhs.ty)?;
        self.expr_n(rhs, total)?;
        let temp = self.alloc_temp(total)?;
        self.store_local(temp, total)?;

        // Phase 1: prepare and box ALL field values into temporaries BEFORE
        // issuing ANY `Op::ModelStoreField` so a trap while boxing a later
        // field cannot partially mutate earlier fields.
        struct PreparedField {
            field: u16,
            local: u16,
            slots: u16,
            may_trap_on_store: bool,
        }
        let mut prepared = Vec::with_capacity(declared);
        for (i, slot) in field_slots.iter().enumerate().take(declared) {
            let Some(field) = *slot else {
                return Err(format!(
                    "field #{i} of model `{}` has no schema slot for whole-model assignment",
                    self.m.adt_name(adt)
                ));
            };
            let fty = self.m.adt_field_ty(adt, i as u32).ok_or("model field")?;
            let fn_slots = self.slots(&fty)?;
            let foff = self.m.layout.field_offset(&rhs.ty, 0, i as u32)?;
            let may_trap_on_store = self.m.layout.owns_heap(&fty).unwrap_or(false);
            match self.m.field_storage(&fty)? {
                super::boundary::FieldStorage::Boxed(super::boundary::Repr::Direct)
                | super::boundary::FieldStorage::RawSlots(_) => {
                    prepared.push(PreparedField {
                        field,
                        local: temp + foff,
                        slots: fn_slots,
                        may_trap_on_store,
                    });
                }
                super::boundary::FieldStorage::Boxed(r) => {
                    self.load(Place::Local(temp + foff), fn_slots, 0)?;
                    self.boxed(&r)?;
                    let boxed_local = self.alloc_temp(1)?;
                    self.store_local(boxed_local, 1)?;
                    prepared.push(PreparedField {
                        field,
                        local: boxed_local,
                        slots: 1,
                        may_trap_on_store,
                    });
                }
            }
        }

        // Phase 2: commit prepared stores, emitting string/heap-carrying fields
        // (which may check string budgets on in-place resize) before infallible
        // scalar fields so a budget trap leaves scalars untouched.
        for pf in prepared
            .iter()
            .filter(|pf| pf.may_trap_on_store)
            .chain(prepared.iter().filter(|pf| !pf.may_trap_on_store))
        {
            self.load(Place::Local(pf.local), pf.slots, 0)?;
            for j in (0..pf.slots).rev() {
                self.emit(Inst::new(Op::ModelStoreField, selector, pf.field + j), 1, 0)?;
            }
        }
        Ok(())
    }

    fn row_copy_ref(&mut self, entity: LocalId, adt: miril::hir::DefId) -> R {
        for i in 0..self.m.adt_field_count(adt) {
            let ty = self.m.adt_field_ty(adt, i as u32).ok_or("struct field")?;
            if self.m.is_plain_component_field(&ty) {
                continue;
            }
            match self.m.repr(&ty) {
                Ok(super::boundary::Repr::Direct) if self.slots(&ty)? == 1 => {}
                _ => {
                    return Err(format!(
                        "field #{i} of component `{}` is held in a form typed code does not read yet",
                        self.m.adt_name(adt)
                    ));
                }
            }
        }
        let n = self.slots(&Ty::Adt(adt))?;
        let comp = self.m.component_id(adt)?;
        let entity = self.local(entity)?.0;
        self.load(
            Place::Component {
                entity,
                comp,
                field: 0,
            },
            n,
            0,
        )?;
        let t = self.alloc_temp(n)?;
        self.store_local(t, n)?;
        self.place_ref(Place::Local(t))
    }

    /// Close the query cursors from `from` on (before leaving their loops).
    fn close_queries(&mut self, from: u8) -> R {
        for slot in (from..self.queries).rev() {
            self.emit(Inst::new(Op::QueryClose, slot, 0), 0, 0)?;
        }
        Ok(())
    }

    /// The query operand naming a component: a module-local component ID,
    /// or `NATIVE_COMP_BIT` with the native import of a described
    /// component's `ComponentQuery`.
    fn query_operand(&mut self, comp: CompRef) -> R<u16> {
        self.m.query_comp_operand(comp, self.site)
    }

    /// `for row in query`: open a cursor, then run `body` with each
    /// matching entity in `entity` until the cursor yields none.
    fn query_loop(
        &mut self,
        filter: &miril::thir::QueryFilter,
        entity: LocalId,
        label: LabelId,
        body: &Expr,
    ) -> R {
        let slot = self.queries;
        if slot >= mirui_schema::ecs::MAX_QUERY_CURSORS {
            return Err("too many nested query loops".into());
        }
        let (driver, with) = filter
            .required
            .split_first()
            .ok_or("a query without a required component")?;
        let driver = self.m.query_comp_operand(driver.comp, driver.span)?;
        self.emit(Inst::new(Op::QueryOpen, slot, driver), 0, 0)?;
        for comp in with {
            let id = self.m.query_comp_operand(comp.comp, comp.span)?;
            self.emit(Inst::new(Op::QueryWith, slot, id), 0, 0)?;
        }
        for comp in &filter.excluded {
            let id = self.m.query_comp_operand(comp.comp, comp.span)?;
            self.emit(Inst::new(Op::QueryWithout, slot, id), 0, 0)?;
        }
        self.queries += 1;
        let (entity, _) = self.local(entity)?;
        let d0 = self.depth;
        let start = self.pc()?;
        self.loops.push(LoopCx {
            label,
            start,
            depth: d0,
            result: None,
            breaks: Vec::new(),
            queries: self.queries,
            comp_writebacks: self.comp_writebacks.len(),
        });
        self.emit(Inst::new(Op::QueryNext, slot, 0), 0, 1)?;
        self.store_local(entity, 1)?;
        self.load_local(entity, 1)?;
        self.emit(Inst::op(Op::IsNone), 1, 1)?;
        let done = self.jump(Op::JumpIfTrue)?;
        let bn = self.slots(&body.ty)?;
        self.expr_n(body, bn)?;
        self.pop_slots(u32::from(bn))?;
        if self.reachable {
            self.emit(Inst::new(Op::Jump, 0, start), 0, 0)?;
        }
        let lp = self.loops.pop().expect("pushed above");
        self.queries -= 1;
        self.reachable = true;
        self.depth = d0;
        self.patch_here(&lp.breaks)?;
        self.patch_here(&[done])?;
        self.emit(Inst::new(Op::QueryClose, slot, 0), 0, 0)
    }

    fn loop_expr(&mut self, label: LabelId, body: &Expr, ty: &Ty) -> R {
        let n = self.slots(ty)?;
        let result = if n > 0 {
            Some((self.alloc_temp(n)?, n))
        } else {
            None
        };
        let d0 = self.depth;
        let start = self.pc()?;
        self.loops.push(LoopCx {
            label,
            start,
            depth: d0,
            result,
            breaks: Vec::new(),
            queries: self.queries,
            comp_writebacks: self.comp_writebacks.len(),
        });
        let bn = self.slots(&body.ty)?;
        self.expr_n(body, bn)?;
        self.pop_slots(u32::from(bn))?;
        if self.reachable {
            self.emit(Inst::new(Op::Jump, 0, start), 0, 0)?;
        }
        let lp = self.loops.pop().expect("pushed above");
        self.reachable = false;
        self.patch_here(&lp.breaks)?;
        self.depth = d0;
        if let Some((t, n)) = result {
            self.load_local(t, n)?;
        }
        Ok(())
    }
}

fn is_string_like(ty: &Ty) -> bool {
    matches!(ty.peel_refs(), Ty::Str | Ty::String)
}

/// Whether a native callable takes its receiver by reference, and if so
/// whether the updated receiver comes back (a value type's or a prepared
/// local's `&mut self` method; a model handle's methods act on the model it
/// names).
/// A described opaque type: one handle slot naming the object.
/// The described value type a shared-reference native argument of type
/// `t` refers to: the callee reads `&T` as a `T` passed in its slots.
/// The value a `&mut T` argument of a native callee passes in and gets
/// back: a described value type (an opaque one is changed where it lives).
fn in_out_ref(t: &Ty) -> Option<&Ty> {
    match t {
        Ty::Ref(true, inner) if matches!(**inner, Ty::Extern(_)) && !opaque(inner) => Some(inner),
        _ => None,
    }
}

fn by_value_ref(t: &Ty) -> Option<&Ty> {
    match t {
        Ty::Ref(false, inner) if matches!(**inner, Ty::Extern(_)) && !opaque(inner) => Some(inner),
        _ => None,
    }
}

fn opaque(t: &Ty) -> bool {
    matches!(t, Ty::Extern(x) if matches!(x.desc.kind, mirui_schema::api::TypeKind::Opaque { .. }))
        || matches!(t, Ty::Model(m) if !m.prepared)
        || matches!(t, Ty::Signal(_))
}

/// The description of an erased native callable: one with type
/// parameters every module type fills through a single instantiation.
fn erased_fn(item: &mirui_schema::api::CallableRef) -> Option<&'static mirui_schema::api::FnDesc> {
    use mirui_schema::api::CallableRef;
    match item {
        CallableRef::Fn { item, .. }
        | CallableRef::Method { item, .. }
        | CallableRef::ModelNew { item, .. }
        | CallableRef::ModelMethod { item, .. }
        | CallableRef::ModelPrepared { item, .. }
            if !item.erased.is_empty() =>
        {
            Some(*item)
        }
        _ => None,
    }
}

/// Whether the erased parameters of `t` end its layout: the padding of an
/// erased value goes after it, so nothing may follow it.
fn erased_at_tail(t: &mirui_schema::api::TyRef) -> Option<bool> {
    use mirui_schema::api::TyRef;
    match t {
        TyRef::Param(_) => Some(true),
        TyRef::Option(inner) | TyRef::Into(inner) => erased_at_tail(inner),
        TyRef::Tuple(ts) => {
            let (last, rest) = ts.split_last()?;
            if rest.iter().any(|t| erased_at_tail(t).is_some()) {
                return Some(false);
            }
            erased_at_tail(last)
        }
        TyRef::Result(a, b) => {
            (erased_at_tail(a).is_some() || erased_at_tail(b).is_some()).then_some(false)
        }
        TyRef::Array(inner, _)
        | TyRef::Slice(inner)
        | TyRef::Ref(inner)
        | TyRef::RefMut(inner)
        | TyRef::Vec(inner)
        | TyRef::BoundedVec(inner, _) => erased_at_tail(inner).map(|_| false),
        _ => None,
    }
}

/// Whether `t` is a plain value an erased parameter takes: no strings,
/// vectors, references or native objects in its own slots.
fn native_by_ref(item: &mirui_schema::api::CallableRef) -> Option<bool> {
    use mirui_schema::api::{CallableRef, Receiver};
    let (desc, value_type) = match item {
        CallableRef::Method { item, .. } | CallableRef::ModelPrepared { item, .. } => (*item, true),
        CallableRef::ModelMethod { item, .. } => (*item, false),
        _ => return None,
    };
    match desc.receiver {
        Receiver::Ref => Some(false),
        Receiver::RefMut => Some(value_type),
        _ => None,
    }
}
