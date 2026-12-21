use core::cell::RefCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
#[cfg(feature = "sync")]
use core::task::Waker;
use core::task::{Context, Poll};

#[cfg(all(feature = "sync", feature = "std"))]
type Owner = std::thread::ThreadId;
#[cfg(not(all(feature = "sync", feature = "std")))]
#[derive(Clone, Copy)]
struct Owner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccessError {
    Busy,
    Reentrant,
    #[cfg(feature = "sync")]
    Capacity,
}

struct Contents<T> {
    value: Option<T>,
    #[cfg(feature = "sync")]
    waiters: [Option<Waker>; 8],
    #[cfg(feature = "sync")]
    has_waiters: bool,
    #[cfg(all(feature = "sync", feature = "std"))]
    owner: Option<Owner>,
}

/// Transfer a prepared state out of its gate before calling external code.
pub(crate) struct State<T> {
    inner: super::Gate<Contents<T>>,
}

fn current_owner() -> Owner {
    #[cfg(all(feature = "sync", feature = "std"))]
    {
        std::thread::current().id()
    }
    #[cfg(not(all(feature = "sync", feature = "std")))]
    {
        Owner
    }
}

impl<T> State<T> {
    pub(crate) const EXTRA_BYTES: usize =
        core::mem::size_of::<Self>() - core::mem::size_of::<RefCell<Option<T>>>();

    pub(crate) fn new(value: T) -> Self {
        let inner = super::Gate::new(Contents {
            value: Some(value),
            #[cfg(feature = "sync")]
            waiters: core::array::from_fn(|_| None),
            #[cfg(feature = "sync")]
            has_waiters: false,
            #[cfg(all(feature = "sync", feature = "std"))]
            owner: None,
        });
        Self { inner }
    }

    fn metadata<R>(&self, body: impl FnOnce(&mut Contents<T>) -> R) -> Result<R, AccessError> {
        self.inner.with(body)
    }

    fn take(state: &mut Contents<T>, _owner: Owner) -> Result<T, AccessError> {
        let Some(value) = state.value.take() else {
            #[cfg(all(feature = "sync", feature = "std"))]
            if state.owner == Some(_owner) {
                return Err(AccessError::Reentrant);
            }
            return Err(AccessError::Busy);
        };
        #[cfg(all(feature = "sync", feature = "std"))]
        {
            state.owner = Some(_owner);
        }
        Ok(value)
    }

    pub(crate) fn try_take(&self) -> Result<Lease<'_, T>, AccessError> {
        let owner = current_owner();
        let value = self.metadata(|state| Self::take(state, owner))??;
        Ok(Lease {
            state: self,
            value: Some(value),
            _local: PhantomData,
        })
    }

    pub(crate) fn poll_take(
        &self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Lease<'_, T>, AccessError>> {
        match self.try_take() {
            Err(AccessError::Busy) => {}
            result => return Poll::Ready(result),
        }
        #[cfg(not(feature = "sync"))]
        {
            let _ = cx;
            Poll::Ready(Err(AccessError::Busy))
        }
        #[cfg(feature = "sync")]
        {
            let owner = current_owner();
            let mut incoming = Some(cx.waker().clone());
            let value = self.metadata(|state| match Self::take(state, owner) {
                Ok(value) => Ok(Some(value)),
                Err(AccessError::Busy) => {
                    if super::insert_waiter(&mut state.waiters, &mut incoming) {
                        state.has_waiters = true;
                        Ok(None)
                    } else {
                        Err(AccessError::Capacity)
                    }
                }
                Err(error) => Err(error),
            })??;
            match value {
                Some(value) => Poll::Ready(Ok(Lease {
                    state: self,
                    value: Some(value),
                    _local: PhantomData,
                })),
                None => Poll::Pending,
            }
        }
    }

    pub(crate) fn try_with<R>(&self, body: impl FnOnce(&mut T) -> R) -> Result<R, AccessError> {
        #[cfg(not(feature = "sync"))]
        {
            self.metadata(|state| state.value.as_mut().map(body).ok_or(AccessError::Busy))?
        }
        #[cfg(feature = "sync")]
        {
            let mut lease = self.try_take()?;
            Ok(body(&mut lease))
        }
    }

    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.inner
            .get_mut()
            .value
            .as_mut()
            .expect("exclusive state")
    }

    #[cfg(test)]
    pub(crate) fn metadata_available(&self) -> bool {
        self.metadata(|_| ()).is_ok()
    }
}

pub(crate) struct Lease<'a, T> {
    state: &'a State<T>,
    value: Option<T>,
    _local: PhantomData<*mut ()>,
}

impl<T> Deref for Lease<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("active state")
    }
}

impl<T> DerefMut for Lease<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("active state")
    }
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        let value = self.value.take();
        let wake = self
            .state
            .metadata(|state| {
                let old = core::mem::replace(&mut state.value, value);
                #[cfg(all(feature = "sync", feature = "std"))]
                {
                    state.owner = None;
                }
                #[cfg(feature = "sync")]
                {
                    let wake = state.has_waiters.then(|| {
                        state.has_waiters = false;
                        core::mem::replace(&mut state.waiters, core::array::from_fn(|_| None))
                    });
                    (old, wake)
                }
                #[cfg(not(feature = "sync"))]
                {
                    (old, ())
                }
            })
            .expect("return state outside its metadata gate");
        assert!(wake.0.is_none(), "state returned twice");
        #[cfg(feature = "sync")]
        if let Some(wakers) = wake.1 {
            for parent in wakers.into_iter().flatten() {
                parent.wake();
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/threading/state.rs"]
mod tests;
