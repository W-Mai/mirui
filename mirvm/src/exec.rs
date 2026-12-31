//! Zero-allocation stack bytecode interpreter for `mirvm`.
//!
//! Every running function owns a window on the runtime's value stack, sized
//! from its header: `local_slots` locals followed by `max_stack` operands.
//! The value stack is allocated once; steady-state execution performs 0 heap
//! allocations.

use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::property::schema_dispatch::{DynamicPropValue, apply_prop};
use mirui_schema::ecs::BuiltinCompId;
use mirui_schema::prop::{BUILTIN_PROPS, PropId, PropValueKind};

use mirui_schema::api::Caps;

use crate::WorldAccess;
use crate::error::{TrapCode, TrapInfo, VmError};
use crate::fast::{FastFnMeta, op as fop};
use crate::format::{FunctionHeader, Inst, ModuleView, Op};
use crate::model::ModelSlotId;
use crate::native::NativeCx;
use crate::num::{ArithOp, CmpOp, Num, NumFault, NumKind, UnaryOp};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{
    HandleKind, RefRegion, ScratchBuf, TempArena, TempValue, Val, ValTag, decode_wire,
};

pub const DEFAULT_FUEL: u32 = 4_096;
pub const MAX_CALL_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct ExecContext {
    pub layout_values: [Fixed; 4],
    /// An event's fields, read by `LoadEventField` 0 to 3 (4 reads
    /// [`Self::event_origin`]).
    pub event_fields: [Val; 4],
    /// The slots of the erased value an event carries (a `CreatePage`
    /// route, padded to eight), read by `LoadEventField` 5 to 12.
    pub event_payload: [Val; 8],
    pub event_origin: Option<Entity>,
    pub compose_args: [Val; 8],
    /// Rebuilding a live tree after code replacement or rollback.
    pub is_remount: bool,
    pub self_entity: Option<Entity>,
    pub default_model_slot: Option<ModelSlotId>,
}

#[derive(Clone, Copy)]
pub(crate) struct QueryCursor {
    descriptor: usize,
    next: usize,
}

fn instruction_at(code: &[u8], pc: usize) -> Option<Inst> {
    Inst::from_bytes(code.get(pc * 4..pc * 4 + 4)?.try_into().ok()?)
}

fn query_matches(
    world: &World,
    module: ModuleId,
    natives: &[Option<core::any::TypeId>],
    code: &[u8],
    descriptor: usize,
    entity: Entity,
) -> bool {
    use crate::runtime::has_component;
    let Some(open) = instruction_at(code, descriptor) else {
        return false;
    };
    if !has_component(world, module, entity, open.imm, natives) {
        return false;
    }
    for pc in descriptor + 1.. {
        let Some(filter) = instruction_at(code, pc) else {
            break;
        };
        match filter.op {
            Op::QueryWith if !has_component(world, module, entity, filter.imm, natives) => {
                return false;
            }
            Op::QueryWithout if has_component(world, module, entity, filter.imm, natives) => {
                return false;
            }
            Op::QueryWith | Op::QueryWithout => {}
            _ => break,
        }
    }
    true
}

impl QueryCursor {
    #[inline(never)]
    fn next(
        &mut self,
        world: &World,
        module: ModuleId,
        natives: &[Option<core::any::TypeId>],
        code: &[u8],
        fuel: &mut u32,
    ) -> Result<Option<Entity>, VmError> {
        let driver = instruction_at(code, self.descriptor)
            .ok_or(VmError::TypeMismatch)?
            .imm;
        let entities = match BuiltinCompId::from_wire(driver) {
            Some(comp) => world.component_entities(crate::runtime::component_type_id(comp)),
            None => match crate::runtime::native_component(driver, natives) {
                Some(ty) => world.component_entities(ty),
                None => crate::runtime::local_component_entities(world, module, driver),
            },
        };
        for &entity in &entities[self.next.min(entities.len())..] {
            *fuel = fuel.checked_sub(1).ok_or(VmError::OutOfFuel)?;
            self.next += 1;
            if query_matches(world, module, natives, code, self.descriptor, entity) {
                return Ok(Some(entity));
            }
        }
        Ok(None)
    }
}

/// A function's window on the runtime value stack: `local_slots` locals
/// followed by `max_stack` operand slots. All indices are absolute.
#[derive(Clone, Copy)]
struct Frame {
    base: usize,
    stack_base: usize,
    sp: usize,
    limit: usize,
}

impl Frame {
    const EMPTY: Self = Self {
        base: 0,
        stack_base: 0,
        sp: 0,
        limit: 0,
    };

    #[inline(always)]
    fn push(&mut self, slots: &mut [Val], val: Val) -> Result<(), VmError> {
        if self.sp >= self.limit {
            return Err(VmError::StackOverflow);
        }
        slots[self.sp] = val;
        self.sp += 1;
        Ok(())
    }

    #[inline(always)]
    fn pop(&mut self, slots: &[Val]) -> Result<Val, VmError> {
        if self.sp <= self.stack_base {
            return Err(VmError::StackUnderflow);
        }
        self.sp -= 1;
        Ok(slots[self.sp])
    }

    #[inline(always)]
    fn peek(&self, slots: &[Val]) -> Result<Val, VmError> {
        if self.sp <= self.stack_base {
            return Err(VmError::StackUnderflow);
        }
        Ok(slots[self.sp - 1])
    }

    /// Pop `n` slots; returns the index of the first popped slot.
    #[inline(always)]
    fn take(&mut self, n: usize) -> Result<usize, VmError> {
        let start = self
            .sp
            .checked_sub(n)
            .filter(|&start| start >= self.stack_base)
            .ok_or(VmError::StackUnderflow)?;
        self.sp = start;
        Ok(start)
    }

    /// Claim `n` slots above the top; returns the index of the first one.
    #[inline(always)]
    fn reserve(&mut self, n: usize) -> Result<usize, VmError> {
        let start = self.sp;
        if start + n > self.limit {
            return Err(VmError::StackOverflow);
        }
        self.sp += n;
        Ok(start)
    }

    #[inline(always)]
    fn locals(&self) -> core::ops::Range<usize> {
        self.base..self.stack_base
    }
}

/// Where a call's argument slots come from.
#[derive(Clone, Copy)]
enum Args<'a> {
    Slice(&'a [Val]),
    /// `len` slots starting at an absolute value-stack index.
    Stack(usize, usize),
    /// One slot (a closure environment, a receiver) followed by arguments.
    Env(Val, &'a [Val]),
}

impl Args<'_> {
    fn len(self) -> usize {
        match self {
            Self::Slice(args) => args.len(),
            Self::Stack(_, len) => len,
            Self::Env(_, args) => 1 + args.len(),
        }
    }
}

/// Run `fn_idx` and return its first result slot (or `Unit` when it returns
/// no slots).
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<Val, VmError> {
    let (base, count) = call_frame(
        rt,
        &mut WorldAccess::Write(world),
        module_id,
        fn_idx,
        Args::Slice(args),
        ctx,
        fuel,
        depth,
        false,
    )?;
    Ok(if count > 0 {
        rt.vstack[base]
    } else {
        Val::UNIT
    })
}

/// Like [`exec_function`], but passes returned owned handles/strings/vectors
/// into the caller's active `string_scope` so the caller can release them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function_scoped(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<Val, VmError> {
    let (base, count) = call_frame(
        rt,
        &mut WorldAccess::Write(world),
        module_id,
        fn_idx,
        Args::Slice(args),
        ctx,
        fuel,
        depth,
        true,
    )?;
    Ok(if count > 0 {
        rt.vstack[base]
    } else {
        Val::UNIT
    })
}

/// Run `fn_idx` with `receiver` as its first argument, followed by `args`,
/// and return its first result slot (or `Unit`). Unlike [`exec_function`],
/// the caller needs no buffer to put the receiver in front.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function_with_receiver(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    receiver: Val,
    args: &[Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<Val, VmError> {
    let (base, count) = call_frame(
        rt,
        &mut WorldAccess::Write(world),
        module_id,
        fn_idx,
        Args::Env(receiver, args),
        ctx,
        fuel,
        depth,
        false,
    )?;
    Ok(if count > 0 {
        rt.vstack[base]
    } else {
        Val::UNIT
    })
}

/// Run `fn_idx` and copy its result slots into `out`; returns how many slots
/// the function returned.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function_slots(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    out: &mut [Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<usize, VmError> {
    exec_function_slots_in(
        rt,
        &mut WorldAccess::Write(world),
        module_id,
        fn_idx,
        args,
        out,
        ctx,
        fuel,
        depth,
    )
}

/// Like [`exec_function_slots`], but passes returned owned handles/strings/vectors
/// into the caller's active `string_scope` so the caller can release them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function_slots_scoped(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    out: &mut [Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<usize, VmError> {
    let (base, count) = call_frame(
        rt,
        &mut WorldAccess::Write(world),
        module_id,
        fn_idx,
        Args::Slice(args),
        ctx,
        fuel,
        depth,
        true,
    )?;
    let copied = count.min(out.len());
    out[..copied].copy_from_slice(&rt.vstack[base..base + copied]);
    Ok(count)
}

/// [`exec_function_slots`] with the access the run has to the World.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function_slots_in(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    out: &mut [Val],
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<usize, VmError> {
    let (base, count) = call_frame(
        rt,
        world,
        module_id,
        fn_idx,
        Args::Slice(args),
        ctx,
        fuel,
        depth,
        false,
    )?;
    let copied = count.min(out.len());
    out[..copied].copy_from_slice(&rt.vstack[base..base + copied]);
    Ok(count)
}

/// The function a dispatch loop is running.
#[derive(Clone, Copy)]
struct Activation {
    fn_idx: u16,
    /// Index of the next instruction.
    pc: usize,
    frame: Frame,
    depth: usize,
    /// First query cursor of this function.
    cursor_base: usize,
}

/// Where a caller takes its callee's result slots.
#[derive(Clone, Copy)]
enum ResultsTo {
    /// Push the first slot, or `Unit` when there is none (`Call`).
    First,
    /// Copy every slot to this value-stack index (`CallN`, `CallIndirect`).
    Slots(usize),
}

/// How the dispatch loop leaves the running function.
enum Exit {
    /// Call `callee` with the `argc` argument slots at `start`.
    Call(u16, usize, usize, ResultsTo),
    /// Return the result slots at the frame base.
    Return(usize),
}

/// A caller suspended in [`VmRuntime::call_stack`] while its bytecode callee
/// runs in the same dispatch loop.
#[derive(Clone, Copy)]
pub(crate) struct CallRecord {
    caller: Activation,
    caller_scoped: bool,
    /// Start of the callee's entries in the string scope.
    string_base: usize,
    /// Start of the callee's entries in the borrow arena.
    borrow_base: usize,
    results: ResultsTo,
}

#[inline]
fn returns_borrow(slots: &[Val]) -> bool {
    slots.iter().any(|&v| {
        matches!(
            v.as_reference(),
            Some((RefRegion::Borrow | RefRegion::Slice, _, _))
        )
    })
}

/// Run a function to completion. Bytecode calls inside it run in the same
/// loop, so they take no native stack; a call the runtime makes on behalf of
/// bytecode (a mount, a host bridge) enters here again and continues the
/// running depth. On success the result slots sit at
/// `rt.vstack[base..base + count]`, just above the value-stack top, until the
/// next call overwrites them. Strings and vectors the function returns pass
/// to the caller's string scope when `parent_scoped`, else they persist.
///
/// A mutating Model method runs as an update of its instance's native root
/// unless one is already open: then it is plain code inside that update.
#[allow(clippy::too_many_arguments)]
fn call_frame(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    args: Args<'_>,
    ctx: &ExecContext,
    fuel: &mut u32,
    depth: usize,
    parent_scoped: bool,
) -> Result<(usize, usize), VmError> {
    let call = Call {
        module_id,
        fn_idx,
        args,
        ctx,
        depth,
        parent_scoped,
    };
    match opening_update(rt, &call)? {
        Some(update) => call_in_update(rt, world, call, fuel, update, (fn_idx, 0)),
        None => call_frame_plain(rt, world, call, fuel),
    }
}

/// One call [`call_frame`] makes.
#[derive(Clone, Copy)]
struct Call<'a> {
    module_id: ModuleId,
    fn_idx: u16,
    args: Args<'a>,
    ctx: &'a ExecContext,
    depth: usize,
    parent_scoped: bool,
}

/// The update a call of a mutating method opens: its instance and the root
/// that runs the update.
struct OpenUpdate {
    slot: ModelSlotId,
    site: crate::runtime::CommitSite,
    model: alloc::rc::Rc<mirui::core::model::DynModel>,
}

/// The update `call` must run inside: set when it calls a mutating method
/// of an instance with a root and no update of that root is running.
fn opening_update(rt: &VmRuntime, call: &Call<'_>) -> Result<Option<OpenUpdate>, VmError> {
    let Some(&Some(site)) = rt
        .get_module(call.module_id)
        .and_then(|loaded| loaded.commit_selectors.get(usize::from(call.fn_idx)))
    else {
        return Ok(None);
    };
    let slot = resolve_model_slot_by(
        rt,
        call.module_id,
        |index| arg_slot(rt, call.args, index),
        site.selector,
        *call.ctx,
    )?;
    let Some(model) = rt.get_model_slot(slot).and_then(|slot| slot.model.clone()) else {
        return Ok(None);
    };
    if model.is_updating() {
        return Ok(None);
    }
    Ok(Some(OpenUpdate { slot, site, model }))
}

/// Argument slot `index` of `args`, as the callee's local `index` holds it.
fn arg_slot(rt: &VmRuntime, args: Args<'_>, index: usize) -> Option<Val> {
    match args {
        Args::Slice(args) => args.get(index).copied(),
        Args::Stack(start, len) => (index < len)
            .then(|| rt.vstack.get(start + index).copied())
            .flatten(),
        Args::Env(env, args) => match index {
            0 => Some(env),
            _ => args.get(index - 1).copied(),
        },
    }
}

/// Run `call` as the update `update` opens. The method's writes publish
/// when it returns, unless it returned `Err` or trapped: the update is then
/// rejected, its writes stay and no observer hears of them. Where the root
/// cannot take an update (a read-only callback, another App, a retired
/// instance) the call traps before it runs, at `trap_at` (function, pc).
fn call_in_update(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    call: Call<'_>,
    fuel: &mut u32,
    update: OpenUpdate,
    trap_at: (u16, u16),
) -> Result<(usize, usize), VmError> {
    let OpenUpdate { slot, site, model } = update;
    if !model.ready(true) {
        let error = trap_error(
            call.module_id.0,
            trap_at.0,
            trap_at.1,
            TrapCode::ModelNotWritable,
            None,
        );
        if let VmError::Trap(info) = &error {
            rt.last_trap = Some(TrapInfo::clone(info));
        }
        return Err(error);
    }
    let mut outcome = None;
    model.update(|root| {
        // The VM edits the root value (its owned lists) while the method
        // runs; it holds it until then.
        let open = crate::lang::model_list::open(rt, &model, root);
        let result = call_frame_plain(rt, world, call, fuel).and_then(|(base, count)| {
            let accepted = finish_update(rt, world, &call, fuel, slot, site, base, count)?;
            Ok(((base, count), accepted))
        });
        crate::lang::model_list::close(rt, open, root);
        let accepted = matches!(result, Ok((_, true)));
        outcome = Some(result.map(|(results, _)| results));
        accepted
    });
    outcome.expect("the model root ran the update")
}

/// Whether a mutating method's update, its results at
/// `rt.vstack[base..base + count]`, is accepted; an accepted one advances
/// the revisions of the watches its change selects.
#[allow(clippy::too_many_arguments)]
fn finish_update(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    call: &Call<'_>,
    fuel: &mut u32,
    slot: ModelSlotId,
    site: crate::runtime::CommitSite,
    base: usize,
    count: usize,
) -> Result<bool, VmError> {
    if site.result && is_err(&rt.vstack[base..base + count]) {
        return Ok(false);
    }
    let module = rt
        .get_module(call.module_id)
        .ok_or(VmError::ModuleNotFound)?
        .module
        .clone();
    let view = module.view().ok_or(VmError::ModuleNotFound)?;
    if view.has_model_watch()
        && let Some((model, mask)) =
            watch_selection(rt, world, &view, call, fuel, slot, base, count)?
    {
        rt.bump_revisions(&view, slot, model, mask)?;
    }
    Ok(true)
}

/// [`call_frame`] without opening an update.
fn call_frame_plain(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    call: Call<'_>,
    fuel: &mut u32,
) -> Result<(usize, usize), VmError> {
    let Call {
        module_id,
        fn_idx,
        args,
        ctx,
        depth,
        parent_scoped,
    } = call;
    let depth = depth.max(rt.reentry_depth);
    let max_depth = usize::from(rt.vm_limits.max_call_depth);
    if depth >= max_depth {
        return Err(VmError::CallDepthExceeded);
    }
    rt.ensure_value_stack();
    if rt.call_stack.capacity() < max_depth {
        rt.call_stack.reserve_exact(max_depth - rt.call_stack.len());
    }
    let cursor_base = rt.query_cursors.len();
    let saved_top = rt.vstack_top;
    let string_base = rt.string_scope.len();
    let borrow_base = rt.borrow_arena.len();
    let record_base = rt.call_stack.len();
    let saved_reentry = rt.reentry_depth;
    let entry = Activation {
        fn_idx,
        pc: 0,
        frame: Frame::EMPTY,
        depth,
        cursor_base,
    };
    let result = interpret(rt, world, module_id, entry, args, ctx, fuel, record_base);
    rt.reentry_depth = saved_reentry;
    // A failure leaves the callees it unwound on the call stack.
    while rt.call_stack.len() > record_base {
        if let Some(record) = rt.call_stack.pop() {
            rt.close_string_scope(record.string_base, false, &(0..0));
            rt.close_borrow_arena(record.borrow_base);
        }
    }
    rt.query_cursors.truncate(cursor_base);
    rt.vstack_top = saved_top;
    match result {
        Ok((count, scoped)) => {
            let base = saved_top;
            if scoped || parent_scoped {
                rt.close_string_scope(string_base, parent_scoped, &(base..base + count));
            }
            if !(parent_scoped && returns_borrow(&rt.vstack[base..base + count])) {
                rt.close_borrow_arena(borrow_base);
            }
            Ok((base, count))
        }
        Err(error) => {
            rt.close_string_scope(string_base, false, &(0..0));
            rt.close_borrow_arena(borrow_base);
            if let VmError::Trap(info) = &error {
                rt.last_trap = Some(TrapInfo::clone(info));
            }
            Err(error)
        }
    }
}

/// Claim `fn_idx`'s window above the value-stack top and copy its arguments
/// into the first locals using predecoded [`FastFnMeta`] metadata.
#[inline(always)]
fn enter_frame_fast(
    rt: &mut VmRuntime,
    fast: FastFnMeta,
    module_id: ModuleId,
    fn_idx: u16,
    args: Args<'_>,
) -> Result<Frame, VmError> {
    let base = rt.vstack_top;
    let local_slots = usize::from(fast.local_slots);
    let limit = base + local_slots + usize::from(fast.max_stack);
    let window_end = limit.max(base + usize::from(fast.ret_slots));
    if window_end > rt.vstack.len() {
        return Err(trap_error(
            module_id.0,
            fn_idx,
            0,
            TrapCode::StackExhausted,
            None,
        ));
    }
    rt.vstack_top = window_end;
    let copied = args.len().min(local_slots);
    match args {
        Args::Slice(args) => rt.vstack[base..base + copied].copy_from_slice(&args[..copied]),
        Args::Stack(start, _) => {
            if copied == 1 {
                rt.vstack[base] = rt.vstack[start];
            } else if copied > 1 {
                rt.vstack.copy_within(start..start + copied, base);
            }
        }
        Args::Env(env, args) => {
            if copied > 0 {
                rt.vstack[base] = env;
                rt.vstack[base + 1..base + copied].copy_from_slice(&args[..copied - 1]);
            }
        }
    }
    if copied < local_slots {
        rt.vstack[base + copied..base + local_slots].fill(Val::UNIT);
    }
    Ok(Frame {
        base,
        stack_base: base + local_slots,
        sp: base + local_slots,
        limit,
    })
}

/// Builds a trap outside the interpreter loop, so its many trap sites stay
/// small in the loop's stack frame.
#[cold]
#[inline(never)]
fn trap_error(
    module: u32,
    function: u16,
    pc: u16,
    code: TrapCode,
    message: Option<alloc::boxed::Box<crate::error::TrapMessage>>,
) -> VmError {
    VmError::Trap(alloc::boxed::Box::new(TrapInfo {
        code,
        module,
        function,
        pc,
        message,
    }))
}

/// What an instruction run outside the dispatch loop reads about the running
/// function.
#[derive(Clone, Copy)]
struct At<'a> {
    module_id: ModuleId,
    fn_idx: u16,
    view: &'a ModuleView<'a>,
    hdr: FunctionHeader,
    code: &'a [u8],
    ctx: &'a ExecContext,
    depth: usize,
    scoped: bool,
    cursor_base: usize,
}

/// Bitmask of `ValTag` values that carry a 32-bit numeric word in `Val::data`:
/// `Bool(1) | I32(2) | U32(3) | Fixed(4) | F32(20) | Word(21)`.
const NUM_WORD_TAG_MASK: u32 = (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 20) | (1 << 21);

#[inline(always)]
const fn is_num_word(val: Val) -> bool {
    val.tag < 32 && ((NUM_WORD_TAG_MASK >> val.tag) & 1) != 0
}

#[inline(always)]
fn hot_arith_i32(sub: u8, x: i32, y: i32) -> Result<Val, TrapCode> {
    Ok(Val::i32(match sub {
        0 => x.wrapping_add(y),
        1 => x.wrapping_sub(y),
        2 => x.wrapping_mul(y),
        3 => {
            if y == 0 {
                return Err(TrapCode::DivideByZero);
            }
            x.checked_div(y).ok_or(TrapCode::Overflow)?
        }
        4 => {
            if y == 0 {
                return Err(TrapCode::DivideByZero);
            }
            x.checked_rem(y).ok_or(TrapCode::Overflow)?
        }
        5 => x & y,
        6 => x | y,
        7 => x ^ y,
        8 => x.wrapping_shl(y as u32),
        9 => x.wrapping_shr(y as u32),
        _ => return Err(TrapCode::BadOperand),
    }))
}

#[inline(always)]
fn hot_arith_u32(sub: u8, x: u32, y: u32) -> Result<Val, TrapCode> {
    Ok(Val::u32(match sub {
        0 => x.wrapping_add(y),
        1 => x.wrapping_sub(y),
        2 => x.wrapping_mul(y),
        3 => {
            if y == 0 {
                return Err(TrapCode::DivideByZero);
            }
            x / y
        }
        4 => {
            if y == 0 {
                return Err(TrapCode::DivideByZero);
            }
            x % y
        }
        5 => x & y,
        6 => x | y,
        7 => x ^ y,
        8 => x.wrapping_shl(y),
        9 => x.wrapping_shr(y),
        _ => return Err(TrapCode::BadOperand),
    }))
}

#[inline(always)]
fn hot_arith_fixed(sub: u8, x: i32, y: i32) -> Result<Val, TrapCode> {
    let a = Fixed::from_bits(x);
    let b = Fixed::from_bits(y);
    Ok(Val::fixed(match sub {
        0 => Fixed::from_bits(x.wrapping_add(y)),
        1 => Fixed::from_bits(x.wrapping_sub(y)),
        2 => a * b,
        3 => {
            if y == 0 {
                return Err(TrapCode::DivideByZero);
            }
            a / b
        }
        _ => return Err(TrapCode::BadOperand),
    }))
}

#[inline(always)]
fn hot_arith_val(aux: u8, a: Val, b: Val) -> Result<Val, TrapCode> {
    if !is_num_word(a) || !is_num_word(b) {
        return Err(TrapCode::BadOperand);
    }
    let sub = aux >> 4;
    match aux & 0x0f {
        2 => hot_arith_i32(sub, a.data as i32, b.data as i32),
        6 => hot_arith_u32(sub, a.data, b.data),
        10 => hot_arith_fixed(sub, a.data as i32, b.data as i32),
        _ => Err(TrapCode::BadOperand),
    }
}

#[inline(always)]
fn hot_cmp_i32(sub: u8, x: i32, y: i32) -> bool {
    match sub {
        0 => x == y,
        1 => x != y,
        2 => x < y,
        3 => x <= y,
        4 => x > y,
        _ => x >= y,
    }
}

#[inline(always)]
fn hot_cmp_u32(sub: u8, x: u32, y: u32) -> bool {
    match sub {
        0 => x == y,
        1 => x != y,
        2 => x < y,
        3 => x <= y,
        4 => x > y,
        _ => x >= y,
    }
}

#[inline(always)]
fn hot_cmp_val(aux: u8, a: Val, b: Val) -> Result<bool, TrapCode> {
    if !is_num_word(a) || !is_num_word(b) {
        return Err(TrapCode::BadOperand);
    }
    let sub = aux >> 4;
    if (aux & 0x0f) == 6 {
        Ok(hot_cmp_u32(sub, a.data, b.data))
    } else {
        // I32 and Fixed both compare as signed 32-bit values.
        Ok(hot_cmp_i32(sub, a.data as i32, b.data as i32))
    }
}

/// Out-of-line builder for [`At`] used only on slow/cold instructions so hot
/// function calls never touch [`ModuleView`] headers or raw bytecode slices.
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn run_cold_op(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    view: &ModuleView<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    ctx: &ExecContext,
    depth: usize,
    scoped: bool,
    cursor_base: usize,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
    orig_pc_after: usize,
    preparing_installer: bool,
    restricted: bool,
) -> Result<(), VmError> {
    let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
    let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let at = At {
        module_id,
        fn_idx,
        view,
        hdr,
        code,
        ctx,
        depth,
        scoped,
        cursor_base,
    };
    exec_cold(
        rt,
        world,
        &at,
        frame,
        inst,
        fuel,
        orig_pc_after,
        preparing_installer,
        restricted,
    )
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn run_integer_slow(
    rt: &mut VmRuntime,
    view: &ModuleView<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    ctx: &ExecContext,
    depth: usize,
    scoped: bool,
    cursor_base: usize,
    frame: &mut Frame,
    inst: Inst,
    orig_pc_after: usize,
) -> Result<(), VmError> {
    let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
    let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let at = At {
        module_id,
        fn_idx,
        view,
        hdr,
        code,
        ctx,
        depth,
        scoped,
        cursor_base,
    };
    exec_integer(rt, &at, frame, inst, orig_pc_after)
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn run_data_slow(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    view: &ModuleView<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    ctx: &ExecContext,
    depth: usize,
    scoped: bool,
    cursor_base: usize,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
    orig_pc_after: usize,
) -> Result<(), VmError> {
    let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
    let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let at = At {
        module_id,
        fn_idx,
        view,
        hdr,
        code,
        ctx,
        depth,
        scoped,
        cursor_base,
    };
    exec_data(rt, world, &at, frame, inst, fuel, orig_pc_after)
}

/// The dispatch loop. Runs `entry` with `args` over decoded
/// 8-byte [`crate::fast::FastInst`] superinstructions and a frame-local slice
/// `&mut rt.vstack[base..limit]`. Basic-block fuel accounting uses
/// [`crate::fast::Instructions::original_pc`] so fuel consumption and trap PCs match the raw MRVM
/// instruction stream bit-for-bit.
#[allow(clippy::too_many_arguments)]
fn interpret(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    module_id: ModuleId,
    entry: Activation,
    args: Args<'_>,
    ctx: &ExecContext,
    fuel: &mut u32,
    record_base: usize,
) -> Result<(usize, bool), VmError> {
    let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
    let module = loaded.module.clone();
    let fast_mod = loaded.fast_mod.clone();
    let has_commits = loaded.commit_selectors.iter().any(Option::is_some);
    let Some(view) = module.view() else {
        return Err(VmError::ModuleNotFound);
    };
    let entry_fast = fast_mod
        .meta(&view, entry.fn_idx)
        .ok_or(VmError::FunctionNotFound)?;
    let mut act = Activation {
        frame: enter_frame_fast(rt, entry_fast, module_id, entry.fn_idx, args)?,
        ..entry
    };
    let preparing_installer = rt.pending_install.is_some();
    let restricted = !world.is_write();
    let mut rem_fuel = *fuel;
    let res = (|| -> Result<(usize, bool), VmError> {
        loop {
            let Activation {
                fn_idx,
                mut pc,
                mut frame,
                depth,
                cursor_base,
            } = act;
            rt.reentry_depth = depth + 1;
            let fast = fast_mod
                .meta(&view, fn_idx)
                .ok_or(VmError::FunctionNotFound)?;
            let instructions = fast_mod.code(&view, fast);
            let orig_pc =
                |pos: usize| instructions.original_pc(pos.min(usize::from(fast.code_len)));
            let scoped = fast.scoped;
            let base = frame.base;
            let limit = frame.limit;
            let local_slots = frame.stack_base - base;
            let mut sp = frame.sp - base;
            let mut block_orig_start = orig_pc(pc);
            let mut slots = &mut rt.vstack[base..limit];

            macro_rules! charge_fuel {
                () => {{
                    let used = u32::from(orig_pc(pc)) - u32::from(block_orig_start);
                    if used > rem_fuel {
                        rem_fuel = 0;
                        return Err(VmError::OutOfFuel);
                    }
                    rem_fuel -= used;
                }};
            }
            macro_rules! trap_at {
                ($orig:expr, $code:expr) => {
                    return Err(trap_error(module_id.0, fn_idx, $orig, $code, None))
                };
            }
            macro_rules! trap {
                ($code:expr) => {
                    trap_at!(orig_pc(pc - 1), $code)
                };
            }

            let exit = loop {
                let Some(inst) = instructions.get(pc, &view, fast.local_slots) else {
                    charge_fuel!();
                    let count = usize::from(fast.ret_slots);
                    let abs_sp = base + sp;
                    if sp >= local_slots + count {
                        rt.vstack.copy_within(abs_sp - count..abs_sp, base);
                    } else {
                        rt.vstack[base..base + count].fill(Val::UNIT);
                    }
                    break Exit::Return(count);
                };
                pc += 1;

                match inst.op {
                    // --- Basic predecoded ops ---
                    fop::NOP => {}
                    fop::PUSH_VAL => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots[sp] = Val {
                            tag: inst.a,
                            aux: 0,
                            flags: inst.b,
                            data: inst.c,
                        };
                        sp += 1;
                    }
                    fop::PUSH_CONST => {
                        let val = view.get_const(inst.b).ok_or(VmError::TypeMismatch)?;
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots[sp] = val;
                        sp += 1;
                    }
                    fop::POP => {
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                    }
                    fop::DUP => {
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots[sp] = slots[sp - 1];
                        sp += 1;
                    }
                    fop::LOAD_LOCAL => {
                        let idx = usize::from(inst.b);
                        if idx >= local_slots {
                            return Err(VmError::InvalidLocal { index: idx as u8 });
                        }
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots[sp] = slots[idx];
                        sp += 1;
                    }
                    fop::STORE_LOCAL => {
                        let idx = usize::from(inst.b);
                        if idx >= local_slots {
                            return Err(VmError::InvalidLocal { index: idx as u8 });
                        }
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        slots[idx] = slots[sp];
                    }
                    fop::LOAD_SLOTS => {
                        let count = usize::from(inst.a);
                        let offset = usize::from(inst.b);
                        if offset + count > local_slots {
                            trap!(TrapCode::BadReference);
                        }
                        if sp + count > slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots.copy_within(offset..offset + count, sp);
                        sp += count;
                    }
                    fop::STORE_SLOTS => {
                        let count = usize::from(inst.a);
                        let offset = usize::from(inst.b);
                        if offset + count > local_slots {
                            trap!(TrapCode::BadReference);
                        }
                        let Some(start) = sp.checked_sub(count).filter(|&s| s >= local_slots)
                        else {
                            return Err(VmError::StackUnderflow);
                        };
                        sp = start;
                        slots.copy_within(start..start + count, offset);
                    }
                    fop::NOT => {
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        let a = slots[sp - 1].as_bool()?;
                        slots[sp - 1] = Val::bool(!a);
                    }
                    fop::JUMP => {
                        charge_fuel!();
                        pc = usize::from(inst.b);
                        block_orig_start = orig_pc(pc);
                    }
                    fop::JUMP_IF_FALSE => {
                        charge_fuel!();
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        if !slots[sp].as_bool()? {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::JUMP_IF_TRUE => {
                        charge_fuel!();
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        if slots[sp].as_bool()? {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::SWITCH => {
                        // Switch itself consumes 1 original instruction, not its CaseTarget table.
                        let used = u32::from(orig_pc(pc - 1)) + 1 - u32::from(block_orig_start);
                        if used > rem_fuel {
                            rem_fuel = 0;
                            return Err(VmError::OutOfFuel);
                        }
                        rem_fuel -= used;
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        let tag = slots[sp];
                        let tag = match tag.tag_enum() {
                            Some(ValTag::I32 | ValTag::U32 | ValTag::Enum) => tag.data,
                            _ => trap!(TrapCode::BadOperand),
                        };
                        let idx = (inst.c as usize) + tag.min(u32::from(inst.b)) as usize;
                        pc = usize::from(instructions.switch_target(idx));
                        block_orig_start = orig_pc(pc);
                    }
                    // --- Superinstructions ---
                    fop::INC_LOCAL_I32 => {
                        let idx = usize::from(inst.a);
                        let v = slots[idx];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        slots[idx] = Val::i32((v.data as i32).wrapping_add(inst.c as i32));
                    }
                    fop::INC_LOCAL_U32 => {
                        let idx = usize::from(inst.a);
                        let v = slots[idx];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        slots[idx] = Val::u32(v.data.wrapping_add(inst.c));
                    }
                    fop::CMP_JF => {
                        charge_fuel!();
                        if sp < local_slots + 2 {
                            return Err(VmError::StackUnderflow);
                        }
                        let a = slots[sp - 2];
                        let b = slots[sp - 1];
                        sp -= 2;
                        let cond = match hot_cmp_val(inst.a, a, b) {
                            Ok(v) => v,
                            Err(code) => trap!(code),
                        };
                        if !cond {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_JT => {
                        charge_fuel!();
                        if sp < local_slots + 2 {
                            return Err(VmError::StackUnderflow);
                        }
                        let a = slots[sp - 2];
                        let b = slots[sp - 1];
                        sp -= 2;
                        let cond = match hot_cmp_val(inst.a, a, b) {
                            Ok(v) => v,
                            Err(code) => trap!(code),
                        };
                        if cond {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_LOC_JF => {
                        charge_fuel!();
                        let x = (inst.c & 0xffff) as usize;
                        let y = (inst.c >> 16) as usize;
                        let cond = match hot_cmp_val(inst.a, slots[x], slots[y]) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 2, code),
                        };
                        if !cond {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_STK_IMM_JF_I32 => {
                        charge_fuel!();
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        let a = slots[sp];
                        if !is_num_word(a) {
                            trap_at!(orig_pc(pc - 1) + 1, TrapCode::BadOperand);
                        }
                        if !hot_cmp_i32(inst.a, a.data as i32, inst.c as i32) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_STK_LOC_JF => {
                        charge_fuel!();
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        let a = slots[sp];
                        let b = slots[inst.c as usize];
                        let cond = match hot_cmp_val(inst.a, a, b) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 1, code),
                        };
                        if !cond {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_EQ => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if (v.data as i32) != (inst.c as i32) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_NE => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if (v.data as i32) == (inst.c as i32) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_LT => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !((v.data as i32) < (inst.c as i32)) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_LE => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !((v.data as i32) <= (inst.c as i32)) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_GT => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !((v.data as i32) > (inst.c as i32)) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_I32_GE => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !((v.data as i32) >= (inst.c as i32)) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_U32_LT => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !(v.data < inst.c) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::CMP_LOC_IMM_JF_U32_LE => {
                        charge_fuel!();
                        let v = slots[usize::from(inst.a)];
                        if !is_num_word(v) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        if !(v.data <= inst.c) {
                            pc = usize::from(inst.b);
                        }
                        block_orig_start = orig_pc(pc);
                    }
                    fop::ARITH_LOC_LOC_TO_LOC => {
                        let x = (inst.c & 0xffff) as usize;
                        let y = (inst.c >> 16) as usize;
                        let val = match hot_arith_val(inst.a, slots[x], slots[y]) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 2, code),
                        };
                        slots[usize::from(inst.b)] = val;
                    }
                    fop::ARITH_LOC_LOC => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        let val = match hot_arith_val(
                            inst.a,
                            slots[usize::from(inst.b)],
                            slots[inst.c as usize],
                        ) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 2, code),
                        };
                        slots[sp] = val;
                        sp += 1;
                    }
                    fop::ARITH_LOC_IMM_I32 => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        let a = slots[usize::from(inst.b)];
                        if !is_num_word(a) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        let val = match hot_arith_i32(inst.a, a.data as i32, inst.c as i32) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 2, code),
                        };
                        slots[sp] = val;
                        sp += 1;
                    }
                    fop::ARITH_LOC_IMM_FIXED => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        let a = slots[usize::from(inst.b)];
                        if !is_num_word(a) {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                        }
                        let val = match hot_arith_fixed(inst.a, a.data as i32, inst.c as i32) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 2, code),
                        };
                        slots[sp] = val;
                        sp += 1;
                    }
                    fop::ARITH_STK_IMM_I32 => {
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        let a = slots[sp - 1];
                        if !is_num_word(a) {
                            trap_at!(orig_pc(pc - 1) + 1, TrapCode::BadOperand);
                        }
                        let val = match hot_arith_i32(inst.a, a.data as i32, inst.c as i32) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 1, code),
                        };
                        slots[sp - 1] = val;
                    }
                    fop::ARITH_STK_LOC => {
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        let a = slots[sp - 1];
                        let b = slots[usize::from(inst.b)];
                        let val = match hot_arith_val(inst.a, a, b) {
                            Ok(v) => v,
                            Err(code) => trap_at!(orig_pc(pc - 1) + 1, code),
                        };
                        slots[sp - 1] = val;
                    }
                    fop::LOAD_LOCAL_ARR1 => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        let idx_v = slots[usize::from(inst.a)];
                        let idx_val =
                            if idx_v.tag == ValTag::I32 as u8 || idx_v.tag == ValTag::U32 as u8 {
                                idx_v.data
                            } else {
                                trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                            };
                        let len = inst.c;
                        if idx_val >= len {
                            trap_at!(
                                orig_pc(pc - 1) + 2,
                                TrapCode::OutOfBounds {
                                    index: idx_val,
                                    len
                                }
                            );
                        }
                        let elem = usize::from(inst.b) + idx_val as usize;
                        if elem >= local_slots {
                            trap_at!(orig_pc(pc - 1) + 3, TrapCode::BadReference);
                        }
                        slots[sp] = slots[elem];
                        sp += 1;
                    }
                    fop::INDEX_LOCAL_ARR1 => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        let idx_v = slots[usize::from(inst.a)];
                        let idx_val =
                            if idx_v.tag == ValTag::I32 as u8 || idx_v.tag == ValTag::U32 as u8 {
                                idx_v.data
                            } else {
                                trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadOperand);
                            };
                        let len = inst.c;
                        if idx_val >= len {
                            trap_at!(
                                orig_pc(pc - 1) + 2,
                                TrapCode::OutOfBounds {
                                    index: idx_val,
                                    len
                                }
                            );
                        }
                        let Some(abs_slot) =
                            ((base + usize::from(inst.b)) as u32).checked_add(idx_val)
                        else {
                            trap_at!(orig_pc(pc - 1) + 2, TrapCode::BadReference);
                        };
                        slots[sp] = Val::reference(RefRegion::Stack, 0, abs_slot);
                        sp += 1;
                    }
                    // --- General numeric fast paths (I32 / U32 / Fixed) ---
                    fop::ARITH => {
                        let aux = inst.a;
                        let kind = aux & 0x0f;
                        if sp >= local_slots + 2 && (kind == 2 || kind == 6 || kind == 10) {
                            let val = match hot_arith_val(aux, slots[sp - 2], slots[sp - 1]) {
                                Ok(v) => v,
                                Err(code) => trap!(code),
                            };
                            slots[sp - 2] = val;
                            sp -= 1;
                        } else {
                            frame.sp = base + sp;
                            run_integer_slow(
                                rt,
                                &view,
                                module_id,
                                fn_idx,
                                ctx,
                                depth,
                                scoped,
                                cursor_base,
                                &mut frame,
                                Inst::new(Op::Arith, aux, 0),
                                usize::from(orig_pc(pc - 1)) + 1,
                            )?;
                            slots = &mut rt.vstack[base..limit];
                            sp = frame.sp - base;
                        }
                    }
                    fop::CMP => {
                        let aux = inst.a;
                        let kind = aux & 0x0f;
                        if sp >= local_slots + 2 && (kind == 2 || kind == 6 || kind == 10) {
                            let bval = match hot_cmp_val(aux, slots[sp - 2], slots[sp - 1]) {
                                Ok(v) => v,
                                Err(code) => trap!(code),
                            };
                            slots[sp - 2] = Val::bool(bval);
                            sp -= 1;
                        } else {
                            frame.sp = base + sp;
                            run_integer_slow(
                                rt,
                                &view,
                                module_id,
                                fn_idx,
                                ctx,
                                depth,
                                scoped,
                                cursor_base,
                                &mut frame,
                                Inst::new(Op::Cmp, aux, 0),
                                usize::from(orig_pc(pc - 1)) + 1,
                            )?;
                            slots = &mut rt.vstack[base..limit];
                            sp = frame.sp - base;
                        }
                    }
                    fop::UNARY => {
                        let aux = inst.a;
                        let kind = aux & 0x0f;
                        let sub = aux >> 4;
                        let mut handled = false;
                        if sp > local_slots && (kind == 2 || kind == 6 || kind == 10) {
                            let a = slots[sp - 1];
                            if is_num_word(a) {
                                let out = match (kind, sub) {
                                    (2, 0) => Some(Val::i32((a.data as i32).wrapping_neg())),
                                    (2, 1) => Some(Val::i32(!(a.data as i32))),
                                    (6, 1) => Some(Val::u32(!a.data)),
                                    (10, 0) => Some(Val::fixed(Fixed::from_bits(
                                        (a.data as i32).wrapping_neg(),
                                    ))),
                                    _ => None,
                                };
                                if let Some(val) = out {
                                    slots[sp - 1] = val;
                                    handled = true;
                                }
                            }
                        }
                        if !handled {
                            frame.sp = base + sp;
                            run_integer_slow(
                                rt,
                                &view,
                                module_id,
                                fn_idx,
                                ctx,
                                depth,
                                scoped,
                                cursor_base,
                                &mut frame,
                                Inst::new(Op::Unary, aux, 0),
                                usize::from(orig_pc(pc - 1)) + 1,
                            )?;
                            slots = &mut rt.vstack[base..limit];
                            sp = frame.sp - base;
                        }
                    }
                    fop::CAST => {
                        let aux = inst.a;
                        let to = aux & 0x0f;
                        let from = aux >> 4;
                        let mut handled = false;
                        if sp > local_slots && (from == 2 || from == 6) && (to == 2 || to == 6) {
                            let a = slots[sp - 1];
                            if is_num_word(a) {
                                slots[sp - 1] = if to == 2 {
                                    Val::i32(a.data as i32)
                                } else {
                                    Val::u32(a.data)
                                };
                                handled = true;
                            }
                        }
                        if !handled {
                            frame.sp = base + sp;
                            run_integer_slow(
                                rt,
                                &view,
                                module_id,
                                fn_idx,
                                ctx,
                                depth,
                                scoped,
                                cursor_base,
                                &mut frame,
                                Inst::new(Op::Cast, aux, 0),
                                usize::from(orig_pc(pc - 1)) + 1,
                            )?;
                            slots = &mut rt.vstack[base..limit];
                            sp = frame.sp - base;
                        }
                    }
                    // --- Reference ops ---
                    fop::LOCAL_REF => {
                        if sp >= slots.len() {
                            return Err(VmError::StackOverflow);
                        }
                        slots[sp] = Val::reference(
                            RefRegion::Stack,
                            0,
                            (base + usize::from(inst.b)) as u32,
                        );
                        sp += 1;
                    }
                    fop::REF_LOAD => {
                        if inst.a == 1 && sp > local_slots {
                            let reference = slots[sp - 1];
                            if reference.tag == ValTag::Ref as u8
                                && reference.aux == RefRegion::Stack as u8
                                && let Some(at_slot) = reference.data.checked_add(u32::from(inst.b))
                            {
                                let at_idx = at_slot as usize;
                                if at_idx >= base && at_idx < base + local_slots {
                                    slots[sp - 1] = slots[at_idx - base];
                                    continue;
                                } else if at_idx < base {
                                    let val = rt.vstack[at_idx];
                                    slots = &mut rt.vstack[base..limit];
                                    slots[sp - 1] = val;
                                    continue;
                                }
                            }
                        }
                        frame.sp = base + sp;
                        run_data_slow(
                            rt,
                            world,
                            &view,
                            module_id,
                            fn_idx,
                            ctx,
                            depth,
                            scoped,
                            cursor_base,
                            &mut frame,
                            Inst::new(Op::RefLoad, inst.a, inst.b),
                            &mut rem_fuel,
                            usize::from(orig_pc(pc - 1)) + 1,
                        )?;
                        slots = &mut rt.vstack[base..limit];
                        sp = frame.sp - base;
                    }
                    fop::REF_STORE => {
                        if inst.a == 1 && sp >= local_slots + 2 {
                            let value = slots[sp - 1];
                            let reference = slots[sp - 2];
                            if reference.tag == ValTag::Ref as u8
                                && reference.aux == RefRegion::Stack as u8
                                && let Some(at_slot) = reference.data.checked_add(u32::from(inst.b))
                            {
                                let at_idx = at_slot as usize;
                                if at_idx >= base && at_idx < base + local_slots {
                                    slots[at_idx - base] = value;
                                    sp -= 2;
                                    continue;
                                }
                            }
                        }
                        frame.sp = base + sp;
                        run_data_slow(
                            rt,
                            world,
                            &view,
                            module_id,
                            fn_idx,
                            ctx,
                            depth,
                            scoped,
                            cursor_base,
                            &mut frame,
                            Inst::new(Op::RefStore, inst.a, inst.b),
                            &mut rem_fuel,
                            usize::from(orig_pc(pc - 1)) + 1,
                        )?;
                        slots = &mut rt.vstack[base..limit];
                        sp = frame.sp - base;
                    }
                    fop::INDEX_REF => {
                        if sp < local_slots + 2 {
                            return Err(VmError::StackUnderflow);
                        }
                        let index = slots[sp - 1];
                        let reference = slots[sp - 2];
                        let idx_val =
                            if index.tag == ValTag::I32 as u8 || index.tag == ValTag::U32 as u8 {
                                index.data
                            } else {
                                trap!(TrapCode::BadOperand);
                            };
                        let len = u32::from(inst.b);
                        if idx_val >= len {
                            trap!(TrapCode::OutOfBounds {
                                index: idx_val,
                                len
                            });
                        }
                        let Some((region, key, offset)) = reference.as_reference() else {
                            trap!(TrapCode::BadOperand);
                        };
                        let Some(new_offset) = idx_val
                            .checked_mul(u32::from(inst.a))
                            .and_then(|step| offset.checked_add(step))
                        else {
                            trap!(TrapCode::BadReference);
                        };
                        slots[sp - 2] = Val::reference(region, key, new_offset);
                        sp -= 1;
                    }
                    fop::INDEX_REF_DYN => {
                        if sp < local_slots + 3 {
                            return Err(VmError::StackUnderflow);
                        }
                        let index = slots[sp - 1];
                        let len_val = slots[sp - 2];
                        let reference = slots[sp - 3];
                        let len = if len_val.tag == ValTag::I32 as u8
                            || len_val.tag == ValTag::U32 as u8
                        {
                            len_val.data
                        } else {
                            trap!(TrapCode::BadOperand);
                        };
                        let idx_val =
                            if index.tag == ValTag::I32 as u8 || index.tag == ValTag::U32 as u8 {
                                index.data
                            } else {
                                trap!(TrapCode::BadOperand);
                            };
                        if idx_val >= len {
                            trap!(TrapCode::OutOfBounds {
                                index: idx_val,
                                len
                            });
                        }
                        let Some((region, key, offset)) = reference.as_reference() else {
                            trap!(TrapCode::BadOperand);
                        };
                        let Some(new_offset) = idx_val
                            .checked_mul(u32::from(inst.a))
                            .and_then(|step| offset.checked_add(step))
                        else {
                            trap!(TrapCode::BadReference);
                        };
                        slots[sp - 3] = Val::reference(region, key, new_offset);
                        sp -= 2;
                    }
                    // --- Calls & Returns ---
                    fop::CALL => {
                        charge_fuel!();
                        let argc = usize::from(inst.a);
                        let Some(start) = sp.checked_sub(argc).filter(|&s| s >= local_slots) else {
                            return Err(VmError::StackUnderflow);
                        };
                        sp = start;
                        frame.sp = base + sp;
                        break Exit::Call(inst.b, base + start, argc, ResultsTo::First);
                    }
                    fop::CALL_N => {
                        charge_fuel!();
                        if inst.c == u32::MAX {
                            return Err(VmError::FunctionNotFound);
                        }
                        let param_slots = inst.c as usize;
                        let Some(start) = sp.checked_sub(param_slots).filter(|&s| s >= local_slots)
                        else {
                            return Err(VmError::StackUnderflow);
                        };
                        sp = start;
                        frame.sp = base + sp;
                        let abs_start = base + start;
                        break Exit::Call(
                            inst.b,
                            abs_start,
                            param_slots,
                            ResultsTo::Slots(abs_start),
                        );
                    }
                    fop::CALL_INDIRECT => {
                        charge_fuel!();
                        let argc = usize::from(inst.a);
                        let Some(start) = sp.checked_sub(argc).filter(|&s| s >= local_slots) else {
                            return Err(VmError::StackUnderflow);
                        };
                        sp = start;
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        let pointer = slots[sp];
                        if pointer.tag != ValTag::FnRef as u8 {
                            trap!(TrapCode::BadOperand);
                        }
                        let callee = pointer.data as u16;
                        let Some(callee_fast) = fast_mod.meta(&view, callee) else {
                            trap!(TrapCode::BadOperand);
                        };
                        if callee_fast.param_slots != u16::from(inst.a)
                            || callee_fast.ret_slots != inst.b
                        {
                            trap!(TrapCode::BadOperand);
                        }
                        let dest = base + sp;
                        frame.sp = dest;
                        break Exit::Call(
                            callee,
                            base + start,
                            usize::from(callee_fast.param_slots),
                            ResultsTo::Slots(dest),
                        );
                    }
                    fop::RETURN => {
                        charge_fuel!();
                        let count = usize::from(fast.ret_slots);
                        rt.vstack[base..base + count].fill(Val::UNIT);
                        break Exit::Return(count);
                    }
                    fop::RETURN_VAL => {
                        charge_fuel!();
                        if sp <= local_slots {
                            return Err(VmError::StackUnderflow);
                        }
                        sp -= 1;
                        slots[0] = slots[sp];
                        break Exit::Return(1);
                    }
                    fop::RET => {
                        charge_fuel!();
                        let count = usize::from(fast.ret_slots);
                        let Some(start) = sp.checked_sub(count).filter(|&s| s >= local_slots)
                        else {
                            return Err(VmError::StackUnderflow);
                        };
                        if count == 1 {
                            slots[0] = slots[start];
                        } else if count > 1 {
                            slots.copy_within(start..start + count, 0);
                        }
                        break Exit::Return(count);
                    }
                    // --- Cold / side-effecting ops ---
                    _ => {
                        charge_fuel!();
                        block_orig_start = orig_pc(pc);
                        let raw = inst.c.to_le_bytes();
                        let raw_inst = Inst::from_bytes(raw).ok_or(VmError::TypeMismatch)?;
                        if raw_inst.op == Op::CaseTarget {
                            return Err(VmError::TypeMismatch);
                        }
                        frame.sp = base + sp;
                        run_cold_op(
                            rt,
                            world,
                            &view,
                            module_id,
                            fn_idx,
                            ctx,
                            depth,
                            scoped,
                            cursor_base,
                            &mut frame,
                            raw_inst,
                            &mut rem_fuel,
                            usize::from(orig_pc(pc - 1)) + 1,
                            preparing_installer,
                            restricted,
                        )?;
                        slots = &mut rt.vstack[base..limit];
                        sp = frame.sp - base;
                    }
                }
            };

            match exit {
                Exit::Call(callee, start, argc, results) => {
                    if depth + 1 >= usize::from(rt.vm_limits.max_call_depth) {
                        return Err(VmError::CallDepthExceeded);
                    }
                    if has_commits {
                        let call = Call {
                            module_id,
                            fn_idx: callee,
                            args: Args::Stack(start, argc),
                            ctx,
                            depth: depth + 1,
                            parent_scoped: scoped,
                        };
                        if let Some(update) = opening_update(rt, &call)? {
                            let trap_at = (fn_idx, orig_pc(pc.saturating_sub(1)));
                            let (from, count) =
                                call_in_update(rt, world, call, &mut rem_fuel, update, trap_at)?;
                            match results {
                                ResultsTo::First => {
                                    let result = if count > 0 {
                                        rt.vstack[from]
                                    } else {
                                        Val::UNIT
                                    };
                                    frame.push(&mut rt.vstack, result)?;
                                }
                                ResultsTo::Slots(dest) => {
                                    frame.sp = dest;
                                    frame.reserve(count)?;
                                    rt.vstack.copy_within(from..from + count, dest);
                                }
                            }
                            act = Activation {
                                fn_idx,
                                pc,
                                frame,
                                depth,
                                cursor_base,
                            };
                            continue;
                        }
                    }
                    let callee_fast = fast_mod
                        .meta(&view, callee)
                        .ok_or(VmError::FunctionNotFound)?;
                    let string_base = rt.string_scope.len();
                    let borrow_base = rt.borrow_arena.len();
                    let callee_cursor_base = rt.query_cursors.len();
                    let callee_frame = enter_frame_fast(
                        rt,
                        callee_fast,
                        module_id,
                        callee,
                        Args::Stack(start, argc),
                    )?;
                    rt.call_stack.push(CallRecord {
                        caller: Activation {
                            fn_idx,
                            pc,
                            frame,
                            depth,
                            cursor_base,
                        },
                        caller_scoped: scoped,
                        string_base,
                        borrow_base,
                        results,
                    });
                    act = Activation {
                        fn_idx: callee,
                        pc: 0,
                        frame: callee_frame,
                        depth: depth + 1,
                        cursor_base: callee_cursor_base,
                    };
                }
                Exit::Return(count) => {
                    // The result slots sit at `base`.
                    if rt.call_stack.len() == record_base {
                        return Ok((count, scoped));
                    }
                    let Some(record) = rt.call_stack.pop() else {
                        return Err(VmError::StackUnderflow);
                    };
                    if rt.query_cursors.len() > cursor_base {
                        rt.query_cursors.truncate(cursor_base);
                    }
                    rt.vstack_top = base;
                    if scoped || record.caller_scoped {
                        rt.close_string_scope(
                            record.string_base,
                            record.caller_scoped,
                            &(base..base + count),
                        );
                    }
                    if rt.borrow_arena.len() > record.borrow_base
                        && !returns_borrow(&rt.vstack[base..base + count])
                    {
                        rt.close_borrow_arena(record.borrow_base);
                    }
                    act = record.caller;
                    match record.results {
                        ResultsTo::First => {
                            let result = if count > 0 {
                                rt.vstack[base]
                            } else {
                                Val::UNIT
                            };
                            act.frame.push(&mut rt.vstack, result)?;
                        }
                        ResultsTo::Slots(dest) => {
                            act.frame.sp = dest;
                            act.frame.reserve(count)?;
                            if count == 1 {
                                rt.vstack[dest] = rt.vstack[base];
                            } else if count > 1 {
                                rt.vstack.copy_within(base..base + count, dest);
                            }
                        }
                    }
                }
            }
        }
    })();
    *fuel = rem_fuel;
    res
}

/// Out-of-line cold instruction dispatch: enforces installer restrictions,
/// read-only world access, and string-scope operand moves only for the ops
/// that can trigger them, keeping the hot `interpret` loop's frame tiny.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn exec_cold(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
    pc: usize,
    preparing_installer: bool,
    restricted: bool,
) -> Result<(), VmError> {
    if preparing_installer
        && matches!(
            inst.op,
            Op::ModelStoreField
                | Op::ModelCommit
                | Op::MountBlueprint
                | Op::StrNew
                | Op::StrAssign
                | Op::StrPush
                | Op::StrClear
                | Op::LocalCompStoreField
        )
    {
        return Err(VmError::PermissionDenied);
    }
    if restricted {
        world.permits(crate::format::op_access(inst))?;
    }
    if !rt.string_scope.is_empty() && moves_operands(inst.op) {
        let (pops, _) = crate::format::op_stack_effect(inst, *at.view, at.hdr);
        let first = frame
            .sp
            .saturating_sub(usize::from(pops))
            .max(frame.stack_base);
        for idx in first..frame.sp {
            note_string_moved(rt, rt.vstack[idx]);
        }
    }
    match inst.op {
        Op::PushConst
        | Op::PushUnit
        | Op::PushTrue
        | Op::PushFalse
        | Op::PushSmallI32
        | Op::Pop
        | Op::Dup
        | Op::LoadLocal
        | Op::StoreLocal
        | Op::ReadSelfEntity
        | Op::LoadSlots
        | Op::StoreSlots
        | Op::LocalRef
        | Op::ConstLoad
        | Op::ConstRef
        | Op::LoadPreset
        | Op::KeepPreset
        | Op::DupSlots
        | Op::PopSlots
        | Op::PushFn
        | Op::LoadLayoutValue
        | Op::LoadEventField
        | Op::LoadEventSlot
        | Op::IsRemount
        | Op::LoadComposeArg
        | Op::PushNone => exec_stack(rt, at, frame, inst, pc),
        Op::Arith | Op::Cmp | Op::Unary | Op::Cast => exec_integer(rt, at, frame, inst, pc),
        Op::QueryOpen
        | Op::QueryNext
        | Op::QueryClose
        | Op::RefLoad
        | Op::RefStore
        | Op::IndexRef
        | Op::IndexRefDyn
        | Op::VecLen
        | Op::VecIndexRef
        | Op::RefOffset
        | Op::ModelLoadField
        | Op::IsNone
        | Op::IsSome
        | Op::WrapErr
        | Op::IsErr
        | Op::UnwrapErr
        | Op::MakeEnumPayload
        | Op::EnumDiscriminant
        | Op::EnumUnwrapPayload => exec_data(rt, world, at, frame, inst, fuel, pc),
        Op::ReadAnimatedSignal => op_read_animated_signal(rt, world, at, frame, inst),
        Op::HasComponent => op_has_component(rt, world, at, frame, inst),
        Op::SetupInstallStyleSheet => op_setup_style_sheet(rt, at, frame),
        Op::SetupAddSystem | Op::SetupAddTimer => op_setup_registration(rt, world, at, frame, inst),
        Op::ReadModelBinding => op_read_model_binding(rt, at, frame, inst),
        Op::CmdInsertLocalComp | Op::CmdRemoveComp | Op::CmdDespawn => {
            op_stage_command(rt, world, at, frame, inst)
        }
        Op::CmdEmit => op_emit_module_event(rt, at, frame, inst),
        Op::LocalCompStoreField | Op::LocalCompLoadField => {
            op_local_comp_field(rt, world, at, frame, inst)
        }
        Op::ModelRef => op_model_ref(rt, at, frame, inst, pc),
        Op::VecNew => op_vec_new(rt, at, frame, inst, pc),
        Op::VecPush | Op::VecInsert => op_vec_push_insert(rt, at, frame, inst, pc),
        Op::VecPop => op_vec_pop(rt, at, frame, inst, pc),
        Op::VecRemove => op_vec_remove(rt, at, frame, inst, pc),
        Op::VecData => op_vec_data(rt, at, frame, pc),
        Op::VecClear => op_vec_clear(rt, at, frame, pc),
        Op::Drop => op_drop(rt, at, frame, inst),
        Op::NativeCall => op_native_call(rt, world, at, frame, inst, fuel, pc),
        Op::Trap => op_trap(rt, at, frame, inst, pc),
        Op::ModelLoadFieldUntracked => op_model_load_field_untracked(rt, at, frame, inst),
        Op::ModelStoreField => op_model_store_field(rt, world, at, frame, inst),
        // Marks a mutating method; its call runs the update.
        Op::ModelCommit => Ok(()),
        Op::MountBlueprint => op_mount_blueprint(rt, world, at, frame, inst, fuel),
        Op::StrNew => op_str_new(rt, at, frame, pc),
        Op::StrAssign => op_str_assign(rt, at, frame, pc),
        Op::StrPush => op_str_push(rt, at, frame, pc),
        Op::StrClear => op_str_clear(rt, at, frame),
        Op::StrLen => op_str_len(rt, at, frame),
        Op::StrEq => op_str_eq(rt, at, frame),
        _ => Err(VmError::TypeMismatch),
    }
}

// The instructions below run outside `interpret`. The common ones are
// grouped into helpers the optimizer inlines back into the loop (each has one
// caller); the rare ones are `#[inline(never)]`, so their locals never add to
// the loop's stack frame.

/// Constants, locals, slot moves and context reads.
fn exec_stack(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let view = *at.view;
    let ctx = at.ctx;
    let base = frame.base;
    let local_slots = frame.stack_base - frame.base;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_error(
                at.module_id.0,
                at.fn_idx,
                (pc - 1) as u16,
                $code,
                None,
            ))
        };
    }
    match inst.op {
        Op::PushConst => {
            let val = view.get_const(inst.imm).ok_or(VmError::TypeMismatch)?;
            push!(val)?;
        }
        Op::PushUnit => push!(Val::UNIT)?,
        Op::PushTrue => push!(Val::bool(true))?,
        Op::PushFalse => push!(Val::bool(false))?,
        Op::PushSmallI32 => push!(Val::i32(i32::from(inst.imm as i16)))?,
        Op::Pop => {
            let _ = pop!()?;
        }
        Op::Dup => {
            let top = frame.peek(&rt.vstack)?;
            push!(top)?;
        }
        Op::LoadLocal => {
            let idx = usize::from(inst.aux);
            if idx >= local_slots {
                return Err(VmError::InvalidLocal { index: inst.aux });
            }
            push!(rt.vstack[base + idx])?;
        }
        Op::StoreLocal => {
            let idx = usize::from(inst.aux);
            if idx >= local_slots {
                return Err(VmError::InvalidLocal { index: inst.aux });
            }
            let value = pop!()?;
            rt.vstack[base + idx] = value;
        }
        Op::ReadSelfEntity => push!(ctx.self_entity.map_or(Val::NONE, Val::from_entity))?,
        Op::LoadSlots => {
            let count = usize::from(inst.aux);
            let offset = usize::from(inst.imm);
            if offset + count > local_slots {
                trap!(TrapCode::BadReference);
            }
            let dest = frame.reserve(count)?;
            rt.vstack
                .copy_within(base + offset..base + offset + count, dest);
        }
        Op::StoreSlots => {
            let count = usize::from(inst.aux);
            let offset = usize::from(inst.imm);
            if offset + count > local_slots {
                trap!(TrapCode::BadReference);
            }
            let start = frame.take(count)?;
            rt.vstack.copy_within(start..start + count, base + offset);
        }
        Op::LocalRef => {
            let at = base + usize::from(inst.imm);
            push!(Val::reference(RefRegion::Stack, 0, at as u32))?;
        }
        Op::ConstLoad => {
            let count = usize::from(inst.aux);
            let dest = frame.reserve(count)?;
            for i in 0..count {
                let Some(val) = view.const_data_slot(u32::from(inst.imm) + i as u32) else {
                    trap!(TrapCode::BadReference);
                };
                rt.vstack[dest + i] = val;
            }
        }
        Op::LoadPreset => {
            let value = rt.load_preset(at.module_id, inst.imm)?;
            if at.scoped
                && let Some(slot) = value
            {
                rt.string_scope
                    .push(crate::handles::HANDLE_SCOPE_BIT | slot.data);
            }
            push!(value.unwrap_or(Val::UNIT))?;
            push!(Val::bool(value.is_some()))?;
        }
        Op::KeepPreset => rt.keep_preset(at.module_id, inst.imm, frame.peek(&rt.vstack)?)?,
        Op::ConstRef => push!(Val::reference(RefRegion::Const, 0, u32::from(inst.imm)))?,
        Op::DupSlots => {
            let count = usize::from(inst.aux);
            let start = frame.take(count)?;
            frame.reserve(count * 2)?;
            rt.vstack.copy_within(start..start + count, start + count);
        }
        Op::PopSlots => {
            frame.take(usize::from(inst.aux))?;
        }
        Op::PushFn => push!(Val::fn_ref(inst.imm))?,
        Op::LoadLayoutValue => {
            let dep = usize::from(inst.aux);
            let val = ctx
                .layout_values
                .get(dep)
                .copied()
                .ok_or(VmError::TypeMismatch)?;
            push!(Val::fixed(val))?;
        }
        Op::LoadEventField => {
            let field = usize::from(inst.aux);
            if field == 4 {
                push!(ctx.event_origin.map_or(Val::NONE, Val::from_entity))?;
                return Ok(());
            }
            if let Some(slot) = field.checked_sub(5) {
                let val = ctx
                    .event_payload
                    .get(slot)
                    .copied()
                    .ok_or(VmError::TypeMismatch)?;
                push!(val)?;
                return Ok(());
            }
            let val = ctx
                .event_fields
                .get(field)
                .copied()
                .ok_or(VmError::TypeMismatch)?;
            push!(val)?;
        }
        Op::LoadEventSlot => {
            // SAFETY: `current_event` is set only while the event handler
            // that owns the event runs, and this instruction runs inside it.
            let event = rt.current_event.map(|event| unsafe { &*event });
            let val = event
                .and_then(|event| event.downcast_ref::<crate::ModuleNotification>())
                .and_then(|event| event.slot(usize::from(inst.imm)))
                .ok_or(VmError::TypeMismatch)?;
            push!(val)?;
        }
        Op::IsRemount => push!(Val::bool(ctx.is_remount))?,
        Op::LoadComposeArg => {
            let idx = usize::from(inst.aux);
            let val = ctx
                .compose_args
                .get(idx)
                .copied()
                .ok_or(VmError::TypeMismatch)?;
            push!(val)?;
        }
        Op::PushNone => push!(Val::NONE)?,
        _ => return Err(VmError::TypeMismatch),
    }
    Ok(())
}

/// Typed numeric instructions (`Arith`, `Cmp`, `Unary`, `Cast`).
fn exec_integer(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    if let Err(fault) = exec_numeric(&mut rt.vstack, frame, inst) {
        let code = match fault {
            NumericError::Fault(NumFault::DivideByZero) => TrapCode::DivideByZero,
            NumericError::Fault(NumFault::Overflow) => TrapCode::Overflow,
            NumericError::Fault(NumFault::Type) => TrapCode::BadOperand,
            NumericError::Vm(error) => return Err(error),
        };
        return Err(trap_error(
            at.module_id.0,
            at.fn_idx,
            (pc - 1) as u16,
            code,
            None,
        ));
    }
    Ok(())
}

/// References, vectors, queries, model reads and enum values.
fn exec_data(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let code = at.code;
    let ctx = *at.ctx;
    let cursor_base = at.cursor_base;
    let base = frame.base;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_error(
                at.module_id.0,
                at.fn_idx,
                (pc - 1) as u16,
                $code,
                None,
            ))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    match inst.op {
        Op::QueryOpen => {
            world.record_query_global();
            let index = cursor_base + usize::from(inst.aux);
            if index >= rt.query_cursors.len() {
                rt.query_cursors.resize(index + 1, None);
            }
            rt.query_cursors[index] = Some(QueryCursor {
                descriptor: pc - 1,
                next: 0,
            });
        }
        Op::QueryNext => {
            let natives = crate::runtime::module_natives(&rt.component_types, module_id);
            let slot = &mut rt.query_cursors[cursor_base + usize::from(inst.aux)];
            let next = slot.as_mut().ok_or(VmError::TypeMismatch)?.next(
                world.get()?,
                module_id,
                natives,
                code,
                fuel,
            )?;
            if next.is_none() {
                *slot = None;
            }
            push!(next.map_or(Val::NONE, Val::from_entity))?;
        }
        Op::QueryClose => rt.query_cursors[cursor_base + usize::from(inst.aux)] = None,
        Op::RefLoad => {
            let count = usize::from(inst.aux);
            let reference = pop!()?;
            let dest = frame.reserve(count)?;
            for i in 0..count {
                let Some(val) = ref_read(
                    rt,
                    view,
                    module_id,
                    frame.stack_base,
                    reference,
                    u32::from(inst.imm) + i as u32,
                ) else {
                    trap!(TrapCode::BadReference);
                };
                rt.vstack[dest + i] = val;
            }
        }
        Op::RefStore => {
            let count = usize::from(inst.aux);
            let start = frame.take(count)?;
            let reference = pop!()?;
            if rt.read_only
                && reference
                    .as_reference()
                    .is_some_and(|(region, _, _)| region == RefRegion::Model)
            {
                return Err(VmError::ReadOnly(crate::error::ReadOnlyWrite::Model));
            }
            for i in 0..count {
                let value = rt.vstack[start + i];
                if !ref_write(
                    rt,
                    module_id,
                    base,
                    frame.stack_base,
                    reference,
                    u32::from(inst.imm) + i as u32,
                    value,
                ) {
                    trap!(TrapCode::BadReference);
                }
            }
        }
        Op::IndexRef | Op::IndexRefDyn => {
            let index = pop!()?;
            let len = if inst.op == Op::IndexRef {
                u32::from(inst.imm)
            } else {
                let len = pop!()?;
                match len.tag_enum() {
                    Some(ValTag::I32 | ValTag::U32) => len.data,
                    _ => trap!(TrapCode::BadOperand),
                }
            };
            let reference = pop!()?;
            let index = match index.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => index.data,
                _ => trap!(TrapCode::BadOperand),
            };
            if index >= len {
                trap!(TrapCode::OutOfBounds { index, len });
            }
            let Some((region, key, offset)) = reference.as_reference() else {
                trap!(TrapCode::BadOperand);
            };
            let Some(offset) = index
                .checked_mul(u32::from(inst.aux))
                .and_then(|step| offset.checked_add(step))
            else {
                trap!(TrapCode::BadReference);
            };
            push!(Val::reference(region, key, offset))?;
        }
        Op::VecLen => {
            let handle = pop!()?;
            let (len, _, _) = heap!(rt.heap.shape(module_id, handle));
            push!(Val::u32(len))?;
        }
        Op::VecIndexRef => {
            let index = pop!()?;
            let index = match index.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => index.data,
                _ => trap!(TrapCode::BadOperand),
            };
            let handle = pop!()?;
            push!(heap!(rt.heap.element_ref(module_id, handle, index)))?;
        }
        Op::RefOffset => {
            let reference = pop!()?;
            let Some((region, key, offset)) = reference.as_reference() else {
                trap!(TrapCode::BadOperand);
            };
            let Some(offset) = offset.checked_add(u32::from(inst.imm)) else {
                trap!(TrapCode::BadReference);
            };
            push!(Val::reference(region, key, offset))?;
        }
        Op::ModelLoadField => {
            let slot_id =
                resolve_model_slot(rt, module_id, &rt.vstack[frame.locals()], inst.aux, ctx)?;
            let val = rt
                .get_model_slot(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?
                .load_observed(inst.imm)?;
            push!(val)?;
        }
        Op::IsNone => {
            let val = pop!()?;
            push!(Val::bool(val.is_none()))?;
        }
        Op::IsSome => {
            let val = pop!()?;
            push!(Val::bool(val.is_some()))?;
        }
        Op::WrapErr => {
            let payload = pop!()?;
            push!(Val::wrap_err(payload))?;
        }
        Op::IsErr => {
            let val = pop!()?;
            push!(Val::bool(val.is_err()))?;
        }
        Op::UnwrapErr => {
            let val = pop!()?;
            if !val.is_err() {
                return Err(VmError::TypeMismatch);
            }
            push!(val.unwrap_err())?;
        }
        Op::MakeEnumPayload => {
            let payload = pop!()?;
            push!(Val::enum_payload(inst.imm, payload)?)?;
        }
        Op::EnumDiscriminant => {
            let val = pop!()?;
            push!(Val::u32(val.enum_discriminant()?))?;
        }
        Op::EnumUnwrapPayload => {
            let val = pop!()?;
            push!(val.enum_unwrap_payload()?)?;
        }
        _ => return Err(VmError::TypeMismatch),
    }
    Ok(())
}

#[inline(never)]
fn op_read_animated_signal(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    let kind = crate::format::AnimatedKind::from_u16(inst.imm).ok_or(VmError::TypeMismatch)?;
    let mut slots = [Val::UNIT; 8];
    let slots = slots
        .get_mut(..usize::from(kind.slots()))
        .ok_or(VmError::TypeMismatch)?;
    crate::runtime::read_typed_animated_signal(
        world.get()?,
        module_id,
        &ctx.compose_args,
        inst.aux,
        kind,
        slots,
    )?;
    for &val in slots.iter() {
        push!(val)?;
    }
    Ok(())
}

#[inline(never)]
fn op_has_component(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let value = pop!()?;
    let has = decode_entity_with_ctx(value, ctx).is_ok_and(|entity| {
        world.record_query_entity(entity);
        let Ok(world) = world.get() else {
            return false;
        };
        let natives = crate::runtime::module_natives(&rt.component_types, module_id);
        crate::runtime::has_component(world, module_id, entity, inst.imm, natives)
    });
    let _ = world.get()?;
    push!(Val::bool(has))?;
    Ok(())
}

#[inline(never)]
fn op_setup_style_sheet(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
    // A `StyleSheet` built by native calls: moved out of its handle,
    // which nothing else may share.
    let handle = frame.pop(&rt.vstack)?;
    if rt.pending_install.is_none() {
        return Err(VmError::PermissionDenied);
    }
    let sheet = rt
        .native_handles
        .take_owned(at.module_id, handle)
        .ok_or(VmError::TypeMismatch)?;
    let sheet = alloc::rc::Rc::downcast::<mirui::ui::StyleSheet>(sheet)
        .map_err(|_| VmError::TypeMismatch)?;
    let sheet = alloc::rc::Rc::try_unwrap(sheet).map_err(|_| VmError::TypeMismatch)?;
    if let Some(pending) = rt.pending_install.as_mut() {
        pending.install_native_style_sheet(sheet);
    }
    Ok(())
}

#[inline(never)]
fn op_setup_registration(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let end = frame.sp;
    let start = frame.take(usize::from(inst.aux))?;
    let slots = core::mem::take(&mut rt.vstack);
    let staged = rt.stage_setup_registration(world.get()?, module_id, inst.imm, &slots[start..end]);
    rt.vstack = slots;
    staged?;
    Ok(())
}

#[inline(never)]
fn op_read_model_binding(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    if inst.aux != 0 {
        return Err(VmError::TypeMismatch);
    }
    let slot = rt
        .module_model_slots(module_id)
        .and_then(|slots| slots.get(usize::from(inst.imm)))
        .ok_or(VmError::ModelSlotNotFound)?;
    push!(Val::handle(HandleKind::ModelSlot, slot.0))?;
    Ok(())
}

#[inline(never)]
fn op_stage_command(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    use crate::runtime::DeferredKind;
    let (kind, count) = match inst.op {
        Op::CmdInsertLocalComp => (DeferredKind::InsertLocal(inst.imm), usize::from(inst.aux)),
        Op::CmdRemoveComp => (DeferredKind::RemoveLocal(inst.imm), 0),
        _ => (DeferredKind::Despawn, 0),
    };
    let end = frame.sp;
    let value_start = frame.take(count)?;
    let entity_slot = frame.take(1)?;
    let entity = decode_entity_with_ctx(rt.vstack[entity_slot], ctx)?;
    let slots = core::mem::take(&mut rt.vstack);
    let staged = rt.stage_command(
        world.get()?,
        module_id,
        entity,
        kind,
        &slots[value_start..end],
    );
    rt.vstack = slots;
    staged?;
    Ok(())
}

/// Stage a module event: its carrier takes the payload slots and goes
/// through the callback's command queue like a native `commands.emit`.
#[inline(never)]
fn op_emit_module_event(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    if !rt.ecs_call_active {
        return Err(VmError::PermissionDenied);
    }
    let end = frame.sp;
    let value_start = frame.take(usize::from(inst.aux))?;
    let entity_slot = frame.take(1)?;
    let entity = decode_entity_with_ctx(rt.vstack[entity_slot], *at.ctx)?;
    let key = rt
        .module_event_key(at.module_id, inst.imm)
        .ok_or(VmError::TypeMismatch)?;
    let carrier =
        crate::ModuleNotification::new(&rt.event_payloads, key, &rt.vstack[value_start..end]);
    rt.native_commands.commands().emit(entity, carrier);
    Ok(())
}

#[inline(never)]
fn op_local_comp_field(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let ctx = *at.ctx;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    use crate::runtime::{local_component, local_component_mut};

    let value = if inst.op == Op::LocalCompStoreField {
        Some(pop!()?)
    } else {
        None
    };
    let entity = decode_entity_with_ctx(pop!()?, ctx)?;
    if !world.get()?.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    let field_idx = usize::from(inst.aux);
    if let Some(orig_value) = value {
        let mut value = orig_value;
        let schema = view
            .get_component(inst.imm)
            .and_then(|schema| schema.get_field(inst.aux))
            .ok_or(VmError::TypeMismatch)?;
        if !schema.accepts(value) {
            return Err(VmError::TypeMismatch);
        }
        if local_component(world.get()?, entity, module_id, inst.imm)
            .and_then(|instance| instance.fields.as_slice().get(field_idx))
            .is_none()
        {
            return Err(VmError::TypeMismatch);
        }
        let string_value = if value.tag == ValTag::EnumPayload as u8 {
            value.enum_unwrap_payload()?
        } else {
            value
        };
        if let Ok(slot) = string_value.as_string_slot() {
            rt.string_get(module_id, slot)?;
        }
        if matches!(
            string_value.tag_enum(),
            Some(ValTag::ConstStr | ValTag::CustomColorToken)
        ) && view.get_str(string_value.flags).is_none()
        {
            return Err(VmError::TypeMismatch);
        }
        if value.tag == ValTag::ScratchStr as u8 {
            value = Val::string_slot(alloc_string_from(rt, module_id, view, value)?);
        }
        let (old, still_in_row) = {
            let instance = local_component_mut(world.write()?, entity, module_id, inst.imm)
                .ok_or(VmError::TypeMismatch)?;
            let slice = instance.fields.as_mut_slice();
            let field = slice.get_mut(field_idx).ok_or(VmError::TypeMismatch)?;
            let old = core::mem::replace(field, value);
            let still_in_row = slice.contains(&old);
            (old, still_in_row)
        };
        note_string_moved(rt, orig_value);
        rt.native_handles.keep_created(orig_value);
        if old != value && VmRuntime::needs_drop(old) && !still_in_row {
            if !rt.vstack[..frame.sp].contains(&old) {
                rt.drop_value(module_id, old);
            } else if at.scoped
                && let Some(entry) = VmRuntime::scope_entry(old)
                && !rt.string_scope.contains(&entry)
            {
                // The component no longer owns `old`, but a local on the value
                // stack still holds a copy (e.g. a prior `if let Some(ref x)`).
                // Adopt `old` into the current scoped frame so it stays valid
                // for the remainder of the frame and is reclaimed on return.
                rt.string_scope.push(entry);
            }
        }
    } else {
        world.record_query_entity(entity);
        let value = local_component(world.get()?, entity, module_id, inst.imm)
            .and_then(|instance| instance.fields.as_slice().get(field_idx))
            .copied()
            .ok_or(VmError::TypeMismatch)?;
        push!(value)?;
    }
    Ok(())
}

#[inline(never)]
fn op_model_ref(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    let slot_id = resolve_model_slot(rt, module_id, &rt.vstack[frame.locals()], inst.aux, ctx)?;
    let Ok(key) = u16::try_from(slot_id.0) else {
        trap!(TrapCode::BadReference);
    };
    push!(Val::reference(RefRegion::Model, key, u32::from(inst.imm)))?;
    Ok(())
}

#[inline(never)]
fn op_vec_new(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let scoped = at.scoped;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let owns = inst.aux & crate::heap::VEC_OWNS_ELEMENTS != 0;
    let handle = heap!(
        rt.heap
            .alloc(module_id, inst.imm, owns, rt.vm_limits.heap_bytes)
    );
    if scoped && let Some(entry) = VmRuntime::scope_entry(handle) {
        rt.string_scope.push(entry);
    }
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_vec_push_insert(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let count = usize::from(inst.imm);
    let start = frame.take(count)?;
    let index = if inst.op == Op::VecInsert {
        let index = pop!()?;
        match index.tag_enum() {
            Some(ValTag::I32 | ValTag::U32) => Some(index.data),
            _ => trap!(TrapCode::BadOperand),
        }
    } else {
        None
    };
    let handle = pop!()?;
    let elem = &rt.vstack[start..start + count];
    let budget = rt.vm_limits.heap_bytes;
    match index {
        Some(index) => heap!(rt.heap.insert(module_id, handle, index, elem, budget)),
        None => heap!(rt.heap.push(module_id, handle, elem, budget)),
    }
    if !rt.string_scope.is_empty() && rt.heap.owns_elements(module_id, handle) {
        for idx in start..start + count {
            note_string_moved(rt, rt.vstack[idx]);
        }
    }
    Ok(())
}

#[inline(never)]
fn op_vec_pop(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let scoped = at.scoped;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let count = usize::from(inst.imm);
    let handle = pop!()?;
    let dest = frame.reserve(1 + count)?;
    heap!(
        rt.heap
            .pop(module_id, handle, &mut rt.vstack[dest..dest + 1 + count])
    );
    if scoped && rt.heap.owns_elements(module_id, handle) {
        adopt_owned(rt, dest + 1..dest + 1 + count);
    }
    Ok(())
}

#[inline(never)]
fn op_vec_remove(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let scoped = at.scoped;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let count = usize::from(inst.imm);
    let index = pop!()?;
    let index = match index.tag_enum() {
        Some(ValTag::I32 | ValTag::U32) => index.data,
        _ => trap!(TrapCode::BadOperand),
    };
    let handle = pop!()?;
    let dest = frame.reserve(count)?;
    heap!(
        rt.heap
            .remove(module_id, handle, index, &mut rt.vstack[dest..dest + count])
    );
    if scoped && rt.heap.owns_elements(module_id, handle) {
        adopt_owned(rt, dest..dest + count);
    }
    Ok(())
}

#[inline(never)]
fn op_vec_data(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let handle = pop!()?;
    let (len, _, _) = heap!(rt.heap.shape(module_id, handle));
    let Some((idx, _)) = handle.as_vec_handle() else {
        trap!(TrapCode::BadOperand);
    };
    push!(Val::reference(RefRegion::Heap, idx, 0))?;
    push!(Val::u32(len))?;
    Ok(())
}

#[inline(never)]
fn op_vec_clear(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! heap {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(code) => trap!(code),
            }
        };
    }
    let handle = pop!()?;
    heap!(rt.vec_clear(module_id, handle));
    Ok(())
}

#[inline(never)]
fn op_drop(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame, inst: Inst) -> Result<(), VmError> {
    let module_id = at.module_id;
    let count = usize::from(inst.aux);
    let start = frame.take(count)?;
    for idx in start..start + count {
        let value = rt.vstack[idx];
        rt.drop_value(module_id, value);
    }
    Ok(())
}

#[inline(never)]
fn op_native_call(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let scoped = at.scoped;
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    let import = view
        .get_native_import(inst.imm)
        .ok_or(VmError::ImportNotLinked { index: inst.imm })?;
    let params = usize::from(import.param_slots);
    let rets = usize::from(import.ret_slots);
    if !world.is_write() {
        world.permits(rt.native_access(module_id, inst.imm))?;
    }
    if let Some(id) = rt.lang_intrinsic(module_id, inst.imm) {
        let start = frame.take(params)?;
        let call = crate::lang::Call {
            id,
            start,
            params,
            rets,
        };
        let live_end = frame.stack_base;
        // A string or vector changed in place through a model field updates
        // that model: refused where models are read-only, published by the
        // next commit like a store.
        let model_field = match params {
            0 => None,
            _ => crate::lang::model_receiver(rt, view, module_id, live_end, id, rt.vstack[start]),
        };
        if model_field.is_some() {
            world.permits(crate::Access::Model)?;
        }
        if let Err(code) = crate::lang::run(rt, view, module_id, scoped, frame.base, live_end, call)
        {
            trap!(code);
        }
        if let Some((slot, field)) = model_field
            && let Some(slot) = rt
                .get_model_slot_mut(slot)
                .filter(|slot| slot.owner_module == Some(module_id))
        {
            slot.mark_dirty(field)?;
        }
        frame.reserve(rets)?;
        return Ok(());
    }
    let Some(target) = rt.native_target(module_id, inst.imm) else {
        trap!(TrapCode::Native(crate::native::Trap::Unlinked));
    };
    if params + rets > crate::format::MAX_NATIVE_CALL_SLOTS {
        trap!(TrapCode::Native(crate::native::Trap::SlotCount {
            expected: crate::format::MAX_NATIVE_CALL_SLOTS as u16,
            got: (params + rets) as u16,
        }));
    }
    let start = frame.take(params)?;
    // Arguments and results stay off the value stack during the call, so a
    // closure the native calls back can run on it above this frame.
    let mut slots = [Val::UNIT; crate::format::MAX_NATIVE_CALL_SLOTS];
    slots[..params].copy_from_slice(&rt.vstack[start..start + params]);
    let (args, rest) = slots.split_at_mut(params);
    if rt.native_reads_entity_arg(module_id, inst.imm)
        && let Some(entity) = args.first().and_then(|slot| slot.as_entity())
    {
        world.record_query_entity(entity);
    }
    let out = &mut rest[..rets];
    let granted = native_caps(view.capabilities);
    let required = rt.native_required_caps(module_id, inst.imm);
    if !required.is_pure() && !granted.contains(required) {
        trap!(TrapCode::Native(crate::native::Trap::CapabilityDenied {
            required: required.0 & !granted.0,
        }));
    }
    // SAFETY: `current_event` is set only while the event handler that owns
    // the event runs, and this call ends inside it.
    let event = rt.current_event.map(|event| unsafe { &*event });
    let call = rt.native_handles.begin_call(module_id);
    let staging = rt.ecs_call_active;
    let staged_mark = rt.native_commands.len();
    let reborrow_ambient = rt.native_uses_ambient_world(module_id, inst.imm)
        && args.first().is_none_or(|slot| slot.as_entity().is_none())
        && matches!(
            &*world,
            crate::WorldAccess::Write(w) if mirui::__macro_support::has_world_scope(w)
        );
    let mut bridge = VmBridge {
        rt: &mut *rt,
        view,
        module: module_id,
        scoped,
        ctx: at.ctx,
        fuel,
        depth: at.depth,
        staging,
        failed: None,
        frame_base: frame.base,
        live_end: frame.stack_base,
    };
    let result = if reborrow_ambient {
        let crate::WorldAccess::Write(w) = &mut *world else {
            unreachable!();
        };
        let mut cx = NativeCx::pure().with_vm(&mut bridge);
        if let Some(entity) = at.ctx.self_entity {
            cx = cx.with_entity(entity);
        }
        if let Some(event) = event {
            cx = cx.with_event(event);
        }
        mirui::__macro_support::with_world_scope(w, || target.call(&mut cx, args, out))
    } else {
        let mut cx = NativeCx::with_access(world.reborrow(), granted).with_vm(&mut bridge);
        if let Some(entity) = at.ctx.self_entity {
            cx = cx.with_entity(entity);
        }
        if let Some(event) = event {
            cx = cx.with_event(event);
        }
        target.call(&mut cx, args, out)
    };
    // A closure that trapped stops the whole callback with its own trap.
    let failed = bridge.failed.take();
    let ok = result.is_ok() && failed.is_none();
    rt.native_handles.end_call(call, out, ok);
    if scoped && ok {
        for &value in out.iter() {
            if rt.native_handles.created_in_call(call, value) {
                rt.string_scope
                    .push(crate::handles::HANDLE_SCOPE_BIT | value.data);
            }
        }
    }
    rt.native_handles.finish_call(call);
    if let Some(error) = failed {
        return Err(error);
    }
    match result {
        Ok(()) => {}
        Err(crate::native::Trap::StringBudget) => trap!(TrapCode::StringBudget),
        Err(crate::native::Trap::HeapBudget) => trap!(TrapCode::HeapBudget),
        // In a closure called on a row borrowed through `&mut self`, a
        // native call that reaches for the World finds none.
        Err(crate::native::Trap::NoWorld | crate::native::Trap::ReadOnly)
            if matches!(world, WorldAccess::Borrowed) =>
        {
            return Err(trap_at!(
                pc - 1,
                TrapCode::Native(crate::native::Trap::NoWorld),
                Some(crate::error::TrapMessage::new(
                    "the World is borrowed by the row the closure is called on"
                ))
            ));
        }
        Err(crate::native::Trap::ReadOnly) => {
            return Err(VmError::ReadOnly(crate::error::ReadOnlyWrite::World));
        }
        Err(native) => trap!(TrapCode::Native(native)),
    }
    // A staged change to an entity the module does not own fails the call,
    // as the module's own insert, remove and despawn operations do; the
    // failed call's staged commands are discarded with it.
    if staging
        && rt.native_commands.mutated_from(staged_mark).any(|entity| {
            world.get().is_ok_and(|world| {
                world.is_alive(entity)
                    && !crate::runtime::is_entity_owned_by_module(world, entity, module_id)
            })
        })
    {
        return Err(VmError::PermissionDenied);
    }
    frame.reserve(rets)?;
    rt.vstack[start..start + rets].copy_from_slice(out);
    Ok(())
}

#[inline(never)]
fn op_trap(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    let message = if inst.aux == 1 {
        let text = pop!()?;
        let text = if text.tag == ValTag::ConstStr as u8 {
            view.get_str(text.flags)
        } else {
            text.as_string_slot()
                .ok()
                .and_then(|slot| rt.string_get(module_id, slot).ok())
        };
        let Some(text) = text else {
            trap!(TrapCode::BadOperand);
        };
        Some(crate::error::TrapMessage::new(text))
    } else {
        None
    };
    Err(trap_at!(pc - 1, TrapCode::User(inst.imm), message))
}

#[inline(never)]
fn op_model_load_field_untracked(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    let slot_id = resolve_model_slot(rt, module_id, &rt.vstack[frame.locals()], inst.aux, ctx)?;
    let val = rt
        .get_model_slot(slot_id)
        .ok_or(VmError::ModelSlotNotFound)?
        .load_untracked(inst.imm)?;
    push!(val)?;
    Ok(())
}

#[inline(never)]
fn reclaim_overwritten_field(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    scoped: bool,
    sp: usize,
    old: Val,
) {
    let live_on_stack = rt.vstack[..sp]
        .iter()
        .any(|&v| VmRuntime::vals_share_owned(v, old));
    if !live_on_stack {
        rt.drop_value(module_id, old);
    } else if scoped
        && let Some(entry) = VmRuntime::scope_entry(old)
        && !rt.string_scope.contains(&entry)
    {
        rt.string_scope.push(entry);
    }
}

#[inline(never)]
fn op_model_store_field(
    rt: &mut VmRuntime,
    world: &WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let ctx = *at.ctx;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let val = pop!()?;
    let slot_id = resolve_model_slot(rt, module_id, &rt.vstack[frame.locals()], inst.aux, ctx)?;
    let existing = rt
        .get_model_slot(slot_id)
        .ok_or(VmError::ModelSlotNotFound)?
        .load_untracked(inst.imm)?;
    if let Ok(dst_str_slot) = existing.as_string_slot()
        && is_string_val(val)
    {
        if val.as_string_slot() != Ok(dst_str_slot) {
            let changed = assign_str_val_into_slot(rt, module_id, view, dst_str_slot, val)?;
            if changed {
                rt.get_model_slot_mut(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .mark_dirty(inst.imm)?;
            }
            // `val` was copied into `dst_str_slot` rather than moved into the
            // model field. Reclaim it immediately only when it is frame-scoped,
            // no longer referenced anywhere on the active value stack (including
            // locals and caller frames), and unreferenced elsewhere in the module.
            // Otherwise leave it in `string_scope` so `close_string_scope` frees
            // it safely when its owning frame returns.
            if val.as_string_slot().is_ok()
                && !rt.vstack[..frame.sp]
                    .iter()
                    .any(|&v| VmRuntime::vals_share_owned(v, val))
                && !rt.value_referenced_in_module(world.get().ok(), module_id, val)
                && rt.take_scoped_value(val)
            {
                rt.drop_value(module_id, val);
            }
        } else {
            note_string_moved(rt, val);
            rt.get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?
                .mark_dirty(inst.imm)?;
        }
    } else if val.tag == ValTag::ScratchStr as u8 {
        let new_slot = alloc_string_from(rt, module_id, view, val)?;
        let stored = Val::string_slot(new_slot);
        rt.get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?
            .store(inst.imm, stored)?;
        if !VmRuntime::vals_share_owned(existing, stored)
            && VmRuntime::needs_drop(existing)
            && !rt.value_referenced_in_module(world.get().ok(), module_id, existing)
        {
            reclaim_overwritten_field(rt, module_id, at.scoped, frame.sp, existing);
        }
    } else {
        rt.get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?
            .store(inst.imm, val)?;
        note_string_moved(rt, val);
        rt.native_handles.keep_created(val);
        if !VmRuntime::vals_share_owned(existing, val)
            && VmRuntime::needs_drop(existing)
            && !rt.value_referenced_in_module(world.get().ok(), module_id, existing)
        {
            reclaim_overwritten_field(rt, module_id, at.scoped, frame.sp, existing);
        }
    }
    Ok(())
}

/// Whether `results`, a returned `Result`, is an `Err`: a wrapped value in
/// the one-slot form, a non-zero variant tag otherwise.
fn is_err(results: &[Val]) -> bool {
    match results {
        [tag] => tag.is_err(),
        [tag, ..] => tag.data != 0,
        [] => false,
    }
}

/// The watches an accepted mutating method selects: its Model's index and
/// the predicate's mask over the change it returned, at
/// `rt.vstack[base..base + count]`.
#[allow(clippy::too_many_arguments)]
fn watch_selection(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    view: &ModuleView<'_>,
    call: &Call<'_>,
    fuel: &mut u32,
    slot_id: ModelSlotId,
    base: usize,
    count: usize,
) -> Result<Option<(u16, u32)>, VmError> {
    let Some(model) = rt
        .get_module(call.module_id)
        .and_then(|loaded| loaded.model_slots.iter().position(|&s| s == slot_id))
    else {
        return Ok(None);
    };
    let model = model as u16;
    let Some(entry) = view
        .iter_model_watch()
        .flatten()
        .find(|entry| entry.model == model)
    else {
        return Ok(None);
    };
    let Some(method) = entry
        .methods()
        .find(|method| method.function == call.fn_idx)
    else {
        return Ok(None);
    };
    let Some(predicate) = view.get_function(entry.predicate) else {
        return Ok(None);
    };
    if method.result && is_err(&rt.vstack[base..base + count]) {
        return Ok(None);
    }
    // An `Ok` is its payload in the one-slot form, after the tag otherwise.
    let change = if method.result && count > 1 {
        base + 1
    } else {
        base
    };
    let width = usize::from(predicate.param_slots);
    if change + width > base + count {
        return Ok(None);
    }
    // The predicate's frame goes above the method's results, which it reads
    // as its arguments.
    let saved_top = rt.vstack_top;
    rt.vstack_top = base + count;
    let ran = call_frame_plain(
        rt,
        world,
        Call {
            module_id: call.module_id,
            fn_idx: entry.predicate,
            args: Args::Stack(change, width),
            ctx: call.ctx,
            depth: call.depth + 1,
            parent_scoped: false,
        },
        fuel,
    );
    rt.vstack_top = saved_top;
    let (mask_at, mask_count) = ran?;
    let mask = if mask_count > 0 {
        rt.vstack[mask_at].data
    } else {
        0
    };
    Ok((mask != 0).then_some((model, mask)))
}

#[inline(never)]
fn op_mount_blueprint(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    fuel: &mut u32,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let hdr = at.hdr;
    let ctx = at.ctx;
    let depth = at.depth;
    let base = frame.base;
    let local_slots = frame.stack_base - frame.base;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let parent_val = pop!()?;
    let parent = resolve_mount_parent(world.get()?, module_id, parent_val, ctx.self_entity)?;
    let mut compose_args = ctx.compose_args;
    let fwd_count = if inst.aux > 0 {
        usize::from(inst.aux).min(8)
    } else {
        usize::from(hdr.param_slots).saturating_sub(1).min(8)
    };
    for (i, slot) in compose_args.iter_mut().take(fwd_count).enumerate() {
        *slot = if 1 + i < local_slots {
            rt.vstack[base + 1 + i]
        } else {
            Val::UNIT
        };
    }
    let world = world.write()?;
    let captures = rt.claim_captures(world, module_id, parent, &compose_args[..fwd_count]);
    let spawned = rt.mount_blueprint_nested(
        world,
        module_id,
        parent,
        inst.imm,
        &compose_args,
        fuel,
        depth + 1,
    );
    if let Some(captures) = captures {
        captures.finish(rt, world, spawned.as_ref().ok().copied(), &compose_args);
    }
    push!(Val::from_entity(spawned?))?;
    Ok(())
}

#[inline(never)]
fn op_str_new(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let scoped = at.scoped;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! budget {
        ($result:expr) => {
            match $result {
                Err(VmError::ResourceLimitExceeded) => trap!(TrapCode::StringBudget),
                other => other?,
            }
        };
    }
    let init_val = pop!()?;
    let slot_id = match init_val.tag_enum() {
        Some(ValTag::ConstStr) => {
            let s = view.get_str(init_val.flags).ok_or(VmError::TypeMismatch)?;
            budget!(rt.alloc_string_slot(module_id, s))
        }
        Some(ValTag::ScratchStr | ValTag::Handle) => {
            budget!(alloc_string_from(rt, module_id, view, init_val))
        }
        Some(ValTag::Unit) => rt.alloc_string_slot(module_id, "")?,
        _ => return Err(VmError::TypeMismatch),
    };
    if scoped {
        rt.string_scope.push(slot_id);
    }
    push!(Val::string_slot(slot_id))?;
    Ok(())
}

#[inline(never)]
fn op_str_assign(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! budget {
        ($result:expr) => {
            match $result {
                Err(VmError::ResourceLimitExceeded) => trap!(TrapCode::StringBudget),
                other => other?,
            }
        };
    }
    let src_val = pop!()?;
    let dst_val = pop!()?;
    let dst_slot = dst_val.as_string_slot()?;
    budget!(assign_str_val_into_slot(
        rt, module_id, view, dst_slot, src_val
    ));
    push!(dst_val)?;
    Ok(())
}

#[inline(never)]
fn op_str_push(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    pc: usize,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    macro_rules! trap_at {
        ($pc:expr, $code:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, None)
        };
        ($pc:expr, $code:expr, $message:expr) => {
            trap_error(at.module_id.0, at.fn_idx, $pc as u16, $code, $message)
        };
    }
    macro_rules! trap {
        ($code:expr) => {
            return Err(trap_at!(pc - 1, $code))
        };
    }
    macro_rules! budget {
        ($result:expr) => {
            match $result {
                Err(VmError::ResourceLimitExceeded) => trap!(TrapCode::StringBudget),
                other => other?,
            }
        };
    }
    let suffix_val = pop!()?;
    let dst_val = pop!()?;
    let dst_slot = dst_val.as_string_slot()?;
    budget!(push_str_val_into_slot(
        rt, module_id, view, dst_slot, suffix_val
    ));
    Ok(())
}

#[inline(never)]
fn op_str_clear(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let dst_val = pop!()?;
    let dst_slot = dst_val.as_string_slot()?;
    let _ = rt.string_clear_in_place(module_id, dst_slot)?;
    Ok(())
}

#[inline(never)]
fn op_str_len(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let val = pop!()?;
    let s = resolve_str_val(module_id, val, view, &rt.scratch, &rt.string_slots)?;
    push!(Val::u32(s.len() as u32))?;
    Ok(())
}

#[inline(never)]
fn op_str_eq(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let b = pop!()?;
    let a = pop!()?;
    let sa = resolve_str_val(module_id, a, view, &rt.scratch, &rt.string_slots)?;
    let sb = resolve_str_val(module_id, b, view, &rt.scratch, &rt.string_slots)?;
    push!(Val::bool(sa == sb))?;
    Ok(())
}

enum NumericError {
    Fault(NumFault),
    Vm(VmError),
}

impl From<NumFault> for NumericError {
    fn from(fault: NumFault) -> Self {
        Self::Fault(fault)
    }
}

impl From<VmError> for NumericError {
    fn from(error: VmError) -> Self {
        Self::Vm(error)
    }
}

/// Typed `Arith` / `Cmp` / `Unary` / `Cast` on the operand stack.
#[inline(never)]
fn exec_numeric(slots: &mut [Val], frame: &mut Frame, inst: Inst) -> Result<(), NumericError> {
    let kind = NumKind::from_u8(inst.aux & 0x0f).ok_or(NumFault::Type)?;
    let sub = inst.aux >> 4;
    let width = usize::from(kind.slots());
    match inst.op {
        Op::Arith => {
            let op = ArithOp::from_u8(sub).ok_or(NumFault::Type)?;
            let rhs_width = usize::from(op.rhs_slots(kind));
            let start = frame.take(width + rhs_width)?;
            let lhs = Num::read(kind, &slots[start..start + width])?;
            let rhs_kind = if rhs_width == width {
                kind
            } else {
                NumKind::U32
            };
            let rhs = Num::read(rhs_kind, &slots[start + width..start + width + rhs_width])?;
            let result = lhs.arith(op, rhs)?;
            frame.reserve(width)?;
            result.write(&mut slots[start..start + width]);
        }
        Op::Cmp => {
            let op = CmpOp::from_u8(sub).ok_or(NumFault::Type)?;
            let start = frame.take(width * 2)?;
            let lhs = Num::read(kind, &slots[start..start + width])?;
            let rhs = Num::read(kind, &slots[start + width..start + width * 2])?;
            let result = lhs.compare(op, rhs)?;
            frame.reserve(1)?;
            slots[start] = Val::bool(result);
        }
        Op::Unary => {
            let op = UnaryOp::from_u8(sub).ok_or(NumFault::Type)?;
            let start = frame.take(width)?;
            let result = Num::read(kind, &slots[start..start + width])?.unary(op)?;
            frame.reserve(width)?;
            result.write(&mut slots[start..start + width]);
        }
        _ => {
            let from = NumKind::from_u8(sub).ok_or(NumFault::Type)?;
            let from_width = usize::from(from.slots());
            let start = frame.take(from_width)?;
            let result = Num::read(from, &slots[start..start + from_width])?.cast(kind);
            frame.reserve(width)?;
            result.write(&mut slots[start..start + width]);
        }
    }
    Ok(())
}

/// Read slot `extra` past a reference. `live_end` bounds stack references to
/// the locals of the running frame and its callers.
#[inline(never)]
pub(crate) fn ref_read(
    rt: &VmRuntime,
    view: ModuleView<'_>,
    module_id: ModuleId,
    live_end: usize,
    reference: Val,
    extra: u32,
) -> Option<Val> {
    let (region, key, offset) = reference.as_reference()?;
    let at = offset.checked_add(extra)?;
    match region {
        RefRegion::Stack => {
            let at = usize::try_from(at).ok().filter(|&at| at < live_end)?;
            rt.vstack.get(at).copied()
        }
        RefRegion::Const => view.const_data_slot(at),
        RefRegion::Model => {
            let slot = rt.get_model_slot(ModelSlotId(u32::from(key)))?;
            if slot.owner_module != Some(module_id) {
                return None;
            }
            slot.load_observed(u16::try_from(at).ok()?).ok()
        }
        RefRegion::Heap => rt.heap.read(module_id, key, at),
        RefRegion::Borrow => {
            let at = usize::try_from(at).ok()?;
            rt.borrow_arena
                .get(at)
                .filter(|(owner, _)| *owner == module_id)
                .and_then(|(_, source)| match source {
                    crate::runtime::BorrowSource::Owned(value) => Some(*value),
                    _ => None,
                })
        }
        RefRegion::LiteralBytes => {
            let byte = view.get_str(key)?.as_bytes().get(at as usize)?;
            Some(Val::u32(u32::from(*byte)))
        }
        RefRegion::Slice => {
            use crate::runtime::BorrowSource;
            let (owner, source) = rt.borrow_arena.get(usize::from(key))?;
            if *owner != module_id {
                return None;
            }
            match source {
                BorrowSource::Native { owner, read } => {
                    read(rt.native_handles.value_ref(module_id, *owner)?.as_ref(), at)
                }
                BorrowSource::Owned(_) => None,
                BorrowSource::Bytes { slot, generation } => {
                    let text = rt.string_slots.get(*slot as usize)?.as_ref()?;
                    if text.generation != *generation || text.owner_module != module_id {
                        return None;
                    }
                    text.buf
                        .as_bytes()
                        .get(at as usize)
                        .map(|&b| Val::u32(u32::from(b)))
                }
            }
        }
    }
}

/// Write through a reference; `false` when the target is read-only or out of
/// range.
#[inline(never)]
pub(crate) fn ref_write(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    frame_base: usize,
    live_end: usize,
    reference: Val,
    extra: u32,
    value: Val,
) -> bool {
    let Some((region, key, offset)) = reference.as_reference() else {
        return false;
    };
    let Some(at) = offset.checked_add(extra) else {
        return false;
    };
    match region {
        RefRegion::Stack => {
            let Some(at) = usize::try_from(at).ok().filter(|&at| at < live_end) else {
                return false;
            };
            if at < frame_base {
                // A caller's local now holds it; this frame must not release it.
                note_string_moved(rt, value);
            }
            rt.vstack[at] = value;
            true
        }
        RefRegion::Heap => {
            if rt.heap.owns_key(key) {
                note_string_moved(rt, value);
            }
            rt.heap.write(module_id, key, at, value).is_some()
        }
        RefRegion::Model => {
            let Ok(field) = u16::try_from(at) else {
                return false;
            };
            if rt.read_only {
                return false;
            }
            note_string_moved(rt, value);
            rt.get_model_slot_mut(ModelSlotId(u32::from(key)))
                .filter(|slot| slot.owner_module == Some(module_id))
                .is_some_and(|slot| slot.store(field, value).is_ok())
        }
        RefRegion::Const | RefRegion::Borrow | RefRegion::LiteralBytes | RefRegion::Slice => false,
    }
}

/// The module's string slots, as seen by native calls. Strings a native
/// call creates in a scoped frame belong to that frame.
/// The interpreter as a native call sees it: string storage, opaque
/// handles, the callback's command queue, and calls back into bytecode.
struct VmBridge<'a> {
    rt: &'a mut VmRuntime,
    view: ModuleView<'a>,
    module: ModuleId,
    /// Whether the calling function's strings are scoped.
    scoped: bool,
    ctx: &'a ExecContext,
    fuel: &'a mut u32,
    /// Depth of the calling function.
    depth: usize,
    staging: bool,
    /// The error a called-back closure stopped with.
    failed: Option<VmError>,
    /// The calling frame's base and the end of its locals, which bound the
    /// stack references a `&[T]` argument may hold.
    frame_base: usize,
    live_end: usize,
}

impl crate::native::NativeStrings for VmBridge<'_> {
    fn read(&self, slot: Val) -> Result<&str, crate::native::Trap> {
        if slot.tag == ValTag::ConstStr as u8 {
            return self
                .view
                .get_str(slot.flags)
                .ok_or(crate::native::Trap::InvalidHandle);
        }
        let id = slot
            .as_string_slot()
            .map_err(|_| crate::native::Trap::InvalidHandle)?;
        self.rt
            .string_get(self.module, id)
            .map_err(|_| crate::native::Trap::InvalidHandle)
    }

    fn alloc(&mut self, text: &str) -> Result<Val, crate::native::Trap> {
        let id = self
            .rt
            .alloc_string_slot(self.module, text)
            .map_err(|_| crate::native::Trap::StringBudget)?;
        if self.scoped {
            self.rt.string_scope.push(id);
        }
        Ok(Val::string_slot(id))
    }
}

impl crate::native::NativeVm for VmBridge<'_> {
    fn module_id(&self) -> Option<ModuleId> {
        Some(self.module)
    }

    fn strings(&mut self) -> &mut dyn crate::native::NativeStrings {
        self
    }

    fn ref_read(&self, reference: Val, extra: u32) -> Result<Val, crate::native::Trap> {
        ref_read(
            self.rt,
            self.view,
            self.module,
            self.live_end,
            reference,
            extra,
        )
        .ok_or(crate::native::Trap::OutOfBounds)
    }

    fn take_string_buf(&mut self) -> alloc::string::String {
        self.rt.take_string_buf()
    }

    fn recycle_string_buf(&mut self, buf: alloc::string::String) {
        self.rt.recycle_string_buf(buf);
    }

    fn static_str(&mut self, slot: Val) -> Option<&'static str> {
        if slot.tag == ValTag::ConstStr as u8 {
            let text = self.view.get_str(slot.flags)?;
            return Some(self.rt.static_str(self.module, slot.flags, text));
        }
        self.kept_static_str(slot)
    }

    fn kept_static_str(&mut self, slot: Val) -> Option<&'static str> {
        // The string slot a `&'static str` result became crosses back as
        // that same static text while it holds it; any other string is
        // refused.
        let id = slot.as_string_slot().ok()?;
        let text = crate::native::NativeStrings::read(self, slot).ok()?;
        self.rt.kept_static_str(id, text)
    }

    fn keep_static_str(&mut self, slot: Val, text: &'static str) {
        if let Ok(id) = slot.as_string_slot() {
            self.rt.keep_static_str(id, text);
        }
    }

    fn const_slice(
        &mut self,
        reference: Val,
    ) -> Option<Option<&'static (dyn core::any::Any + Send + Sync)>> {
        match reference.as_reference()? {
            (RefRegion::Const, _, offset) => Some(self.rt.const_slice(self.module, offset)),
            _ => None,
        }
    }

    fn keep_const_slice(
        &mut self,
        reference: Val,
        kept: &'static (dyn core::any::Any + Send + Sync),
    ) {
        if let Some((RefRegion::Const, _, offset)) = reference.as_reference() {
            self.rt.keep_const_slice(self.module, offset, kept);
        }
    }

    fn kept_objects(
        &mut self,
    ) -> Option<&mut alloc::vec::Vec<(crate::native::KeptKey, alloc::rc::Rc<dyn core::any::Any>)>>
    {
        Some(&mut self.rt.kept_objects)
    }

    fn const_slice_offset(
        &self,
        kept: &dyn Fn(&'static (dyn core::any::Any + Send + Sync)) -> bool,
    ) -> Option<u32> {
        self.rt.const_slice_offset(self.module, kept)
    }

    fn vec_shape(&self, handle: Val) -> Result<(u32, u16), crate::native::Trap> {
        let (len, elem_slots, _) = self
            .rt
            .heap
            .shape(self.module, handle)
            .map_err(|_| crate::native::Trap::InvalidHandle)?;
        Ok((len, elem_slots))
    }

    fn vec_slot(&self, handle: Val, at: u32) -> Result<Val, crate::native::Trap> {
        self.rt
            .heap
            .elements(self.module, handle)
            .ok_or(crate::native::Trap::InvalidHandle)?
            .get(at as usize)
            .copied()
            .ok_or(crate::native::Trap::OutOfBounds)
    }

    fn vec_new(
        &mut self,
        elem_slots: u16,
        len: u32,
        slots: &[Val],
    ) -> Result<Val, crate::native::Trap> {
        use crate::native::Trap;
        let width = usize::from(elem_slots);
        if slots.len() != len as usize * width {
            return Err(Trap::SlotCount {
                expected: (len as usize * width).min(usize::from(u16::MAX)) as u16,
                got: slots.len().min(usize::from(u16::MAX)) as u16,
            });
        }
        // Text the call borrows for its own use cannot be stored.
        if slots.iter().any(|&value| {
            matches!(
                ValTag::from_u8(value.tag),
                Some(ValTag::ScratchStr | ValTag::TempArena)
            )
        }) {
            return Err(Trap::Unsupported);
        }
        // The vector owns its elements' strings, vectors and handles, and
        // releases them when it is dropped, as one the module built would.
        let budget = self.rt.vm_limits.heap_bytes;
        let heap_trap = |_| Trap::HeapBudget;
        let handle = self
            .rt
            .heap
            .alloc(self.module, elem_slots, true, budget)
            .map_err(heap_trap)?;
        for i in 0..len as usize {
            let element = &slots[i * width..(i + 1) * width];
            if let Err(code) = self.rt.heap.push(self.module, handle, element, budget) {
                // The elements are still the call's; free the vector alone.
                if let Some(idx) = self.rt.heap.free(self.module, handle) {
                    let (_, data) = self.rt.heap.take_freed(idx);
                    self.rt.heap.restore(idx, data);
                }
                return Err(heap_trap(code));
            }
        }
        for &value in slots {
            note_string_moved(self.rt, value);
            self.rt.native_handles.keep_created(value);
        }
        if self.scoped
            && let Some(entry) = VmRuntime::scope_entry(handle)
        {
            self.rt.string_scope.push(entry);
        }
        Ok(handle)
    }

    fn borrow_slice(
        &mut self,
        owner: Val,
        read: fn(&dyn core::any::Any, u32) -> Option<Val>,
    ) -> Result<Val, crate::native::Trap> {
        self.rt
            .borrow_slice(
                self.module,
                crate::runtime::BorrowSource::Native { owner, read },
            )
            .map_err(|_| crate::native::Trap::HeapBudget)
    }

    fn alloc_borrow(&mut self, slots: &[Val]) -> Result<Val, crate::native::Trap> {
        use crate::native::Trap;
        if slots.iter().any(|&value| {
            matches!(
                ValTag::from_u8(value.tag),
                Some(ValTag::ScratchStr | ValTag::TempArena)
            )
        }) {
            return Err(Trap::Unsupported);
        }
        let budget = self.rt.vm_limits.heap_bytes as usize;
        let next_slots = self
            .rt
            .borrow_arena
            .len()
            .checked_add(slots.len())
            .ok_or(Trap::HeapBudget)?;
        if next_slots
            .saturating_mul(core::mem::size_of::<(ModuleId, crate::runtime::BorrowSource)>())
            > budget
        {
            return Err(Trap::HeapBudget);
        }
        let start = u32::try_from(self.rt.borrow_arena.len()).map_err(|_| Trap::HeapBudget)?;
        for &value in slots {
            note_string_moved(self.rt, value);
            self.rt.native_handles.keep_created(value);
            self.rt
                .borrow_arena
                .push((self.module, crate::runtime::BorrowSource::Owned(value)));
        }
        Ok(Val::reference(RefRegion::Borrow, 0, start))
    }

    fn ref_write(
        &mut self,
        reference: Val,
        extra: u32,
        value: Val,
    ) -> Result<(), crate::native::Trap> {
        // A string or handle the native call made is released when the call
        // ends, so it cannot be stored into the caller's slots.
        if matches!(
            ValTag::from_u8(value.tag),
            Some(ValTag::ScratchStr | ValTag::TempArena | ValTag::Handle)
        ) {
            return Err(crate::native::Trap::Unsupported);
        }
        ref_write(
            self.rt,
            self.module,
            self.frame_base,
            self.live_end,
            reference,
            extra,
            value,
        )
        .then_some(())
        .ok_or(crate::native::Trap::OutOfBounds)
    }

    fn handles(&mut self) -> &mut dyn crate::native::NativeHandles {
        &mut self.rt.native_handles
    }

    fn commands(&mut self) -> Option<mirui::__macro_support::DeferredCommands<'_>> {
        self.staging.then(|| self.rt.native_commands.commands())
    }

    fn call(
        &mut self,
        world: &mut WorldAccess<'_>,
        callable: crate::native::VmCallable,
        args: &[Val],
        out: &mut [Val],
    ) -> Result<(), crate::native::Trap> {
        use crate::native::Trap;
        if self.failed.is_some() {
            return Err(Trap::Callback);
        }
        let hdr = self
            .view
            .get_function(callable.function)
            .ok_or(Trap::BadSlot { index: 0 })?;
        if usize::from(hdr.param_slots) != 1 + args.len() {
            return Err(Trap::SlotCount {
                expected: hdr.param_slots,
                got: (1 + args.len()).min(usize::from(u16::MAX)) as u16,
            });
        }
        if usize::from(hdr.ret_slots) != out.len() {
            return Err(Trap::SlotCount {
                expected: hdr.ret_slots,
                got: out.len().min(usize::from(u16::MAX)) as u16,
            });
        }
        let result = call_frame(
            self.rt,
            world,
            self.module,
            callable.function,
            Args::Env(callable.env, args),
            self.ctx,
            self.fuel,
            self.depth + 1,
            self.scoped,
        );
        match result {
            Ok((base, count)) => {
                out.copy_from_slice(&self.rt.vstack[base..base + count]);
                Ok(())
            }
            Err(error) => {
                self.failed = Some(error);
                Err(Trap::Callback)
            }
        }
    }
}

/// Capability bits a native callee receives for a module.
pub(crate) fn native_caps(mask: crate::format::CapabilityMask) -> Caps {
    use crate::format::CapabilityMask;
    let mut caps = Caps::PURE;
    if mask.allows(CapabilityMask::HOST_READ) {
        caps = caps.union(Caps::READ_WORLD);
    }
    if mask.allows(CapabilityMask::HOST_WRITE) {
        caps = caps.union(Caps::WRITE_WORLD).union(Caps::COMMANDS);
    }
    caps
}

/// A string handle stored outside the value stack no longer belongs to the
/// scoped frame that created it.
pub(crate) fn note_string_moved(rt: &mut VmRuntime, value: Val) {
    rt.take_scoped_value(value);
}

/// An owned value taken out of a vector belongs to the scoped frame that
/// took it until it is moved on.
fn adopt_owned(rt: &mut VmRuntime, values: core::ops::Range<usize>) {
    for idx in values {
        if let Some(entry) = VmRuntime::scope_entry(rt.vstack[idx]) {
            rt.string_scope.push(entry);
        }
    }
}

/// Instructions that store their operands outside the value stack.
fn moves_operands(op: Op) -> bool {
    matches!(
        op,
        Op::SetupAddSystem | Op::SetupAddTimer | Op::MakeEnumPayload | Op::WrapErr
    )
}

#[inline(never)]
fn resolve_model_slot(
    rt: &VmRuntime,
    module_id: ModuleId,
    locals: &[Val],
    aux: u8,
    ctx: ExecContext,
) -> Result<ModelSlotId, VmError> {
    resolve_model_slot_by(rt, module_id, |index| locals.get(index).copied(), aux, ctx)
}

/// [`resolve_model_slot`] with the locals read by `local`.
fn resolve_model_slot_by(
    rt: &VmRuntime,
    module_id: ModuleId,
    local: impl FnOnce(usize) -> Option<Val>,
    aux: u8,
    ctx: ExecContext,
) -> Result<ModelSlotId, VmError> {
    let slot_id = if aux == 0xff {
        if let Some(slot) = ctx.default_model_slot {
            slot
        } else {
            rt.get_module(module_id)
                .and_then(|m| m.model_slots.first().copied())
                .ok_or(VmError::ModelSlotNotFound)?
        }
    } else if aux >= 0x80 {
        let local_idx = usize::from(aux & 0x7f);
        let handle = local(local_idx).ok_or(VmError::ModelSlotNotFound)?;
        return crate::lang::model_list::slot_of_handle(rt, module_id, handle)
            .ok_or(VmError::ModelSlotNotFound);
    } else {
        rt.get_module(module_id)
            .and_then(|m| m.model_slots.get(usize::from(aux)).copied())
            .ok_or(VmError::ModelSlotNotFound)?
    };
    let slot = rt
        .get_model_slot(slot_id)
        .ok_or(VmError::ModelSlotNotFound)?;
    if slot.owner_module != Some(module_id) {
        return Err(VmError::ModelSlotNotFound);
    }
    Ok(slot_id)
}

pub(crate) fn decode_entity_with_ctx(val: Val, ctx: ExecContext) -> Result<Entity, VmError> {
    decode_entity(val, ctx.self_entity)
}

/// The entity `val` names; `Unit` and a truncated generation resolve to
/// `self_entity`.
fn decode_entity(val: Val, self_entity: Option<Entity>) -> Result<Entity, VmError> {
    if let Some(approx) = val.as_entity() {
        if let Some(self_e) = self_entity
            && self_e.id == approx.id
            && (self_e.generation & 0x00ff_ffff) == approx.generation
        {
            return Ok(self_e);
        }
        return Ok(approx);
    }
    if val.tag == ValTag::Unit as u8
        && let Some(entity) = self_entity
    {
        return Ok(entity);
    }
    Err(VmError::InvalidEntity)
}

/// Resolve a parent entity for `Op::MountBlueprint`: allows the explicitly granted
/// host parent (`ctx.self_entity`) or any widget owned by `module_id`.
fn resolve_mount_parent(
    world: &World,
    module_id: ModuleId,
    val: Val,
    self_entity: Option<Entity>,
) -> Result<Entity, VmError> {
    let entity = decode_entity(val, self_entity)?;
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    if self_entity == Some(entity)
        || crate::runtime::is_entity_owned_by_module(world, entity, module_id)
    {
        return Ok(entity);
    }
    Err(VmError::InvalidEntity)
}

fn is_string_val(val: Val) -> bool {
    matches!(val.tag_enum(), Some(ValTag::ConstStr | ValTag::ScratchStr))
        || val.as_string_slot().is_ok()
}

fn assign_str_val_into_slot(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    dst_slot: u32,
    src_val: Val,
) -> Result<bool, VmError> {
    if src_val.as_string_slot() == Ok(dst_slot) {
        rt.string_get(module_id, dst_slot)?;
        return Ok(false);
    }
    let text = copy_str_val(rt, module_id, view, src_val)?;
    let result = rt.string_assign_in_place(module_id, dst_slot, &text);
    rt.string_tmp = text;
    result
}

fn push_str_val_into_slot(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    dst_slot: u32,
    suffix_val: Val,
) -> Result<bool, VmError> {
    let text = copy_str_val(rt, module_id, view, suffix_val)?;
    let result = rt.string_push_in_place(module_id, dst_slot, &text);
    rt.string_tmp = text;
    result
}

/// Copy the text of a const, scratch or slot string into the runtime's
/// reusable buffer; the caller puts the buffer back into `rt.string_tmp`.
fn copy_str_val(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    value: Val,
) -> Result<alloc::string::String, VmError> {
    let mut text = core::mem::take(&mut rt.string_tmp);
    text.clear();
    match resolve_str_val(module_id, value, view, &rt.scratch, &rt.string_slots) {
        Ok(source) => {
            text.push_str(source);
            Ok(text)
        }
        Err(error) => {
            rt.string_tmp = text;
            Err(error)
        }
    }
}

/// Allocate a string slot holding a copy of a const, scratch or slot string.
fn alloc_string_from(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    value: Val,
) -> Result<u32, VmError> {
    let text = copy_str_val(rt, module_id, view, value)?;
    let result = rt.alloc_string_slot(module_id, &text);
    rt.string_tmp = text;
    result
}

pub(crate) fn resolve_str_val<'a>(
    module_id: ModuleId,
    val: Val,
    view: ModuleView<'a>,
    scratch: &'a ScratchBuf,
    string_slots: &'a [Option<crate::runtime::DynamicStringSlot>],
) -> Result<&'a str, VmError> {
    match val.tag_enum() {
        Some(ValTag::ConstStr | ValTag::ScratchStr) => val.as_transient_str(view, scratch),
        Some(ValTag::Handle) if val.as_string_slot().is_ok() => {
            let sid = val.as_string_slot()?;
            string_slots
                .get(sid as usize)
                .and_then(|o| o.as_ref())
                .filter(|slot| slot.owner_module == module_id)
                .map(|slot| slot.buf.as_str())
                .ok_or(VmError::TypeMismatch)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_val_to_prop(
    world: &mut World,
    module_id: ModuleId,
    entity: Entity,
    prop_id: PropId,
    val: Val,
    view: ModuleView<'_>,
    arena: &TempArena,
    scratch: &ScratchBuf,
    string_slots: &[Option<crate::runtime::DynamicStringSlot>],
    initial: Option<bool>,
) -> Result<(), VmError> {
    use mirui::ui::property::{Property, prop};
    macro_rules! binding {
        ($property:ident, $value:expr) => {{
            if let Some(initial) = initial {
                prop::$property::apply_binding(world, entity, $value, initial);
                return Ok(());
            }
        }};
    }
    macro_rules! numeric_bindings {
        ($convert:ident; $($property:ident),+) => {
            match prop_id {
                $(PropId::$property => binding!($property, val.$convert()?),)+
                _ => {}
            }
        };
    }
    numeric_bindings!(as_fixed; BorderWidth, BorderRadius, OutlineWidth, AspectRatio, TranslateX, TranslateY, ScaleX, ScaleY, RotateDeg);
    numeric_bindings!(as_dimension; Width, Height, MinWidth, MaxWidth, MinHeight, MaxHeight, Left, Right, Top, Bottom, RowGap, ColumnGap, GridRowHeight);
    match prop_id {
        PropId::BackgroundColor => binding!(
            BackgroundColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::BorderColor => binding!(
            BorderColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::OutlineColor => binding!(
            OutlineColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::TextColor => binding!(
            TextColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::ButtonNormalColor => binding!(
            ButtonNormalColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::FontSize => binding!(
            FontSize,
            mirui::ui::FontSize::pixels(val.as_u32()?.min(u32::from(u16::MAX)) as u16)
        ),
        PropId::Visible => binding!(Visible, val.as_bool()?),
        PropId::Opacity => binding!(Opacity, val.as_u32()?.min(255) as u8),
        _ => {}
    }
    let dyn_val = match prop_id {
        PropId::MirrorFade => {
            let v = match val.tag_enum() {
                Some(ValTag::U32) => val.data,
                Some(ValTag::I32) => val.as_i32()?.clamp(0, 255) as u32,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::U32(v)
        }
        PropId::Page => {
            type Route = mirui::api::DynValue<0>;
            if val.is_none() {
                mirui::ui::widgets::set_page::<Route>(world, entity, None);
                return Ok(());
            }
            let route = match val.tag_enum() {
                Some(ValTag::U32 | ValTag::Enum) => val.data,
                Some(ValTag::I32) => val.as_i32()?.max(0) as u32,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::Route(Route::from_raw(&[Val::u32(route).to_bits()]))
        }
        PropId::RenderKey => DynamicPropValue::U64(u64::from(val.as_u32()?)),
        PropId::FontSize => {
            let px = val.as_u32()?.min(u32::from(u16::MAX)) as u16;
            DynamicPropValue::FontSize(mirui::ui::FontSize::pixels(px))
        }
        PropId::Direction => {
            let dir = decode_wire(val.as_u32()?, mirui_schema::layout::FlexDirection::from_u8)?;
            DynamicPropValue::FlexDirection(dir)
        }
        PropId::Transform => DynamicPropValue::Transform(val.as_transform(view, arena)?),
        PropId::Origin => {
            if val.tag_enum() != Some(ValTag::TempArena) {
                return Err(VmError::TypeMismatch);
            }
            let Some(TempValue::Origin(origin)) = arena.get(val.aux) else {
                return Err(VmError::TypeMismatch);
            };
            DynamicPropValue::Origin(*origin)
        }
        PropId::Padding => {
            if val.tag != ValTag::TempArena as u8 {
                return Err(VmError::TypeMismatch);
            }
            let Some(TempValue::Padding(p)) = arena.get(val.aux) else {
                return Err(VmError::TypeMismatch);
            };
            DynamicPropValue::Padding(*p)
        }
        _ => match BUILTIN_PROPS[prop_id as usize].value_kind {
            PropValueKind::Str => DynamicPropValue::Str(resolve_str_val(
                module_id,
                val,
                view,
                scratch,
                string_slots,
            )?),
            PropValueKind::Bool => DynamicPropValue::Bool(val.as_bool()?),
            PropValueKind::U8 | PropValueKind::U16 | PropValueKind::U32 => {
                DynamicPropValue::U32(val.as_u32()?)
            }
            PropValueKind::Enum => {
                let raw = match val.tag_enum() {
                    Some(ValTag::Enum | ValTag::U32) => val.data,
                    Some(ValTag::I32) => val.as_i32()?.max(0) as u32,
                    _ => return Err(VmError::TypeMismatch),
                };
                DynamicPropValue::U32(raw)
            }
            PropValueKind::Fixed => DynamicPropValue::Fixed(val.as_fixed()?),
            PropValueKind::Dimension => DynamicPropValue::Dimension(val.as_dimension()?),
            PropValueKind::ThemedColor | PropValueKind::OptionalThemedColor => {
                DynamicPropValue::ThemedColor(val.as_themed_color_with(|idx| view.get_str(idx))?)
            }
            _ => return Err(VmError::InvalidProp(prop_id)),
        },
    };
    apply_prop(world, entity, prop_id, dyn_val)?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/exec/borrowed_slice_tests.rs"]
mod borrowed_slice_tests;
