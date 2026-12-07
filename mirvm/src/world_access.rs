//! The World as the VM sees it during a run: exclusive for systems, events
//! and mounts, shared during paint and under a query row's borrow, absent
//! under a row's `&mut` borrow.

use core::cell::Cell;

use mirui::ecs::{Entity, World};
use mirui::ui::view::PaintCtx;

use crate::error::{ReadOnlyWrite, VmError};
use crate::val::{RefRegion, Val};

/// The World a run of module code may use, named by what it allows.
/// Reads go through [`Self::get`]; what a mode does not allow fails before
/// it runs ([`Self::permits`]).
pub enum WorldAccess<'a> {
    /// Reads only: a paint function, which like a native view's paint has
    /// only `&World`.
    Read(&'a World),
    /// Reads, model updates and staged commands, which apply after the run,
    /// but no direct change to the World: a closure called while a query
    /// row's component is borrowed from the World, as a native closure
    /// reaches only what it captured.
    ReadStage(&'a World),
    /// Everything: systems, events, mounts and installers.
    Write(&'a mut World),
    /// [`Self::Read`], with the paint context of the running paint call lent
    /// to the native calls it makes.
    Paint(&'a World, PaintLoan<'a>),
    /// No World: a closure called while a query row's component is borrowed
    /// from the World through `&mut self`. The closure works on its own
    /// values and models; using the World fails with
    /// [`VmError::WorldBorrowed`].
    Borrowed,
}

/// What an instruction or a native call needs from the World, for
/// [`WorldAccess::permits`]. Every opcode (`op_access`) and every kind of
/// native callable (`NativeRegistry::access`) is classified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Reads the World or works on the module's own values.
    Read,
    /// Stages a command that applies after the run.
    Stage,
    /// Updates a model.
    Model,
    /// Changes the World directly or registers something with it.
    World,
}

/// A paint context lent to one paint call, under the handle `id` the call
/// receives. Native calls reach it through that handle while the call runs;
/// a handle kept past it names no loan and traps.
pub struct PaintLoan<'a> {
    pub(crate) id: u32,
    /// The first of the two value-stack slots under the paint call's frame
    /// that hold the painted entity's row and the handle `id`.
    pub(crate) at: u32,
    pub(crate) painted_entity: Entity,
    pub(crate) query_reads_global: &'a Cell<bool>,
    ctx: &'a mut (dyn LendPaint + 'a),
}

/// A [`PaintCtx`] of any frame lifetime, reached through a callback.
pub(crate) trait LendPaint {
    fn lend(&mut self, f: &mut dyn FnMut(&mut PaintCtx<'_>));
}

impl LendPaint for PaintCtx<'_> {
    fn lend(&mut self, f: &mut dyn FnMut(&mut PaintCtx<'_>)) {
        f(self)
    }
}

impl<'a> PaintLoan<'a> {
    pub(crate) fn new(
        id: u32,
        at: u32,
        painted_entity: Entity,
        query_reads_global: &'a Cell<bool>,
        ctx: &'a mut PaintCtx<'_>,
    ) -> Self {
        Self {
            id,
            at,
            painted_entity,
            query_reads_global,
            ctx,
        }
    }

    /// `PaintCtx::style`'s result: a `&Style`, the reference to the slot
    /// holding the painted entity's row.
    pub(crate) fn style_ref(&self) -> Val {
        Val::reference(RefRegion::Stack, 0, self.at)
    }

    /// A `&mut PaintCtx`: the reference to the slot holding the handle.
    pub(crate) fn ctx_ref(&self) -> Val {
        Val::reference(RefRegion::Stack, 0, self.at + 1)
    }

    /// Run `f` on the lent context; `None` only if the context did not
    /// call back.
    pub(crate) fn with<R>(&mut self, f: impl FnOnce(&mut PaintCtx<'_>) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut result = None;
        self.ctx.lend(&mut |ctx| {
            if let Some(f) = f.take() {
                result = Some(f(ctx));
            }
        });
        result
    }

    fn reborrow(&mut self) -> PaintLoan<'_> {
        PaintLoan {
            id: self.id,
            at: self.at,
            painted_entity: self.painted_entity,
            query_reads_global: self.query_reads_global,
            ctx: &mut *self.ctx,
        }
    }
}

impl<'a> WorldAccess<'a> {
    /// Exclusive access, refused in every mode but [`Self::Write`].
    #[inline]
    pub fn write(&mut self) -> Result<&mut World, VmError> {
        match self {
            Self::Write(world) => Ok(world),
            Self::Read(_) | Self::ReadStage(_) | Self::Paint(..) => {
                Err(VmError::ReadOnly(ReadOnlyWrite::World))
            }
            Self::Borrowed => Err(VmError::WorldBorrowed),
        }
    }

    /// Whether this mode allows everything.
    #[inline]
    pub fn is_write(&self) -> bool {
        matches!(self, Self::Write(_))
    }

    /// Whether `access` is allowed in this mode, and the error when it is
    /// not.
    #[inline]
    pub fn permits(&self, access: Access) -> Result<(), VmError> {
        match (self, access) {
            (Self::Write(_), _) | (_, Access::Read) => Ok(()),
            (Self::ReadStage(_) | Self::Borrowed, Access::Model) => Ok(()),
            (Self::ReadStage(_), Access::Stage) => Ok(()),
            (Self::Borrowed, Access::Stage | Access::World) => Err(VmError::WorldBorrowed),
            (_, Access::Model) => Err(VmError::ReadOnly(ReadOnlyWrite::Model)),
            (_, Access::Stage | Access::World) => Err(VmError::ReadOnly(ReadOnlyWrite::World)),
        }
    }

    /// The World to read; [`VmError::WorldBorrowed`] in [`Self::Borrowed`].
    #[inline]
    pub fn get(&self) -> Result<&World, VmError> {
        match self {
            Self::Read(world) | Self::ReadStage(world) | Self::Paint(world, _) => Ok(world),
            Self::Write(world) => Ok(world),
            Self::Borrowed => Err(VmError::WorldBorrowed),
        }
    }

    /// Shared access in the most a borrow of the World allows: staging and
    /// model updates where this mode allows them, reads only otherwise.
    #[inline]
    pub fn shared(&self) -> WorldAccess<'_> {
        match self {
            Self::Write(world) => WorldAccess::ReadStage(world),
            Self::ReadStage(world) => WorldAccess::ReadStage(world),
            Self::Read(world) | Self::Paint(world, _) => WorldAccess::Read(world),
            Self::Borrowed => WorldAccess::Borrowed,
        }
    }

    /// The paint context lent to the running call, when its handle is `id`.
    pub(crate) fn paint(&mut self, id: u32) -> Option<&mut PaintLoan<'a>> {
        match self {
            Self::Paint(_, loan) if loan.id == id => Some(loan),
            _ => None,
        }
    }

    /// Mark a paint call as reading outside the painted entity (e.g. query
    /// iteration).
    #[inline]
    pub(crate) fn record_query_global(&self) {
        if let Self::Paint(_, loan) = self {
            loan.query_reads_global.set(true);
        }
    }

    /// Mark a paint call as reading `entity`: reads of another entity widen
    /// the view's query scope from local to global.
    #[inline]
    pub(crate) fn record_query_entity(&self, entity: Entity) {
        if let Self::Paint(_, loan) = self
            && entity != loan.painted_entity
        {
            loan.query_reads_global.set(true);
        }
    }

    /// The same access for a shorter borrow.
    #[inline]
    pub fn reborrow(&mut self) -> WorldAccess<'_> {
        match self {
            Self::Read(world) => WorldAccess::Read(world),
            Self::ReadStage(world) => WorldAccess::ReadStage(world),
            Self::Write(world) => WorldAccess::Write(world),
            Self::Paint(world, loan) => WorldAccess::Paint(world, loan.reborrow()),
            Self::Borrowed => WorldAccess::Borrowed,
        }
    }
}
