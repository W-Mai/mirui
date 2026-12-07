//! Zero-allocation stack bytecode interpreter for `mirvm`.
//!
//! Every running function owns a window on the runtime's value stack, sized
//! from its header: `local_slots` locals followed by `max_stack` operands.
//! The value stack is allocated once; steady-state execution performs 0 heap
//! allocations.

use mirui::core::reactive::TransitionOverrideGuard;
use mirui::ecs::{Entity, World};
use mirui::types::{Color, Fixed, Transform};
use mirui::ui::layout::Padding;
use mirui::ui::property::schema_dispatch::{DynamicPropValue, apply_prop};
use mirui_schema::anim::AnimTransitionSpec;
use mirui_schema::ecs::{BuiltinCompId, BuiltinResId};
use mirui_schema::prop::{BUILTIN_PROPS, PropId, PropValueKind};

use mirui_schema::api::Caps;

use crate::WorldAccess;
use crate::error::{TrapCode, TrapInfo, VmError};
use crate::format::{
    DocumentOpKind, FormatPart, FunctionFlags, FunctionHeader, Inst, ModuleView, Op,
};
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
    use crate::ecs_bridge::has_component;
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
            Some(comp) => world.component_entities(crate::ecs_bridge::component_type_id(comp)),
            None => match crate::ecs_bridge::native_component(driver, natives) {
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
    /// First animation override this function entered.
    override_base: usize,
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
    results: ResultsTo,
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
    let record_base = rt.call_stack.len();
    let override_base = rt.anim_guards.len();
    let saved_reentry = rt.reentry_depth;
    let entry = Activation {
        fn_idx,
        pc: 0,
        frame: Frame::EMPTY,
        depth,
        cursor_base,
        override_base,
    };
    let result = interpret(rt, world, module_id, entry, args, ctx, fuel, record_base);
    rt.reentry_depth = saved_reentry;
    // A failure leaves the callees it unwound on the call stack.
    while rt.call_stack.len() > record_base {
        if let Some(record) = rt.call_stack.pop() {
            rt.close_string_scope(record.string_base, false, &(0..0));
        }
    }
    rt.anim_guards.truncate(override_base);
    rt.query_cursors.truncate(cursor_base);
    rt.vstack_top = saved_top;
    match result {
        Ok((count, scoped)) => {
            let base = saved_top;
            if scoped || parent_scoped {
                rt.close_string_scope(string_base, parent_scoped, &(base..base + count));
            }
            Ok((base, count))
        }
        Err(error) => {
            rt.close_string_scope(string_base, false, &(0..0));
            if let VmError::Trap(info) = &error {
                rt.last_trap = Some(TrapInfo::clone(info));
            }
            Err(error)
        }
    }
}

/// Claim `fn_idx`'s window above the value-stack top and copy its arguments
/// into the first locals.
fn enter_frame(
    rt: &mut VmRuntime,
    view: &ModuleView<'_>,
    module_id: ModuleId,
    fn_idx: u16,
    args: Args<'_>,
) -> Result<Frame, VmError> {
    let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
    view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let base = rt.vstack_top;
    let local_slots = usize::from(hdr.local_slots);
    let limit = base + local_slots + usize::from(hdr.max_stack);
    let window_end = limit.max(base + usize::from(hdr.ret_slots));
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
    rt.vstack[base..base + local_slots].fill(Val::UNIT);
    let copied = args.len().min(local_slots);
    match args {
        Args::Slice(args) => rt.vstack[base..base + copied].copy_from_slice(&args[..copied]),
        Args::Stack(start, _) => rt.vstack.copy_within(start..start + copied, base),
        Args::Env(env, args) => {
            if copied > 0 {
                rt.vstack[base] = env;
                rt.vstack[base + 1..base + copied].copy_from_slice(&args[..copied - 1]);
            }
        }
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
    override_base: usize,
}

/// The dispatch loop. Runs `entry` with `args`; a bytecode call suspends the
/// caller on `rt.call_stack` (above `record_base`) and switches to the
/// callee, a return resumes the caller. Only control flow runs in this
/// function: other instructions run in helpers, the rare ones
/// `#[inline(never)]`, so their locals stay out of this frame.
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
    let module = rt
        .get_module(module_id)
        .ok_or(VmError::ModuleNotFound)?
        .module
        .clone();
    let Some(view) = module.view() else {
        return Err(VmError::ModuleNotFound);
    };
    let mut act = Activation {
        frame: enter_frame(rt, &view, module_id, entry.fn_idx, args)?,
        ..entry
    };
    let preparing_installer = rt.pending_install.is_some();
    let restricted = !world.is_write();
    loop {
        let Activation {
            fn_idx,
            mut pc,
            mut frame,
            depth,
            cursor_base,
            override_base,
        } = act;
        rt.reentry_depth = depth + 1;
        let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
        let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
        let inst_count = code.len() / 4;
        let scoped = hdr.flags.contains(FunctionFlags::SCOPED_STRINGS);
        let base = frame.base;
        let at = At {
            module_id,
            fn_idx,
            view: &view,
            hdr,
            code,
            ctx,
            depth,
            scoped,
            cursor_base,
            override_base,
        };
        macro_rules! pop {
            () => {
                frame.pop(&rt.vstack)
            };
        }
        macro_rules! trap {
            ($code:expr) => {
                return Err(trap_error(
                    module_id.0,
                    fn_idx,
                    (pc - 1) as u16,
                    $code,
                    None,
                ))
            };
        }

        let exit = loop {
            if pc >= inst_count {
                // Falling off the end returns the top `ret_slots` operands,
                // or `Unit`s when fewer are left.
                let count = usize::from(hdr.ret_slots);
                if frame.sp - frame.stack_base >= count {
                    rt.vstack.copy_within(frame.sp - count..frame.sp, base);
                } else {
                    rt.vstack[base..base + count].fill(Val::UNIT);
                }
                break Exit::Return(count);
            }
            if *fuel == 0 {
                return Err(VmError::OutOfFuel);
            }
            *fuel -= 1;

            let off = pc * 4;
            let inst = Inst::from_bytes([code[off], code[off + 1], code[off + 2], code[off + 3]])
                .ok_or(VmError::TypeMismatch)?;
            pc += 1;

            // Installer preparation can stage registrations and read application state.
            // Reject effects that could escape the staging buffer, including from callees.
            let writes_document =
                inst.op == Op::DocumentOp && inst.aux >= DocumentOpKind::SetText as u8;
            if preparing_installer
                && (writes_document
                    || matches!(
                        inst.op,
                        Op::CallImport
                            | Op::HostModelCallMethod
                            | Op::ModelStoreField
                            | Op::ModelCommit
                            | Op::ApplyProp
                            | Op::ApplyTextScratch
                            | Op::MountBlueprint
                            | Op::SignalNew
                            | Op::SignalSet
                            | Op::StrNew
                            | Op::StrAssign
                            | Op::StrPush
                            | Op::StrClear
                            | Op::LocalCompStoreField
                            | Op::BuiltinCompStoreField
                            | Op::MotionFromTransition
                            | Op::MotionSetMode
                            | Op::MotionAdvance
                            | Op::MotionRetire
                    ))
            {
                return Err(VmError::PermissionDenied);
            }
            if restricted {
                world.permits(crate::format::op_access(inst))?;
            }

            if !rt.string_scope.is_empty() && moves_operands(inst.op) {
                let (pops, _) = crate::format::op_stack_effect(inst, view, hdr);
                let first = frame
                    .sp
                    .saturating_sub(usize::from(pops))
                    .max(frame.stack_base);
                for idx in first..frame.sp {
                    note_string_moved(rt, rt.vstack[idx]);
                }
            }

            let step = match inst.op {
                Op::Nop | Op::QueryWith | Op::QueryWithout => Ok(()),
                Op::Jump => {
                    pc = usize::from(inst.imm);
                    Ok(())
                }
                Op::JumpIfFalse => {
                    if !pop!()?.as_bool()? {
                        pc = usize::from(inst.imm);
                    }
                    Ok(())
                }
                Op::JumpIfTrue => {
                    if pop!()?.as_bool()? {
                        pc = usize::from(inst.imm);
                    }
                    Ok(())
                }
                Op::Switch => {
                    let tag = pop!()?;
                    let tag = match tag.tag_enum() {
                        Some(ValTag::I32 | ValTag::U32 | ValTag::Enum) => tag.data,
                        _ => trap!(TrapCode::BadOperand),
                    };
                    let cases = u32::from(inst.imm);
                    let entry = pc + tag.min(cases) as usize;
                    let target = instruction_at(code, entry)
                        .filter(|entry| entry.op == Op::CaseTarget)
                        .ok_or(VmError::TypeMismatch)?;
                    pc = usize::from(target.imm);
                    Ok(())
                }
                Op::CaseTarget => Err(VmError::TypeMismatch),
                Op::Call => {
                    let argc = usize::from(inst.aux);
                    let start = frame.take(argc)?;
                    break Exit::Call(inst.imm, start, argc, ResultsTo::First);
                }
                Op::CallN | Op::CallIndirect => {
                    let (callee, params, dest) = if inst.op == Op::CallN {
                        let callee = view
                            .get_function(inst.imm)
                            .ok_or(VmError::FunctionNotFound)?;
                        let start = frame.take(usize::from(callee.param_slots))?;
                        (inst.imm, start, start)
                    } else {
                        let start = frame.take(usize::from(inst.aux))?;
                        let pointer = pop!()?;
                        if pointer.tag != ValTag::FnRef as u8 {
                            trap!(TrapCode::BadOperand);
                        }
                        let callee = pointer.data as u16;
                        let matches = view.get_function(callee).is_some_and(|hdr| {
                            hdr.param_slots == u16::from(inst.aux) && hdr.ret_slots == inst.imm
                        });
                        if !matches {
                            trap!(TrapCode::BadOperand);
                        }
                        (callee, start, frame.sp)
                    };
                    let param_slots = view
                        .get_function(callee)
                        .map_or(0, |hdr| usize::from(hdr.param_slots));
                    break Exit::Call(callee, params, param_slots, ResultsTo::Slots(dest));
                }
                Op::Return => {
                    let count = usize::from(hdr.ret_slots);
                    rt.vstack[base..base + count].fill(Val::UNIT);
                    break Exit::Return(count);
                }
                Op::ReturnVal => {
                    let value = pop!()?;
                    rt.vstack[base] = value;
                    break Exit::Return(1);
                }
                Op::Ret => {
                    let count = usize::from(hdr.ret_slots);
                    let start = frame.take(count)?;
                    rt.vstack.copy_within(start..start + count, base);
                    break Exit::Return(count);
                }
                Op::PushConst
                | Op::PushUnit
                | Op::PushTrue
                | Op::PushFalse
                | Op::PushSmallI32
                | Op::Pop
                | Op::Dup
                | Op::LoadLocal
                | Op::StoreLocal
                | Op::EcsMissing
                | Op::ReadSelfEntity
                | Op::Swap
                | Op::LoadSlots
                | Op::StoreSlots
                | Op::LocalRef
                | Op::ConstLoad
                | Op::ConstRef
                | Op::DupSlots
                | Op::PopSlots
                | Op::PushFn
                | Op::LoadLayoutValue
                | Op::LoadEventField
                | Op::LoadEventSlot
                | Op::LoadComposeArg
                | Op::PushNone => exec_stack(rt, &at, &mut frame, inst, pc),
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Mod
                | Op::Neg
                | Op::BitAnd
                | Op::BitOr
                | Op::BitXor
                | Op::Shl
                | Op::Shr
                | Op::Arith
                | Op::Cmp
                | Op::Unary
                | Op::Cast
                | Op::I32ToU32
                | Op::U32ToI32
                | Op::SaturatingAdd
                | Op::SaturatingSub
                | Op::BitNot => exec_integer(rt, &at, &mut frame, inst, pc),
                Op::FixedAdd
                | Op::FixedSub
                | Op::FixedMul
                | Op::FixedDiv
                | Op::FixedFromInt
                | Op::FixedToInt
                | Op::Eq
                | Op::Ne
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                | Op::Not => exec_fixed_cmp(rt, &mut frame, inst),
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
                | Op::SignalGet
                | Op::WrapErr
                | Op::IsOk
                | Op::IsErr
                | Op::UnwrapErr
                | Op::MakeEnumPayload
                | Op::EnumDiscriminant
                | Op::EnumUnwrapPayload => exec_data(rt, world, &at, &mut frame, inst, fuel, pc),
                Op::ReadAnimatedSignal => op_read_animated_signal(rt, world, &at, &mut frame, inst),
                Op::MakeOrigin => op_make_origin(rt, &mut frame),
                Op::MakeTransition => op_make_transition(rt, &mut frame, inst),
                Op::PushAnimOverride => op_push_anim_override(rt, &at, &mut frame, inst),
                Op::PopAnimOverride => op_pop_anim_override(rt, &at),
                Op::QueryTest => op_query_test(rt, world, &at, &mut frame, inst),
                Op::HasComponent => op_has_component(rt, world, &at, &mut frame, inst),
                Op::BuiltinCompLoadField | Op::BuiltinCompStoreField => {
                    op_builtin_comp_field(rt, world, &at, &mut frame, inst)
                }
                Op::SetupNewStyleSheet | Op::SetupAddStyleClass | Op::SetupInstallStyleSheet => {
                    op_setup_style_sheet(rt, &at, &mut frame, inst)
                }
                Op::SetupAddSystem | Op::SetupAddTimer => {
                    op_setup_registration(rt, world, &at, &mut frame, inst)
                }
                Op::ReadModelBinding => op_read_model_binding(rt, &at, &mut frame, inst),
                Op::MotionFromTransition => op_motion_from_transition(rt, &at, &mut frame, inst),
                Op::MotionSetMode => op_motion_set_mode(rt, &at, &mut frame, inst),
                Op::MotionAdvance => op_motion_advance(rt, &at, &mut frame),
                Op::MotionRetire => op_motion_retire(rt, world, &at, &mut frame, inst),
                Op::ReadBuiltinRes => op_read_builtin_res(rt, world, &mut frame, inst),
                Op::CmdInsertEnchant
                | Op::CmdInsertLocalComp
                | Op::CmdRemoveComp
                | Op::CmdDespawn => op_stage_command(rt, world, &at, &mut frame, inst),
                Op::CmdEmit => op_emit_module_event(rt, &at, &mut frame, inst),
                Op::LocalCompStoreField | Op::LocalCompLoadField => {
                    op_local_comp_field(rt, world, &at, &mut frame, inst)
                }
                Op::CallImport => op_call_import(rt, world, &at, &mut frame, inst),
                Op::ModelRef => op_model_ref(rt, &at, &mut frame, inst, pc),
                Op::VecNew => op_vec_new(rt, &at, &mut frame, inst, pc),
                Op::VecPush | Op::VecInsert => op_vec_push_insert(rt, &at, &mut frame, inst, pc),
                Op::VecPop => op_vec_pop(rt, &at, &mut frame, inst, pc),
                Op::VecRemove => op_vec_remove(rt, &at, &mut frame, inst, pc),
                Op::VecData => op_vec_data(rt, &at, &mut frame, pc),
                Op::VecClear => op_vec_clear(rt, &at, &mut frame, pc),
                Op::Drop => op_drop(rt, &at, &mut frame, inst),
                Op::NativeCall => op_native_call(rt, world, &at, &mut frame, inst, fuel, pc),
                Op::Trap => op_trap(rt, &at, &mut frame, inst, pc),
                Op::ModelLoadFieldUntracked => {
                    op_model_load_field_untracked(rt, &at, &mut frame, inst)
                }
                Op::ModelStoreField => op_model_store_field(rt, &at, &mut frame, inst),
                // Marks a mutating method; its call runs the update.
                Op::ModelCommit => Ok(()),
                Op::HostModelGetField => op_host_model_get_field(rt, world, &at, &mut frame, inst),
                Op::HostModelCallMethod => {
                    op_host_model_call_method(rt, world, &at, &mut frame, inst)
                }
                Op::MakeColorRgba => op_make_color_rgba(rt, &mut frame),
                Op::MakeTransform3D => op_make_transform3d(rt, &mut frame, inst),
                Op::ComposeTransform3D => op_compose_transform3d(rt, &at, &mut frame),
                Op::MakeTransformTranslate => op_make_transform_translate(rt, &mut frame),
                Op::MakeTransformRotate => op_make_transform_rotate(rt, &mut frame),
                Op::MakeTransformSkew => op_make_transform_skew(rt, &mut frame),
                Op::ComposeTransform => op_compose_transform(rt, &at, &mut frame),
                Op::MakeTransformScale => op_make_transform_scale(rt, &mut frame),
                Op::FixedMath => op_fixed_math(rt, &mut frame, inst),
                Op::CanvasDraw => op_canvas_draw(rt, world, &at, &mut frame, inst),
                Op::DocumentOp => op_document_op(rt, world, &at, &mut frame, inst),
                Op::ThemeOp => op_theme_op(rt, world, &at, &mut frame, inst),
                Op::MakePaddingAll => op_make_padding_all(rt, &mut frame),
                Op::MakePaddingHv => op_make_padding_hv(rt, &mut frame),
                Op::MakeDimensionPx => op_make_dimension_px(rt, &mut frame),
                Op::FormatToScratch => op_format_to_scratch(rt, &at, &mut frame, inst),
                Op::ApplyProp => op_apply_prop(rt, world, &at, &mut frame, inst),
                Op::ApplyTextScratch => op_apply_text_scratch(rt, world, &at, &mut frame),
                Op::MountBlueprint => op_mount_blueprint(rt, world, &at, &mut frame, inst, fuel),
                Op::SignalNew => op_signal_new(rt, &at, &mut frame),
                Op::SignalSet => op_signal_set(rt, &at, &mut frame, inst),
                Op::StrNew => op_str_new(rt, &at, &mut frame, pc),
                Op::StrAssign => op_str_assign(rt, &at, &mut frame, pc),
                Op::StrPush => op_str_push(rt, &at, &mut frame, pc),
                Op::StrClear => op_str_clear(rt, &at, &mut frame),
                Op::StrLen => op_str_len(rt, &at, &mut frame),
                Op::StrEq => op_str_eq(rt, &at, &mut frame),
            };
            step?;
        };

        match exit {
            Exit::Call(callee, start, argc, results) => {
                if depth + 1 >= usize::from(rt.vm_limits.max_call_depth) {
                    return Err(VmError::CallDepthExceeded);
                }
                let call = Call {
                    module_id,
                    fn_idx: callee,
                    args: Args::Stack(start, argc),
                    ctx,
                    depth: depth + 1,
                    parent_scoped: scoped,
                };
                if let Some(update) = opening_update(rt, &call)? {
                    // The update encloses the whole method, so it runs to its
                    // return here, before the caller continues.
                    let trap_at = (fn_idx, pc.saturating_sub(1) as u16);
                    let (from, count) = call_in_update(rt, world, call, fuel, update, trap_at)?;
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
                        override_base,
                    };
                    continue;
                }
                let string_base = rt.string_scope.len();
                let callee_cursor_base = rt.query_cursors.len();
                let callee_override_base = rt.anim_guards.len();
                let callee_frame =
                    enter_frame(rt, &view, module_id, callee, Args::Stack(start, argc))?;
                rt.call_stack.push(CallRecord {
                    caller: Activation {
                        fn_idx,
                        pc,
                        frame,
                        depth,
                        cursor_base,
                        override_base,
                    },
                    caller_scoped: scoped,
                    string_base,
                    results,
                });
                act = Activation {
                    fn_idx: callee,
                    pc: 0,
                    frame: callee_frame,
                    depth: depth + 1,
                    cursor_base: callee_cursor_base,
                    override_base: callee_override_base,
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
                rt.query_cursors.truncate(cursor_base);
                rt.anim_guards.truncate(override_base);
                rt.vstack_top = base;
                if scoped || record.caller_scoped {
                    rt.close_string_scope(
                        record.string_base,
                        record.caller_scoped,
                        &(base..base + count),
                    );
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
                        rt.vstack.copy_within(base..base + count, dest);
                    }
                }
            }
        }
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
        Op::EcsMissing => return Err(VmError::InvalidEntity),
        Op::ReadSelfEntity => push!(ctx.self_entity.map_or(Val::NONE, Val::from_entity))?,
        Op::Swap => {
            let top = pop!()?;
            let next = pop!()?;
            push!(top)?;
            push!(next)?;
        }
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

/// Integer arithmetic and the typed numeric instructions.
fn exec_integer(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
    pc: usize,
) -> Result<(), VmError> {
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
        Op::Add => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()?.wrapping_add(b.as_i32()?)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data.wrapping_add(b.data)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Sub => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()?.wrapping_sub(b.as_i32()?)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data.wrapping_sub(b.data)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Mul => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()?.wrapping_mul(b.as_i32()?)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data.wrapping_mul(b.data)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Div => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    let bv = b.as_i32()?;
                    if bv == 0 {
                        return Err(VmError::DivisionByZero);
                    }
                    push!(Val::i32(a.as_i32()?.wrapping_div(bv)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    if b.data == 0 {
                        return Err(VmError::DivisionByZero);
                    }
                    push!(Val::u32(a.data / b.data))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Mod => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    let bv = b.as_i32()?;
                    if bv == 0 {
                        return Err(VmError::DivisionByZero);
                    }
                    push!(Val::i32(a.as_i32()?.wrapping_rem(bv)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    if b.data == 0 {
                        return Err(VmError::DivisionByZero);
                    }
                    push!(Val::u32(a.data % b.data))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Neg => {
            let v = pop!()?;
            match v.tag_enum() {
                Some(ValTag::I32) => push!(Val::i32(v.as_i32()?.wrapping_neg()))?,
                Some(ValTag::Fixed) => {
                    let bits = v.as_fixed()?.to_bits().wrapping_neg();
                    push!(Val::fixed(Fixed::from_bits(bits)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::BitAnd => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()? & b.as_i32()?))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data & b.data))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::BitOr => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()? | b.as_i32()?))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data | b.data))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::BitXor => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()? ^ b.as_i32()?))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data ^ b.data))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Shl => {
            let b = pop!()?;
            let a = pop!()?;
            let shift = match b.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => b.data,
                _ => return Err(VmError::TypeMismatch),
            };
            match a.tag_enum() {
                Some(ValTag::I32) => push!(Val::i32(a.as_i32()?.wrapping_shl(shift)))?,
                Some(ValTag::U32) => push!(Val::u32(a.data.wrapping_shl(shift)))?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Shr => {
            let b = pop!()?;
            let a = pop!()?;
            let shift = match b.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => b.data,
                _ => return Err(VmError::TypeMismatch),
            };
            match a.tag_enum() {
                Some(ValTag::I32) => push!(Val::i32(a.as_i32()?.wrapping_shr(shift)))?,
                Some(ValTag::U32) => push!(Val::u32(a.data.wrapping_shr(shift)))?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::Arith | Op::Cmp | Op::Unary | Op::Cast => {
            if let Err(fault) = exec_numeric(&mut rt.vstack, frame, inst) {
                match fault {
                    NumericError::Fault(NumFault::DivideByZero) => {
                        trap!(TrapCode::DivideByZero)
                    }
                    NumericError::Fault(NumFault::Overflow) => trap!(TrapCode::Overflow),
                    NumericError::Fault(NumFault::Type) => trap!(TrapCode::BadOperand),
                    NumericError::Vm(error) => return Err(error),
                }
            }
        }
        Op::I32ToU32 => {
            let v = pop!()?;
            match v.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => push!(Val::u32(v.data))?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::U32ToI32 => {
            let v = pop!()?;
            match v.tag_enum() {
                Some(ValTag::I32 | ValTag::U32) => push!(Val::i32(v.data as i32))?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::SaturatingAdd => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()?.saturating_add(b.as_i32()?)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data.saturating_add(b.data)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::SaturatingSub => {
            let b = pop!()?;
            let a = pop!()?;
            match (a.tag_enum(), b.tag_enum()) {
                (Some(ValTag::I32), Some(ValTag::I32)) => {
                    push!(Val::i32(a.as_i32()?.saturating_sub(b.as_i32()?)))?;
                }
                (Some(ValTag::U32), Some(ValTag::U32)) => {
                    push!(Val::u32(a.data.saturating_sub(b.data)))?;
                }
                _ => return Err(VmError::TypeMismatch),
            }
        }
        Op::BitNot => {
            let v = pop!()?;
            match v.tag_enum() {
                Some(ValTag::I32) => push!(Val::i32(!v.as_i32()?))?,
                Some(ValTag::U32) => push!(Val::u32(!v.data))?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        _ => return Err(VmError::TypeMismatch),
    }
    Ok(())
}

/// Fixed-point arithmetic and comparisons.
fn exec_fixed_cmp(rt: &mut VmRuntime, frame: &mut Frame, inst: Inst) -> Result<(), VmError> {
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
    match inst.op {
        Op::FixedAdd => {
            let b = pop!()?.as_fixed()?;
            let a = pop!()?.as_fixed()?;
            push!(Val::fixed(Fixed::from_bits(
                a.to_bits().wrapping_add(b.to_bits()),
            )))?;
        }
        Op::FixedSub => {
            let b = pop!()?.as_fixed()?;
            let a = pop!()?.as_fixed()?;
            push!(Val::fixed(Fixed::from_bits(
                a.to_bits().wrapping_sub(b.to_bits()),
            )))?;
        }
        Op::FixedMul => {
            let b = pop!()?.as_fixed()?;
            let a = pop!()?.as_fixed()?;
            push!(Val::fixed(a * b))?;
        }
        Op::FixedDiv => {
            let b = pop!()?.as_fixed()?;
            if b == Fixed::ZERO {
                return Err(VmError::DivisionByZero);
            }
            let a = pop!()?.as_fixed()?;
            push!(Val::fixed(a / b))?;
        }
        Op::FixedFromInt => {
            let a = pop!()?.as_i32()?;
            push!(Val::fixed(Fixed::from_int(a)))?;
        }
        Op::FixedToInt => {
            let a = pop!()?.as_fixed()?;
            push!(Val::i32(a.to_int()))?;
        }
        Op::Eq => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(a == b))?;
        }
        Op::Ne => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(a != b))?;
        }
        Op::Lt => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(cmp_vals(a, b)? < 0))?;
        }
        Op::Le => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(cmp_vals(a, b)? <= 0))?;
        }
        Op::Gt => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(cmp_vals(a, b)? > 0))?;
        }
        Op::Ge => {
            let b = pop!()?;
            let a = pop!()?;
            push!(Val::bool(cmp_vals(a, b)? >= 0))?;
        }
        Op::Not => {
            let a = pop!()?.as_bool()?;
            push!(Val::bool(!a))?;
        }
        _ => return Err(VmError::TypeMismatch),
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
            let natives = crate::ecs_bridge::module_natives(&rt.component_types, module_id);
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
        Op::SignalGet => {
            let sig_val = pop!()?;
            let slot_id = sig_val.as_signal_slot()?;
            let val = rt.signal_get(module_id, slot_id, inst.aux == 0)?;
            push!(val)?;
        }
        Op::WrapErr => {
            let payload = pop!()?;
            push!(Val::wrap_err(payload))?;
        }
        Op::IsOk => {
            let val = pop!()?;
            push!(Val::bool(val.is_ok()))?;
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
    if let Some(kind) = crate::format::AnimatedKind::from_u16(inst.imm) {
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
        return Ok(());
    }
    let val =
        crate::runtime::read_animated_signal(world.get()?, module_id, &ctx.compose_args, inst.aux)?;
    push!(val)?;
    Ok(())
}

#[inline(never)]
fn op_make_origin(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let y = pop!()?.as_fixed()?;
    let x = pop!()?.as_fixed()?;
    push!(
        rt.arena
            .alloc_origin(mirui::ui::widgets::TransformOrigin { x, y })?,
    )?;
    Ok(())
}

#[inline(never)]
fn op_make_transition(rt: &mut VmRuntime, frame: &mut Frame, inst: Inst) -> Result<(), VmError> {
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
    let param_raw = if inst.aux == AnimTransitionSpec::SPRING {
        pop!()?.as_fixed()?.to_bits()
    } else {
        0
    };
    let duration_ms = u16::try_from(pop!()?.as_u32()?).map_err(|_| VmError::TypeMismatch)?;
    push!(Val::transition(AnimTransitionSpec {
        kind_or_ease: inst.aux,
        pad: 0,
        duration_ms,
        param_raw,
    }))?;
    Ok(())
}

#[inline(never)]
fn op_push_anim_override(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let transition = if inst.aux == 0 {
        None
    } else {
        Some(frame.pop(&rt.vstack)?.as_transition()?)
    };
    if rt.anim_guards.len() - at.override_base
        >= usize::from(crate::format::MAX_ANIM_OVERRIDE_DEPTH)
    {
        return Err(VmError::StackOverflow);
    }
    let guard = TransitionOverrideGuard::enter_vm(transition).ok_or(VmError::StackOverflow)?;
    rt.anim_guards.push(guard);
    Ok(())
}

#[inline(never)]
fn op_pop_anim_override(rt: &mut VmRuntime, at: &At<'_>) -> Result<(), VmError> {
    if rt.anim_guards.len() <= at.override_base {
        return Err(VmError::StackUnderflow);
    }
    drop(rt.anim_guards.pop());
    Ok(())
}

#[inline(never)]
fn op_query_test(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let code = at.code;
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
    let matches = decode_entity_with_ctx(value, ctx).is_ok_and(|entity| {
        world.record_query_entity(entity);
        let Ok(world) = world.get() else {
            return false;
        };
        let natives = crate::ecs_bridge::module_natives(&rt.component_types, module_id);
        query_matches(
            world,
            module_id,
            natives,
            code,
            usize::from(inst.imm),
            entity,
        )
    });
    let _ = world.get()?;
    push!(Val::bool(matches))?;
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
        let natives = crate::ecs_bridge::module_natives(&rt.component_types, module_id);
        crate::ecs_bridge::has_component(world, module_id, entity, inst.imm, natives)
    });
    let _ = world.get()?;
    push!(Val::bool(has))?;
    Ok(())
}

#[inline(never)]
fn op_builtin_comp_field(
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
    use crate::ecs_bridge::{in_query_scope, load_field, store_field};
    let id = BuiltinCompId::from_wire(inst.imm).ok_or(VmError::TypeMismatch)?;
    if inst.op == Op::BuiltinCompStoreField {
        let value = pop!()?;
        let entity = decode_entity_with_ctx(pop!()?, ctx)?;
        if !crate::runtime::is_entity_owned_by_module(world.get()?, entity, module_id) {
            return Err(VmError::PermissionDenied);
        }
        store_field(
            rt,
            world.write()?,
            module_id,
            entity,
            view,
            id,
            inst.aux,
            value,
        )?;
    } else {
        let entity = decode_entity_with_ctx(pop!()?, ctx)?;
        world.record_query_entity(entity);
        if !in_query_scope(world.get()?, module_id, entity) {
            return Err(VmError::PermissionDenied);
        }
        push!(load_field(rt, world.get()?, entity, view, id, inst.aux)?)?;
    }
    Ok(())
}

#[inline(never)]
fn op_setup_style_sheet(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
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
    if inst.op == Op::SetupInstallStyleSheet && inst.aux == 1 {
        // A `StyleSheet` built by native calls: moved out of its handle,
        // which nothing else may share.
        let handle = pop!()?;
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
        return Ok(());
    }
    let pending = rt
        .pending_install
        .as_mut()
        .ok_or(VmError::PermissionDenied)?;
    match inst.op {
        Op::SetupNewStyleSheet => push!(pending.new_style_sheet()?)?,
        Op::SetupAddStyleClass => {
            let sheet = pop!()?;
            pending.add_style_class(sheet, view, inst.imm)?;
            push!(sheet)?;
        }
        Op::SetupInstallStyleSheet => pending.install_style_sheet(pop!()?)?,
        _ => unreachable!(),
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
    let value = if inst.aux == 0 {
        let slot = rt
            .module_model_slots(module_id)
            .and_then(|slots| slots.get(usize::from(inst.imm)))
            .ok_or(VmError::ModelSlotNotFound)?;
        Val::handle(HandleKind::ModelSlot, slot.0)
    } else {
        Val::handle(HandleKind::HostModel, u32::from(inst.imm))
    };
    push!(value)?;
    Ok(())
}

#[inline(never)]
fn op_motion_from_transition(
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
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    use mirui::anim::{Motion, PlayMode, Spring, Transition, Tween};
    let config = if inst.aux == 0 {
        None
    } else {
        Some(pop!()?.as_transition()?)
    };
    let to = pop!()?.as_fixed()?;
    let from = pop!()?.as_fixed()?;
    let transition = match config {
        Some(transition) => transition,
        None => pop!()?.as_transition()?,
    };
    let motion = match (inst.aux, transition) {
        (0, transition) => transition.motion(from, to),
        (operand, Transition::Tween(config)) => {
            let mode = mirui_schema::anim::PlayMode::from_operand(operand)
                .map(PlayMode::from)
                .ok_or(VmError::TypeMismatch)?;
            Motion::from(Tween::new(from, to, config.duration_ms, config.ease, mode))
        }
        (1, Transition::Spring(config)) => Spring::preset(from, to, config).into(),
        _ => return Err(VmError::TypeMismatch),
    };
    push!(rt.motions.allocate(module_id, motion)?)?;
    Ok(())
}

#[inline(never)]
fn op_motion_set_mode(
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
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    use mirui::anim::Motion;
    let handle = pop!()?;
    let motion = rt.motions.get_mut(module_id, handle)?;
    use mirui_schema::anim::PlayMode;
    match (motion, PlayMode::from_operand(inst.aux)) {
        (Motion::Tween(tween), Some(PlayMode::Loop)) => *tween = tween.looping(),
        (Motion::Tween(tween), Some(PlayMode::PingPong)) => *tween = tween.ping_pong(),
        // A spring has one repeating form, carried by the first operand.
        (Motion::Spring(spring), Some(PlayMode::Once)) => *spring = spring.repeat(),
        _ => return Err(VmError::TypeMismatch),
    }
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_motion_advance(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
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
    let dt = pop!()?;
    let dt = if dt.is_none() {
        16
    } else {
        u16::try_from(dt.as_u32()?).map_err(|_| VmError::TypeMismatch)?
    };
    let handle = pop!()?;
    let motion = rt.motions.get_mut(module_id, handle)?;
    motion.tick(dt);
    push!(Val::fixed(motion.value()))?;
    push!(Val::bool(motion.is_done()))?;
    Ok(())
}

#[inline(never)]
fn op_motion_retire(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let ctx = *at.ctx;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let entity = decode_entity_with_ctx(pop!()?, ctx)?;
    rt.stage_command(
        world.get()?,
        module_id,
        entity,
        crate::runtime::DeferredKind::RemoveLocal(inst.imm),
        &[],
    )?;
    Ok(())
}

#[inline(never)]
fn op_read_builtin_res(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    let id = BuiltinResId::from_u16(inst.imm).ok_or(VmError::TypeMismatch)?;
    push!(crate::ecs_bridge::read_resource(
        world.get()?,
        id,
        inst.aux
    )?)?;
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
        Op::CmdInsertEnchant => (DeferredKind::InsertEnchant(inst.imm), usize::from(inst.aux)),
        Op::CmdInsertLocalComp => (DeferredKind::InsertLocal(inst.imm), usize::from(inst.aux)),
        Op::CmdRemoveComp if inst.aux == 0 => (DeferredKind::RemoveLocal(inst.imm), 0),
        Op::CmdRemoveComp => (DeferredKind::RemoveEnchant(inst.imm), 0),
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
    if let Some(mut value) = value {
        let schema = view
            .get_component(inst.imm)
            .and_then(|schema| schema.get_field(inst.aux))
            .ok_or(VmError::TypeMismatch)?;
        if !schema.accepts(value) {
            return Err(VmError::TypeMismatch);
        }
        let field = local_component_mut(world.write()?, entity, module_id, inst.imm)
            .and_then(|instance| instance.fields.as_mut_slice().get_mut(field_idx))
            .ok_or(VmError::TypeMismatch)?;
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
        if value.motion_slot().is_some() {
            rt.motions.claim(module_id, value)?;
            rt.motions.release(module_id, *field);
        } else if schema.ty_tag == ValTag::Handle as u8 {
            return Err(VmError::TypeMismatch);
        }
        *field = value;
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
fn op_call_import(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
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
    let argc = usize::from(inst.aux);
    let mut call_args = [Val::UNIT; 8];
    if argc > call_args.len() {
        return Err(VmError::StackOverflow);
    }
    for i in (0..argc).rev() {
        call_args[i] = pop!()?;
    }
    let import = view
        .get_import(inst.imm)
        .ok_or(VmError::ImportNotLinked { index: inst.imm })?;
    let name = view
        .get_str(import.name_str_idx)
        .ok_or(VmError::ImportNotLinked { index: inst.imm })?;
    let res = rt
        .registry
        .find_host_fn(name)
        .ok_or(VmError::ImportNotLinked { index: inst.imm })?
        .call(world.write()?, &call_args[..argc])?;
    push!(res)?;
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
    let Some(thunk) = rt.native_thunk(module_id, inst.imm) else {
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
        mirui::__macro_support::with_world_scope(w, || thunk(&mut cx, args, out))
    } else {
        let mut cx = NativeCx::with_access(world.reborrow(), granted).with_vm(&mut bridge);
        if let Some(entity) = at.ctx.self_entity {
            cx = cx.with_entity(entity);
        }
        if let Some(event) = event {
            cx = cx.with_event(event);
        }
        thunk(&mut cx, args, out)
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
fn op_model_store_field(
    rt: &mut VmRuntime,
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
        } else {
            rt.get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?
                .mark_dirty(inst.imm)?;
        }
    } else if val.tag == ValTag::ScratchStr as u8 {
        let new_slot = alloc_string_from(rt, module_id, view, val)?;
        rt.get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?
            .store(inst.imm, Val::string_slot(new_slot))?;
    } else {
        rt.get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?
            .store(inst.imm, val)?;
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
fn op_host_model_get_field(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let view = *at.view;
    macro_rules! push {
        ($val:expr $(,)?) => {{
            let val: Val = $val;
            frame.push(&mut rt.vstack, val)
        }};
    }
    let imp_idx = u16::from(inst.aux);
    let import = view
        .get_import(imp_idx)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
    let name = view
        .get_str(import.name_str_idx)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
    let val = rt
        .registry
        .find_host_model(name)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?
        .get_field(world.get()?, inst.imm)?;
    push!(val)?;
    Ok(())
}

#[inline(never)]
fn op_host_model_call_method(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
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
    let imp_idx = u16::from(inst.aux & 0x1f);
    let argc = usize::from(inst.aux >> 5);
    let mut call_args = [Val::UNIT; 8];
    if argc > call_args.len() {
        return Err(VmError::StackOverflow);
    }
    for i in (0..argc).rev() {
        call_args[i] = pop!()?;
    }
    let import = view
        .get_import(imp_idx)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
    let name = view
        .get_str(import.name_str_idx)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
    let val = rt
        .registry
        .find_host_model(name)
        .ok_or(VmError::ImportNotLinked { index: imp_idx })?
        .call_method(world.write()?, inst.imm, &call_args[..argc])?;
    push!(val)?;
    Ok(())
}

#[inline(never)]
fn op_make_color_rgba(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let a = pop!()?.as_i32()?.clamp(0, 255) as u8;
    let b = pop!()?.as_i32()?.clamp(0, 255) as u8;
    let g = pop!()?.as_i32()?.clamp(0, 255) as u8;
    let r = pop!()?.as_i32()?.clamp(0, 255) as u8;
    push!(Val::color(Color::rgba(r, g, b, a)))?;
    Ok(())
}

#[inline(never)]
fn op_make_transform3d(rt: &mut VmRuntime, frame: &mut Frame, inst: Inst) -> Result<(), VmError> {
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
    let kind =
        crate::val::Transform3DConstructor::from_u8(inst.aux).ok_or(VmError::TypeMismatch)?;
    let b = if kind.arity() == 2 {
        pop!()?.as_fixed()?
    } else {
        Fixed::ZERO
    };
    let a = pop!()?.as_fixed()?;
    push!(rt.arena.alloc_transform_3d(kind.apply(a, b))?)?;
    Ok(())
}

#[inline(never)]
fn op_compose_transform3d(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
) -> Result<(), VmError> {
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
    let b = pop!()?.as_transform_3d(view, &rt.arena)?;
    let a = pop!()?.as_transform_3d(view, &rt.arena)?;
    push!(rt.arena.alloc_transform_3d(a.compose(&b))?)?;
    Ok(())
}

#[inline(never)]
fn op_make_transform_translate(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let ty = pop!()?.as_fixed()?;
    let tx = pop!()?.as_fixed()?;
    let handle = rt.arena.alloc_transform(Transform::translate(tx, ty))?;
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_make_transform_rotate(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let angle = pop!()?.as_fixed()?;
    push!(rt.arena.alloc_transform(Transform::rotate_deg(angle))?)?;
    Ok(())
}

#[inline(never)]
fn op_make_transform_skew(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let y = pop!()?.as_fixed()?;
    let x = pop!()?.as_fixed()?;
    if Fixed::cos_deg(x) == Fixed::ZERO || Fixed::cos_deg(y) == Fixed::ZERO {
        return Err(VmError::DivisionByZero);
    }
    push!(rt.arena.alloc_transform(Transform::skew_deg(x, y))?)?;
    Ok(())
}

#[inline(never)]
fn op_compose_transform(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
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
    let b = pop!()?.as_transform(view, &rt.arena)?;
    let a = pop!()?.as_transform(view, &rt.arena)?;
    push!(rt.arena.alloc_transform(a.compose(&b))?)?;
    Ok(())
}

#[inline(never)]
fn op_make_transform_scale(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let sy = pop!()?.as_fixed()?;
    let sx = pop!()?.as_fixed()?;
    let handle = rt.arena.alloc_transform(Transform::scale(sx, sy))?;
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_fixed_math(rt: &mut VmRuntime, frame: &mut Frame, inst: Inst) -> Result<(), VmError> {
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
    let raw = pop!()?;
    let frac_mask = Fixed::ONE.to_bits() - 1;
    let out = match inst.aux {
        0 => Val::fixed(Fixed::sin_deg(raw.as_fixed()?)),
        1 => Val::fixed(Fixed::cos_deg(raw.as_fixed()?)),
        2 => Val::fixed(raw.as_fixed()?.floor()),
        3 => {
            let bits = raw.as_fixed()?.to_bits();
            Val::fixed(Fixed::from_bits(
                bits.saturating_add(frac_mask) & !frac_mask,
            ))
        }
        4 => {
            let bits = raw.as_fixed()?.to_bits();
            Val::fixed(Fixed::from_bits(
                bits.saturating_add(Fixed::ONE.to_bits() >> 1) & !frac_mask,
            ))
        }
        5 => Val::fixed(raw.as_fixed()?.sqrt()),
        6 => Val::fixed(Fixed::from_bits(raw.as_fixed()?.to_bits().saturating_abs())),
        7 => Val::fixed(Fixed::from_bits(raw.as_i32()?)),
        8 => Val::i32(raw.as_fixed()?.to_bits()),
        _ => return Err(VmError::TypeMismatch),
    };
    push!(out)?;
    Ok(())
}

#[inline(never)]
fn op_canvas_draw(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let resolve_color = |val: Val| -> Result<mirui::ui::ThemedColor, VmError> {
        val.as_themed_color_with(|idx| view.get_str(idx))
    };
    let (entity, op_opt) = match inst.aux {
        0 => {
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (entity, None)
        }
        1 => {
            let color = resolve_color(pop!()?)?;
            let h = pop!()?.as_fixed()?;
            let w = pop!()?.as_fixed()?;
            let y = pop!()?.as_fixed()?;
            let x = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::FillRect {
                    x,
                    y,
                    w,
                    h,
                    radius: Fixed::ZERO,
                    color,
                }),
            )
        }
        2 => {
            let color = resolve_color(pop!()?)?;
            let radius = pop!()?.as_fixed()?;
            let h = pop!()?.as_fixed()?;
            let w = pop!()?.as_fixed()?;
            let y = pop!()?.as_fixed()?;
            let x = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::FillRect {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    color,
                }),
            )
        }
        3 => {
            let color = resolve_color(pop!()?)?;
            let width = pop!()?.as_fixed()?;
            let radius = pop!()?.as_fixed()?;
            let h = pop!()?.as_fixed()?;
            let w = pop!()?.as_fixed()?;
            let y = pop!()?.as_fixed()?;
            let x = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::StrokeRect {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    width,
                    color,
                }),
            )
        }
        4 => {
            let color = resolve_color(pop!()?)?;
            let r = pop!()?.as_fixed()?;
            let cy = pop!()?.as_fixed()?;
            let cx = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::FillCircle { cx, cy, r, color }),
            )
        }
        5 => {
            let color = resolve_color(pop!()?)?;
            let width = pop!()?.as_fixed()?;
            let r = pop!()?.as_fixed()?;
            let cy = pop!()?.as_fixed()?;
            let cx = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::StrokeCircle {
                    cx,
                    cy,
                    r,
                    width,
                    color,
                }),
            )
        }
        6 => {
            let color = resolve_color(pop!()?)?;
            let width = pop!()?.as_fixed()?;
            let y2 = pop!()?.as_fixed()?;
            let x2 = pop!()?.as_fixed()?;
            let y1 = pop!()?.as_fixed()?;
            let x1 = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    color,
                }),
            )
        }
        7 => {
            let color = resolve_color(pop!()?)?;
            let width = pop!()?.as_fixed()?;
            let end_deg = pop!()?.as_fixed()?;
            let start_deg = pop!()?.as_fixed()?;
            let r = pop!()?.as_fixed()?;
            let cy = pop!()?.as_fixed()?;
            let cx = pop!()?.as_fixed()?;
            let entity = pop!()?.as_entity().ok_or(VmError::InvalidEntity)?;
            (
                entity,
                Some(mirui::ui::widgets::CanvasOp::Arc {
                    cx,
                    cy,
                    r,
                    start_deg,
                    end_deg,
                    width,
                    color,
                }),
            )
        }
        _ => return Err(VmError::TypeMismatch),
    };
    if !crate::runtime::is_entity_owned_by_module(world.get()?, entity, module_id) {
        return Err(VmError::InvalidEntity);
    }
    const MAX_CANVAS_OPS: usize = 2048;
    let canvas = world
        .write()?
        .get_mut::<mirui::ui::widgets::Canvas>(entity)
        .ok_or(VmError::TypeMismatch)?;
    match op_opt {
        None => canvas.clear(),
        Some(op) => {
            if canvas.ops.len() >= MAX_CANVAS_OPS {
                return Err(VmError::ResourceLimitExceeded);
            }
            canvas.ops.push(op);
        }
    }
    mirui::ui::property::invalidate_for_change(
        world.write()?,
        entity,
        mirui::ui::property::PropertyChange::Visual,
    );
    Ok(())
}

#[inline(never)]
fn op_document_op(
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
    let kind = DocumentOpKind::from_u8(inst.aux).ok_or(VmError::TypeMismatch)?;
    let count = usize::from(kind.arity());
    let mut args = [Val::UNIT; 3];
    for arg in args[..count].iter_mut().rev() {
        *arg = pop!()?;
    }
    let receiver = pop!()?;
    let value = crate::document::run(
        rt,
        world.write()?,
        module_id,
        view,
        ctx,
        kind,
        receiver,
        &args[..count],
    )?;
    push!(value)?;
    Ok(())
}

#[inline(never)]
fn op_theme_op(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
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
    match inst.aux {
        0 => {
            let color_val = pop!()?;
            let themed = color_val.as_themed_color_with(|idx| view.get_str(idx))?;
            let resolved = world
                .get()?
                .resource::<mirui::ui::Theme>()
                .map_or(mirui::types::Color::rgb(255, 255, 255), |t| {
                    themed.resolve(t)
                });
            push!(Val::color(resolved))?;
        }
        1 => {
            let id_str = world
                .get()?
                .resource::<mirui::ui::Theme>()
                .map_or("dark", |t| t.id().as_str());
            let offset =
                u16::try_from(rt.scratch.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            let length = u16::try_from(id_str.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            rt.scratch.push_str_bounded(id_str)?;
            push!(Val::scratch_str(offset, length))?;
        }
        2 => {
            let name = pop!()?;
            rt.stage_theme(module_id, view, &[name])?;
        }
        3 => {
            let description = pop!()?;
            let name = pop!()?;
            let id = pop!()?;
            let base = pop!()?;
            rt.stage_theme_value(module_id, view, [base, id, name, description])?;
        }
        4 => {
            let color = pop!()?;
            let token = pop!()?;
            rt.stage_theme_color(token, color)?;
        }
        _ => return Err(VmError::TypeMismatch),
    }
    Ok(())
}

#[inline(never)]
fn op_make_padding_all(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let v = pop!()?.as_fixed()?;
    let handle = rt.arena.alloc_padding(Padding::all(v))?;
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_make_padding_hv(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let v = pop!()?.as_fixed()?;
    let h = pop!()?.as_fixed()?;
    let handle = rt.arena.alloc_padding(Padding::hv(h, v))?;
    push!(handle)?;
    Ok(())
}

#[inline(never)]
fn op_make_dimension_px(rt: &mut VmRuntime, frame: &mut Frame) -> Result<(), VmError> {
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
    let v = pop!()?.as_fixed()?;
    push!(Val::dimension_px_fixed(v))?;
    Ok(())
}

#[inline(never)]
fn op_format_to_scratch(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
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
    let argc = usize::from(inst.aux);
    let mut fmt_args = [Val::UNIT; 8];
    if argc > fmt_args.len() {
        return Err(VmError::StackOverflow);
    }
    for i in (0..argc).rev() {
        fmt_args[i] = pop!()?;
    }
    let val = format_into_scratch(
        &mut rt.scratch,
        module_id,
        view,
        inst.imm,
        &fmt_args[..argc],
        &rt.string_slots,
    )?;
    push!(val)?;
    Ok(())
}

#[inline(never)]
fn op_apply_prop(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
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
    let target_val = pop!()?;
    let entity = resolve_owned_entity(world.get()?, module_id, target_val, ctx)?;
    rt.apply_prop_by_id(
        world.write()?,
        module_id,
        entity,
        inst.imm,
        val,
        view,
        &rt.arena,
        None,
    )?;
    Ok(())
}

#[inline(never)]
fn op_apply_text_scratch(
    rt: &mut VmRuntime,
    world: &mut WorldAccess<'_>,
    at: &At<'_>,
    frame: &mut Frame,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    let view = *at.view;
    let ctx = *at.ctx;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let text_val = pop!()?;
    let target_val = pop!()?;
    let entity = resolve_owned_entity(world.get()?, module_id, target_val, ctx)?;
    let text = resolve_str_val(module_id, text_val, view, &rt.scratch, &rt.string_slots)?;
    mirui::ui::property::apply_text_str(world.write()?, entity, text);
    Ok(())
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
        note_string_moved(rt, *slot);
    }
    let spawned = rt.mount_blueprint_nested(
        world.write()?,
        module_id,
        parent,
        inst.imm,
        &compose_args,
        fuel,
        depth + 1,
    )?;
    push!(Val::from_entity(spawned))?;
    Ok(())
}

#[inline(never)]
fn op_signal_new(rt: &mut VmRuntime, at: &At<'_>, frame: &mut Frame) -> Result<(), VmError> {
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
    let init = pop!()?;
    let slot_id = rt.alloc_signal(module_id, init)?;
    push!(Val::signal(slot_id))?;
    Ok(())
}

#[inline(never)]
fn op_signal_set(
    rt: &mut VmRuntime,
    at: &At<'_>,
    frame: &mut Frame,
    inst: Inst,
) -> Result<(), VmError> {
    let module_id = at.module_id;
    macro_rules! pop {
        () => {
            frame.pop(&rt.vstack)
        };
    }
    let new_val = pop!()?;
    let sig_val = pop!()?;
    let slot_id = sig_val.as_signal_slot()?;
    rt.signal_set(module_id, slot_id, new_val, inst.aux == 1)?;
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
        RefRegion::Const => false,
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
    if let Some(entry) = VmRuntime::scope_entry(value) {
        rt.release_string_ownership(entry);
    }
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
        Op::ModelStoreField
            | Op::SignalNew
            | Op::SignalSet
            | Op::LocalCompStoreField
            | Op::BuiltinCompStoreField
            | Op::CallImport
            | Op::HostModelCallMethod
            | Op::CmdInsertEnchant
            | Op::CmdInsertLocalComp
            | Op::SetupAddSystem
            | Op::SetupAddTimer
            | Op::ApplyProp
            | Op::ApplyTextScratch
            | Op::MakeEnumPayload
            | Op::WrapErr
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

/// Resolve an entity targeted by `Op::ApplyProp` / `Op::ApplyTextScratch`:
/// must be alive AND owned by `module_id` (prevents sandbox escape to host root).
fn resolve_owned_entity(
    world: &World,
    module_id: ModuleId,
    val: Val,
    ctx: ExecContext,
) -> Result<Entity, VmError> {
    let entity = decode_entity_with_ctx(val, ctx)?;
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    if !crate::runtime::is_entity_owned_by_module(world, entity, module_id) {
        return Err(VmError::InvalidEntity);
    }
    Ok(entity)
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

fn cmp_vals(a: Val, b: Val) -> Result<i32, VmError> {
    match (a.tag_enum(), b.tag_enum()) {
        (Some(ValTag::I32), Some(ValTag::I32)) => Ok(a.as_i32()?.cmp(&b.as_i32()?) as i32),
        (Some(ValTag::U32), Some(ValTag::U32)) => Ok(a.as_u32()?.cmp(&b.as_u32()?) as i32),
        (Some(ValTag::Fixed), Some(ValTag::Fixed)) => Ok(a.as_fixed()?.cmp(&b.as_fixed()?) as i32),
        (Some(ValTag::Fixed), Some(ValTag::I32)) | (Some(ValTag::I32), Some(ValTag::Fixed)) => {
            Ok(a.as_fixed()?.cmp(&b.as_fixed()?) as i32)
        }
        _ => Err(VmError::TypeMismatch),
    }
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

pub(crate) fn format_into_scratch(
    scratch: &mut ScratchBuf,
    module_id: ModuleId,
    view: ModuleView<'_>,
    spec_idx: u16,
    args: &[Val],
    string_slots: &[Option<crate::runtime::DynamicStringSlot>],
) -> Result<Val, VmError> {
    let parts = view
        .format_spec_parts(spec_idx)
        .ok_or(VmError::TypeMismatch)?;
    let start = scratch.len();
    for part in parts {
        match part {
            FormatPart::Literal { str_idx } => {
                let lit = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                scratch.push_str_bounded(lit)?;
            }
            FormatPart::Arg {
                arg_idx,
                width,
                flags,
            } => {
                let arg = *args
                    .get(usize::from(arg_idx))
                    .ok_or(VmError::TypeMismatch)?;
                match arg.tag_enum() {
                    Some(ValTag::I32) => {
                        scratch.write_i32_formatted(arg.as_i32()?, width, flags)?
                    }
                    Some(ValTag::U32) => {
                        scratch.write_u32_formatted(arg.as_u32()?, width, flags)?
                    }
                    Some(ValTag::Fixed) => {
                        scratch.write_fixed_formatted(arg.as_fixed()?, width, flags)?
                    }
                    Some(ValTag::Bool) => {
                        scratch.push_str_bounded(if arg.as_bool()? { "true" } else { "false" })?
                    }
                    Some(ValTag::ConstStr) => {
                        let s = view.get_str(arg.flags).ok_or(VmError::TypeMismatch)?;
                        scratch.push_str_bounded(s)?;
                    }
                    Some(ValTag::ScratchStr) => {
                        scratch.copy_internal_slice(arg.data as u16, arg.flags)?;
                    }
                    Some(ValTag::Handle) if arg.as_string_slot().is_ok() => {
                        let sid = arg.as_string_slot()?;
                        let s = string_slots
                            .get(sid as usize)
                            .and_then(|o| o.as_ref())
                            .filter(|slot| slot.owner_module == module_id)
                            .map(|slot| slot.buf.as_str())
                            .ok_or(VmError::TypeMismatch)?;
                        scratch.push_str_bounded(s)?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
        }
    }
    let len = scratch.len() - start;
    Ok(Val::scratch_str(start as u16, len as u16))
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
    numeric_bindings!(as_fixed; BorderWidth, BorderRadius, TranslateX, TranslateY, ScaleX, ScaleY, RotateDeg);
    numeric_bindings!(as_dimension; Width, Height, MinWidth, MaxWidth, MinHeight, MaxHeight, Left, Top, RowGap, ColumnGap);
    match prop_id {
        PropId::BackgroundColor => binding!(
            BackgroundColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::BorderColor => binding!(
            BorderColor,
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
            PropValueKind::U8 | PropValueKind::U32 => DynamicPropValue::U32(val.as_u32()?),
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
