use core::cell::Cell;

use crate::types::Fixed;

pub(crate) struct BackbufferInvalidation {
    display: Cell<(u16, u16, Fixed)>,
    invalid: Cell<bool>,
}

impl BackbufferInvalidation {
    pub(crate) const fn new(display: (u16, u16, Fixed)) -> Self {
        Self {
            display: Cell::new(display),
            invalid: Cell::new(true),
        }
    }

    pub(crate) fn observe(&self, display: (u16, u16, Fixed), backing_reset: bool) {
        if self.display.replace(display) != display || backing_reset {
            self.invalid.set(true);
        }
    }

    pub(crate) fn needs_redraw(&self) -> bool {
        self.invalid.get()
    }

    pub(crate) fn acknowledge(&self) {
        self.invalid.set(false);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/backbuffer_invalidation.rs"]
mod tests;
