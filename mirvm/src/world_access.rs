//! The World as the VM sees it during a run: exclusive for systems, events
//! and mounts, shared during paint.

use core::ops::Deref;

use mirui::ecs::World;
use mirui::ui::view::PaintCtx;

use crate::error::VmError;

/// The World a run of module code may use. A paint function runs with
/// [`WorldAccess::Read`] or [`WorldAccess::Paint`], as a native view's paint
/// has only `&World`: whatever would change the World, or stage commands
/// for it, fails with [`VmError::ReadOnly`]. Reads go through
/// `Deref`.
pub enum WorldAccess<'a> {
    Read(&'a World),
    Write(&'a mut World),
    /// Read-only, with the paint context of the running paint call lent to
    /// the native calls it makes.
    Paint(&'a World, PaintLoan<'a>),
}

/// A paint context lent to one paint call, under the handle `id` the call
/// receives. Native calls reach it through that handle while the call runs;
/// a handle kept past it names no loan and traps.
pub struct PaintLoan<'a> {
    pub(crate) id: u32,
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
    pub(crate) fn new(id: u32, ctx: &'a mut PaintCtx<'_>) -> Self {
        Self { id, ctx }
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
            ctx: &mut *self.ctx,
        }
    }
}

impl<'a> WorldAccess<'a> {
    /// Exclusive access, refused in a read-only run.
    #[inline]
    pub fn write(&mut self) -> Result<&mut World, VmError> {
        match self {
            Self::Write(world) => Ok(world),
            Self::Read(_) | Self::Paint(..) => {
                Err(VmError::ReadOnly(crate::error::ReadOnlyWrite::World))
            }
        }
    }

    #[inline]
    pub fn is_read_only(&self) -> bool {
        !matches!(self, Self::Write(_))
    }

    /// The paint context lent to the running call, when its handle is `id`.
    pub(crate) fn paint(&mut self, id: u32) -> Option<&mut PaintLoan<'a>> {
        match self {
            Self::Paint(_, loan) if loan.id == id => Some(loan),
            _ => None,
        }
    }

    /// The same access for a shorter borrow.
    #[inline]
    pub fn reborrow(&mut self) -> WorldAccess<'_> {
        match self {
            Self::Read(world) => WorldAccess::Read(world),
            Self::Write(world) => WorldAccess::Write(world),
            Self::Paint(world, loan) => WorldAccess::Paint(world, loan.reborrow()),
        }
    }
}

impl Deref for WorldAccess<'_> {
    type Target = World;

    #[inline]
    fn deref(&self) -> &World {
        match self {
            Self::Read(world) | Self::Paint(world, _) => world,
            Self::Write(world) => world,
        }
    }
}
