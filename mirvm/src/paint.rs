//! Running module code while a frame paints.
//!
//! The paint walk holds the World immutably, while the interpreter needs its
//! [`VmRuntime`] mutably. [`VmPaintHost`], a [`PaintPhaseHost`], moves the
//! runtime out of the World into [`PaintVm`] before the walk and back after
//! it, keeping its allocation, and [`VmRuntime::call_slots_read`] runs a
//! function against the World read-only meanwhile.

use core::cell::RefCell;

use alloc::boxed::Box;
use mirui::ecs::World;
use mirui::ui::PaintPhaseHost;

use crate::exec::ExecContext;
use crate::runtime::{FnId, ModuleId, VmRuntime};
use crate::val::Val;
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
    /// The run may not change the World: an instruction or native call that
    /// would (a property, a signal or model write, a staged command, a
    /// registration) fails it with [`VmError::PermissionDenied`], and model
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
        let paint = world.resource::<PaintVm>().ok_or(VmError::ModuleNotFound)?;
        let mut slot = paint.0.try_borrow_mut().map_err(|_| VmError::Reentrancy)?;
        let rt = slot.as_deref_mut().ok_or(VmError::ModuleNotFound)?;
        let default_model_slot = rt
            .get_module(module_id)
            .and_then(|m| m.model_slots.first().copied());
        let ctx = ExecContext {
            default_model_slot,
            ..ExecContext::default()
        };
        rt.scratch.clear();
        rt.arena.reset();
        let mut fuel = rt.fuel_budget;
        rt.read_only = true;
        let result = mirui::core::model::with_model_read_only(|| {
            crate::exec::exec_function_slots_in(
                rt,
                &mut WorldAccess::Read(world),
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
        result
    }
}
