use crate::core::threading::Shared as EntryRcImpl;

pub(crate) type EntryRc<V> = EntryRcImpl<CacheEntry<V>>;

#[cfg(not(feature = "sync"))]
pub(crate) type InvalidFlag = core::cell::Cell<bool>;
#[cfg(feature = "sync")]
pub(crate) type InvalidFlag = core::sync::atomic::AtomicBool;

pub struct CacheEntry<V> {
    pub(crate) payload: V,
    pub(crate) is_invalid: InvalidFlag,
}

impl<V> CacheEntry<V> {
    pub(crate) fn new(payload: V) -> Self {
        Self {
            payload,
            #[cfg(not(feature = "sync"))]
            is_invalid: core::cell::Cell::new(false),
            #[cfg(feature = "sync")]
            is_invalid: core::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(crate) fn invalid_get(&self) -> bool {
        #[cfg(not(feature = "sync"))]
        {
            self.is_invalid.get()
        }
        // Relaxed is enough — the flag is a pure status bit; nothing else
        // is published by setting it (V's lifetime is governed by Rc/Arc).
        #[cfg(feature = "sync")]
        {
            self.is_invalid.load(core::sync::atomic::Ordering::Relaxed)
        }
    }

    pub(crate) fn invalid_set(&self, v: bool) {
        #[cfg(not(feature = "sync"))]
        {
            self.is_invalid.set(v);
        }
        #[cfg(feature = "sync")]
        {
            self.is_invalid
                .store(v, core::sync::atomic::Ordering::Relaxed);
        }
    }
}

#[mirui::native(opaque)]
pub struct Handle<V> {
    pub(crate) inner: EntryRc<V>,
}

#[mirui::native]
impl<V> Handle<V> {
    /// Retain an owned value independently of a cache index.
    pub fn new(payload: V) -> Self {
        Self {
            inner: EntryRcImpl::new(CacheEntry::new(payload)),
        }
    }

    #[native(skip)]
    pub fn get(&self) -> &V {
        &self.inner.payload
    }

    pub fn is_invalid(&self) -> bool {
        self.inner.invalid_get()
    }

    pub fn ref_count(&self) -> usize {
        EntryRcImpl::strong_count(&self.inner)
    }

    /// Whether both handles retain the same cache entry.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        EntryRcImpl::ptr_eq(&self.inner, &other.inner)
    }

    /// Recover the value when this is its only remaining owner.
    /// Returns the original handle when another owner still retains the entry.
    pub fn try_unwrap(self) -> Result<V, Self> {
        EntryRcImpl::try_unwrap(self.inner)
            .map(|entry| entry.payload)
            .map_err(|inner| Self { inner })
    }

    /// Exclusive storage access is possible only after the cache and every reader release their handles.
    pub(crate) fn get_mut(&mut self) -> Option<&mut V> {
        EntryRcImpl::get_mut(&mut self.inner).map(|entry| &mut entry.payload)
    }
}

impl<V> core::ops::Deref for Handle<V> {
    type Target = V;
    fn deref(&self) -> &V {
        &self.inner.payload
    }
}

impl<V> AsRef<V> for Handle<V> {
    fn as_ref(&self) -> &V {
        self.get()
    }
}

#[mirui::native(name = "Clone_for_Handle")]
impl<V> Clone for Handle<V> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<V: core::fmt::Debug> core::fmt::Debug for Handle<V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Handle")
            .field("payload", &self.inner.payload)
            .field("is_invalid", &self.is_invalid())
            .field("ref_count", &self.ref_count())
            .finish()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/cache/handle.rs"]
mod tests;
