//! Reusable pinned operation storage with exclusive polling and unwind cleanup.

use crate::core::threading::Exclusive;
use alloc::boxed::Box;
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

pub(super) struct FutureSlot<F> {
    storage: Exclusive<Pin<Box<Option<F>>>>,
    #[cfg(feature = "sync")]
    active: bool,
}

impl<F> FutureSlot<F> {
    pub fn new() -> Self {
        Self {
            storage: Exclusive::new(Box::pin(None)),
            #[cfg(feature = "sync")]
            active: false,
        }
    }

    pub fn is_active(&self) -> bool {
        #[cfg(not(feature = "sync"))]
        {
            self.storage.get().as_ref().get_ref().is_some()
        }
        #[cfg(feature = "sync")]
        {
            self.active
        }
    }

    pub fn set(&mut self, future: Option<F>) {
        #[cfg(feature = "sync")]
        {
            // Clear before dropping the previous operation, including if its Drop unwinds.
            self.active = false;
        }
        let active = future.is_some();
        self.storage.get_mut().as_mut().set(future);
        #[cfg(feature = "sync")]
        {
            self.active = active;
        }
        #[cfg(not(feature = "sync"))]
        let _ = active;
    }
}

struct PollGuard<'a, F> {
    slot: &'a mut FutureSlot<F>,
    returned: bool,
}

impl<F> Drop for PollGuard<'_, F> {
    fn drop(&mut self) {
        if !self.returned {
            self.slot.set(None);
        }
    }
}

impl<F: Future> FutureSlot<F> {
    pub fn poll(&mut self, cx: &mut Context<'_>) -> Poll<F::Output> {
        let mut guard = PollGuard {
            slot: self,
            returned: false,
        };
        let result = guard
            .slot
            .storage
            .get_mut()
            .as_mut()
            .as_pin_mut()
            .expect("pending operation")
            .poll(cx);
        if result.is_ready() {
            guard.slot.set(None);
        }
        guard.returned = true;
        result
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/future.rs"]
mod tests;
