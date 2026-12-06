//! The World as the VM sees it during a run: exclusive for systems, events
//! and mounts, shared during paint.

use core::ops::Deref;

use mirui::ecs::World;

use crate::error::VmError;

/// The World a run of module code may use. A paint function runs with
/// [`WorldAccess::Read`], as a native view's paint has only `&World`:
/// whatever would change the World, or stage commands for it, fails with
/// [`VmError::PermissionDenied`]. Reads go through `Deref`.
pub enum WorldAccess<'a> {
    Read(&'a World),
    Write(&'a mut World),
}

impl<'a> WorldAccess<'a> {
    /// Exclusive access, refused in a read-only run.
    #[inline]
    pub fn write(&mut self) -> Result<&mut World, VmError> {
        match self {
            Self::Write(world) => Ok(world),
            Self::Read(_) => Err(VmError::PermissionDenied),
        }
    }

    #[inline]
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read(_))
    }

    /// The same access for a shorter borrow.
    #[inline]
    pub fn reborrow(&mut self) -> WorldAccess<'_> {
        match self {
            Self::Read(world) => WorldAccess::Read(world),
            Self::Write(world) => WorldAccess::Write(world),
        }
    }
}

impl Deref for WorldAccess<'_> {
    type Target = World;

    #[inline]
    fn deref(&self) -> &World {
        match self {
            Self::Read(world) => world,
            Self::Write(world) => world,
        }
    }
}
