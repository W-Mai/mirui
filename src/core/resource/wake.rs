//! Resource readiness shared with I/O completion threads and interrupt handlers.
//! Notification never polls a loader or touches reactive state.

use alloc::boxed::Box;
use core::{
    cell::RefCell,
    task::{RawWaker, RawWakerVTable, Waker},
};

struct WakeData<const N: usize> {
    owners: usize,
    ready: bool,
    parents: [Option<Waker>; N],
}

struct WakeState<const N: usize>(critical_section::Mutex<RefCell<WakeData<N>>>);

pub(crate) type TaskWake = WakeSet<1>;

pub(crate) struct WakeSet<const N: usize> {
    waker: Waker,
}

impl<const N: usize> WakeSet<N> {
    const VTABLE: RawWakerVTable =
        RawWakerVTable::new(clone::<N>, wake::<N>, wake_by_ref::<N>, release::<N>);

    pub fn new() -> Self {
        assert!(N > 0);
        let state = Box::new(WakeState::<N>(critical_section::Mutex::new(RefCell::new(
            WakeData {
                owners: 1,
                ready: true,
                parents: core::array::from_fn(|_| None),
            },
        ))));
        let raw = RawWaker::new(Box::into_raw(state).cast(), &Self::VTABLE);
        // SAFETY: the vtable owns the boxed state and synchronizes every reference-count and readiness access.
        Self {
            waker: unsafe { Waker::from_raw(raw) },
        }
    }

    fn state(&self) -> &WakeState<N> {
        // SAFETY: construction is private and this Waker retains one strong state reference.
        unsafe { &*self.waker.data().cast::<WakeState<N>>() }
    }

    pub fn take_ready(&self) -> bool {
        critical_section::with(|cs| {
            core::mem::replace(&mut self.state().0.borrow(cs).borrow_mut().ready, false)
        })
    }

    pub fn register(&self, parent: &Waker) -> &Waker {
        if parent.will_wake(&self.waker) {
            return &self.waker;
        }
        let parent = parent.clone();
        let (old, notify) = critical_section::with(|cs| {
            let mut data = self.state().0.borrow(cs).borrow_mut();
            let old = core::mem::replace(&mut data.parents, core::array::from_fn(|_| None));
            data.parents[0] = Some(parent);
            let notify = data.ready.then(|| data.parents[0].take()).flatten();
            (old, notify)
        });
        // Arbitrary parent vtables run outside the critical section and outside every RefCell borrow.
        drop(old);
        if let Some(parent) = notify {
            parent.wake();
        }
        &self.waker
    }

    /// Register an additional consumer without replacing an earlier waiter or growing storage.
    pub fn register_shared(&self, parent: &Waker) -> Option<&Waker> {
        if parent.will_wake(&self.waker) {
            return Some(&self.waker);
        }
        let mut parent = Some(parent.clone());
        let (accepted, notify) = critical_section::with(|cs| {
            let mut data = self.state().0.borrow(cs).borrow_mut();
            if data.ready {
                return (true, parent.take());
            }
            (
                crate::core::threading::insert_waiter(&mut data.parents, &mut parent),
                None,
            )
        });
        if let Some(parent) = notify {
            parent.wake();
        }
        accepted.then_some(&self.waker)
    }

    pub fn schedule(&self) {
        self.waker.wake_by_ref();
    }

    pub fn waker(&self) -> &Waker {
        &self.waker
    }
}

unsafe fn clone<const N: usize>(data: *const ()) -> RawWaker {
    // SAFETY: every vtable invocation holds a live reference until it returns.
    let state = unsafe { &*data.cast::<WakeState<N>>() };
    critical_section::with(|cs| {
        let mut state = state.0.borrow(cs).borrow_mut();
        state.owners = state
            .owners
            .checked_add(1)
            .expect("resource waker reference overflow");
    });
    RawWaker::new(data, &WakeSet::<N>::VTABLE)
}

unsafe fn release<const N: usize>(data: *const ()) {
    // SAFETY: this invocation consumes exactly one counted reference.
    let state = unsafe { &*data.cast::<WakeState<N>>() };
    let last = critical_section::with(|cs| {
        let mut state = state.0.borrow(cs).borrow_mut();
        state.owners -= 1;
        state.owners == 0
    });
    if last {
        // SAFETY: the final reference exclusively owns the original Box allocation; parent destruction runs unlocked.
        drop(unsafe { Box::from_raw(data.cast_mut().cast::<WakeState<N>>()) });
    }
}

unsafe fn wake_by_ref<const N: usize>(data: *const ()) {
    // SAFETY: wake_by_ref borrows an existing counted reference.
    let state = unsafe { &*data.cast::<WakeState<N>>() };
    let parents = critical_section::with(|cs| {
        let mut state = state.0.borrow(cs).borrow_mut();
        state.ready = true;
        core::mem::replace(&mut state.parents, core::array::from_fn(|_| None))
    });
    for parent in parents.into_iter().flatten() {
        parent.wake();
    }
}

unsafe fn wake<const N: usize>(data: *const ()) {
    struct Release<const N: usize>(*const ());
    impl<const N: usize> Drop for Release<N> {
        fn drop(&mut self) {
            // SAFETY: this guard owns the reference consumed by wake, including during unwinding.
            unsafe { release::<N>(self.0) };
        }
    }
    let _release = Release::<N>(data);
    // SAFETY: the guard retains the reference throughout notification.
    unsafe { wake_by_ref::<N>(data) };
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/wake.rs"]
mod tests;
