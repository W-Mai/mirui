//! Events a module declares itself (`#[event] struct Ping { .. }`).
//!
//! Every loaded module revision gets one runtime key per declared event. The
//! events travel as one carrier type, [`ModuleNotification`], on the
//! notification route native code emits user events on, so emission, routing
//! and delivery are mirui's. A handler bound to a module event filters the
//! carrier on its key; a reload hands out fresh keys, so a listener of the
//! old revision never fires again.
//!
//! Payload slots live in a buffer the runtime owns and the carriers share:
//! an emit appends, the carrier records where, and the buffer is cleared
//! once the last pending carrier is dropped. It grows only to its
//! high-water mark; no emit allocates once it is reached.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use mirui::input::event::contract::{EntityNotification, EntitySource, Event};

use crate::val::Val;

/// Payload slots of the module events still pending delivery.
#[derive(Default)]
pub(crate) struct EventPayloads {
    slots: RefCell<Vec<Val>>,
    live: Cell<u32>,
}

/// The carrier of every module event. Hosts reserve notification capacity
/// for it like for any event type:
/// `EventCapacity::new().notifications::<ModuleNotification>(n)`.
pub struct ModuleNotification {
    #[cfg_attr(not(feature = "builtins"), allow(dead_code))]
    key: u32,
    start: u32,
    len: u32,
    payloads: Rc<EventPayloads>,
}

impl Event for ModuleNotification {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

impl ModuleNotification {
    pub(crate) fn new(payloads: &Rc<EventPayloads>, key: u32, slots: &[Val]) -> Self {
        let mut buf = payloads.slots.borrow_mut();
        let start = buf.len() as u32;
        buf.extend_from_slice(slots);
        payloads.live.set(payloads.live.get() + 1);
        Self {
            key,
            start,
            len: slots.len() as u32,
            payloads: payloads.clone(),
        }
    }

    #[cfg_attr(not(feature = "builtins"), allow(dead_code))]
    pub(crate) fn key(&self) -> u32 {
        self.key
    }

    /// Payload slot `index` in declaration order.
    pub(crate) fn slot(&self, index: usize) -> Option<Val> {
        if index >= self.len as usize {
            return None;
        }
        self.payloads
            .slots
            .borrow()
            .get(self.start as usize + index)
            .copied()
    }
}

impl Drop for ModuleNotification {
    fn drop(&mut self) {
        let live = self.payloads.live.get() - 1;
        self.payloads.live.set(live);
        if live == 0 {
            self.payloads.slots.borrow_mut().clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buffer_clears_when_the_last_carrier_drops() {
        let payloads = Rc::new(EventPayloads::default());
        let a = ModuleNotification::new(&payloads, 1, &[Val::i32(1), Val::i32(2)]);
        let b = ModuleNotification::new(&payloads, 2, &[Val::i32(3)]);
        assert_eq!(b.slot(0), Some(Val::i32(3)));
        assert_eq!(a.slot(1), Some(Val::i32(2)));
        assert_eq!(a.slot(2), None);
        drop(a);
        assert_eq!(payloads.slots.borrow().len(), 3);
        drop(b);
        assert!(payloads.slots.borrow().is_empty());
        assert!(payloads.slots.borrow().capacity() >= 3);
    }
}
