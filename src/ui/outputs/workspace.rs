use alloc::vec::Vec;
use core::cell::RefCell;

use crate::render::budget::{Allocation, MemoryBudget};
use crate::render::texture::{AlphaMode, Texture};
use crate::render::{PlaneLayout, RenderError};

#[derive(Default)]
pub(crate) struct PaintWorkspace {
    bytes: RefCell<Vec<u8>>,
    allocation: Option<Allocation>,
}

impl PaintWorkspace {
    pub(crate) fn with_bytes<T>(
        &self,
        required: usize,
        body: impl FnOnce(&mut [u8]) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let mut bytes = self
            .bytes
            .try_borrow_mut()
            .map_err(|_| RenderError::InvalidScope)?;
        let bytes = bytes
            .get_mut(..required)
            .ok_or(RenderError::MissingWorkspace)?;
        body(bytes)
    }

    pub(crate) fn with_texture(
        &self,
        layout: PlaneLayout,
        body: impl FnOnce(&mut Texture<'_>),
    ) -> bool {
        let Ok(mut bytes) = self.bytes.try_borrow_mut() else {
            return false;
        };
        let Ok(mut plane) = layout.bind(bytes.as_mut_slice()) else {
            return false;
        };
        let mut texture = plane.texture();
        texture.alpha_mode = AlphaMode::Blend;
        body(&mut texture);
        true
    }

    pub(crate) fn capacity(&self) -> usize {
        self.allocation.as_ref().map_or(0, Allocation::bytes)
    }

    pub(crate) fn release(&mut self) -> usize {
        let bytes = self.bytes.get_mut();
        let released = bytes.capacity();
        *bytes = Vec::new();
        self.allocation = None;
        released
    }

    pub(crate) fn allocate(&mut self, required_bytes: usize, budget: &MemoryBudget) -> bool {
        let Some(reservation) = budget.reserve(required_bytes) else {
            return false;
        };
        let bytes = self.bytes.get_mut();
        debug_assert_eq!(bytes.capacity(), 0);
        if bytes.try_reserve_exact(required_bytes).is_err() {
            return false;
        }
        let Ok(allocation) = reservation.commit(bytes.capacity()) else {
            *bytes = Vec::new();
            return false;
        };
        bytes.resize(bytes.capacity(), 0);
        self.allocation = Some(allocation);
        true
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/outputs/workspace.rs"]
mod tests;
