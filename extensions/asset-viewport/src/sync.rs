//! Minimal `no_std` interior-mutability primitives matching `mirui`'s optional `sync` feature.

#[cfg(not(feature = "sync"))]
pub(crate) use alloc::rc::Rc as Shared;
#[cfg(feature = "sync")]
pub(crate) use alloc::sync::Arc as Shared;

#[cfg(all(feature = "sync", not(target_has_atomic = "ptr")))]
compile_error!("`mirui-asset-viewport` `sync` feature requires pointer-width atomic operations");

pub(crate) struct Gate<T> {
    #[cfg(not(feature = "sync"))]
    value: core::cell::RefCell<T>,
    #[cfg(feature = "sync")]
    value: critical_section::Mutex<core::cell::RefCell<T>>,
}

impl<T> Gate<T> {
    pub(crate) fn new(value: T) -> Self {
        let value = core::cell::RefCell::new(value);
        Self {
            #[cfg(not(feature = "sync"))]
            value,
            #[cfg(feature = "sync")]
            value: critical_section::Mutex::new(value),
        }
    }

    pub(crate) fn with<R>(&self, body: impl FnOnce(&mut T) -> R) -> Option<R> {
        #[cfg(not(feature = "sync"))]
        {
            self.value
                .try_borrow_mut()
                .ok()
                .map(|mut value| body(&mut value))
        }
        #[cfg(feature = "sync")]
        {
            critical_section::with(|cs| {
                self.value
                    .borrow(cs)
                    .try_borrow_mut()
                    .ok()
                    .map(|mut value| body(&mut value))
            })
        }
    }
}
