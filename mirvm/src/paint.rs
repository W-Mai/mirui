//! Running module code while a frame paints.
//!
//! The paint walk holds the World immutably, while the interpreter needs its
//! [`VmRuntime`] mutably. [`VmPaintHost`], a [`PaintPhaseHost`], moves the
//! runtime out of the World into [`PaintVm`] before the walk and back after
//! it, keeping its allocation, and [`VmRuntime::call_slots_read`] runs a
//! function against the World read-only meanwhile.

use core::cell::{Cell, RefCell};

use alloc::boxed::Box;
use mirui::ecs::{Entity, World};
use mirui::ui::PaintPhaseHost;
use mirui::ui::view::PaintCtx;

use crate::exec::ExecContext;
use crate::runtime::{FnId, ModuleId, VmRuntime};
use crate::val::Val;
use crate::world_access::PaintLoan;
use crate::{VmError, WorldAccess};

/// Where the [`VmRuntime`] waits while a frame paints.
#[derive(Default)]
pub struct PaintVm(RefCell<Option<Box<VmRuntime>>>);

impl PaintVm {
    /// Whether the runtime is here, lent to a paint walk.
    pub fn is_lent(&self) -> bool {
        self.0.try_borrow().map_or(true, |rt| rt.is_some())
    }
}

/// Lends the [`VmRuntime`] to the paint walk; installed with the runtime.
/// Without a runtime both hooks do nothing.
pub struct VmPaintHost;

impl PaintPhaseHost for VmPaintHost {
    fn before_paint(world: &mut World) {
        let Some(rt) = world.take_resource_box::<VmRuntime>() else {
            return;
        };
        match world.resource::<PaintVm>() {
            Some(paint) => {
                *paint.0.borrow_mut() = Some(rt);
            }
            // Once per World.
            None => world.insert_resource(PaintVm(RefCell::new(Some(rt)))),
        }
    }

    fn after_paint(world: &mut World) {
        let rt = world
            .resource::<PaintVm>()
            .and_then(|paint| paint.0.borrow_mut().take());
        if let Some(rt) = rt {
            world.put_resource_box(rt);
        }
    }
}

impl VmRuntime {
    /// Call a function of a loaded module while the frame paints, with read
    /// access to `world` only, and copy its result slots into `out`;
    /// returns how many slots it returned.
    ///
    /// The run may only read: an instruction or native call is refused with
    /// [`VmError::ReadOnly`] before it runs unless it is classified as a
    /// read (`op_access`, `NativeRegistry::access`), and model
    /// methods refuse updates as they do in any read-only callback.
    ///
    /// Outside the paint phase, or with no runtime installed, this fails with
    /// [`VmError::ModuleNotFound`]; called again from inside such a run (a
    /// native call that paints), it fails with [`VmError::Reentrancy`].
    pub fn call_slots_read(
        world: &World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        out: &mut [Val],
    ) -> Result<usize, VmError> {
        run_read(world, module_id, fn_id, args, out, None)
    }

    /// [`Self::call_slots_read`] for a paint function: `paint`, the context
    /// painting `entity`, is lent to the call as its first argument, a
    /// `&mut PaintCtx` (a reference to a slot holding the context's handle),
    /// followed by `args` (at most [`MAX_PAINT_ARGS`]). The handle is valid
    /// until the call returns: a copy kept and used in a later call, or
    /// outside paint, traps `InvalidHandle`. `PaintCtx::style` gives
    /// `entity`'s `Style` component, read where it lives.
    pub fn call_paint(
        world: &World,
        module_id: ModuleId,
        fn_id: FnId,
        entity: Entity,
        paint: &mut PaintCtx<'_>,
        args: &[Val],
        out: &mut [Val],
    ) -> Result<usize, VmError> {
        run_read(world, module_id, fn_id, args, out, Some((entity, paint)))
    }
}

/// Most arguments [`VmRuntime::call_paint`] passes after the paint handle.
pub const MAX_PAINT_ARGS: usize = 7;

fn run_read(
    world: &World,
    module_id: ModuleId,
    fn_id: FnId,
    args: &[Val],
    out: &mut [Val],
    paint: Option<(Entity, &mut PaintCtx<'_>)>,
) -> Result<usize, VmError> {
    let cell = world.resource::<PaintVm>().ok_or(VmError::ModuleNotFound)?;
    let mut slot = cell.0.try_borrow_mut().map_err(|_| VmError::Reentrancy)?;
    let rt = slot.as_deref_mut().ok_or(VmError::ModuleNotFound)?;
    let default_model_slot = rt
        .get_module(module_id)
        .and_then(|m| m.model_slots.first().copied());
    let ctx = ExecContext {
        default_model_slot,
        ..ExecContext::default()
    };
    let mut with_handle = [Val::UNIT; MAX_PAINT_ARGS + 1];
    let saved_top = rt.vstack_top;
    let query_reads_global = Cell::new(false);
    let (args, mut access) = match paint {
        Some((entity, paint)) => {
            if args.len() > MAX_PAINT_ARGS {
                return Err(VmError::ResourceLimitExceeded);
            }
            rt.paint_loans = rt.paint_loans.wrapping_add(1).max(1);
            let id = rt.paint_loans;
            // Two slots under the call's frame, live until it returns: the
            // painted entity's row, which `style()` refers to, and the
            // handle, which the `&mut PaintCtx` argument refers to.
            rt.ensure_value_stack();
            let at = u32::try_from(saved_top).map_err(|_| VmError::StackOverflow)?;
            let lent = rt
                .vstack
                .get_mut(saved_top..saved_top + 2)
                .ok_or(VmError::StackOverflow)?;
            lent.copy_from_slice(&[Val::from_entity(entity), Val::u32(id)]);
            rt.vstack_top = saved_top + 2;
            let loan = PaintLoan::new(id, at, entity, &query_reads_global, paint);
            with_handle[0] = loan.ctx_ref();
            with_handle[1..=args.len()].copy_from_slice(args);
            (&with_handle[..=args.len()], WorldAccess::Paint(world, loan))
        }
        None => (args, WorldAccess::Read(world)),
    };
    rt.scratch.clear();
    rt.arena.reset();
    let mut fuel = rt.fuel_budget;
    rt.read_only = true;
    let result = mirui::core::model::with_model_read_only(|| {
        crate::exec::exec_function_slots_in(
            rt,
            &mut access,
            module_id,
            fn_id.0,
            args,
            out,
            &ctx,
            &mut fuel,
            0,
        )
    });
    rt.read_only = false;
    rt.vstack_top = saved_top;
    if result.is_ok()
        && let WorldAccess::Paint(_, ref mut loan) = access
    {
        let global = query_reads_global.get();
        loan.with(|ctx| ctx.report_query_reads_global(global));
    }
    result
}
