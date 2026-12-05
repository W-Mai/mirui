//! Fixed-capacity vector stored inline, without heap allocation.

use core::fmt;
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};

/// A vector of at most `N` elements stored inline (stack or static memory).
///
/// Pushing past the capacity returns the rejected value instead of
/// allocating. Dynamic modules use the same type with the same layout: one
/// length slot followed by `N` element slots.
pub struct BoundedVec<T, const N: usize> {
    len: usize,
    items: [MaybeUninit<T>; N],
}

#[mirui::native]
impl<T, const N: usize> BoundedVec<T, N> {
    pub const fn new() -> Self {
        Self {
            len: 0,
            items: [const { MaybeUninit::uninit() }; N],
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn capacity(&self) -> usize {
        N
    }

    pub const fn is_full(&self) -> bool {
        self.len == N
    }

    /// Append `value`, or hand it back when the vector is full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let Some(slot) = self.items.get_mut(self.len) else {
            return Err(value);
        };
        slot.write(value);
        self.len += 1;
        Ok(())
    }

    #[native(no_panic = "the slot index is the lowered length, below N")]
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: slots below the old length are initialized; the length
        // was lowered first, so the slot is read exactly once.
        Some(unsafe { self.items[self.len].assume_init_read() })
    }

    /// Insert at `index`, shifting later elements right. Hands `value` back
    /// when full.
    ///
    /// # Panics
    ///
    /// When `index > len`.
    #[native(check = "index <= self.len()", trap = OutOfBounds)]
    pub fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        assert!(index <= self.len, "insertion index out of bounds");
        if self.len == N {
            return Err(value);
        }
        self.items[index..=self.len].rotate_right(1);
        self.items[index].write(value);
        self.len += 1;
        Ok(())
    }

    /// Remove and return the element at `index`, shifting later elements left.
    ///
    /// # Panics
    ///
    /// When `index >= len`.
    #[native(check = "index < self.len()", trap = OutOfBounds)]
    pub fn remove(&mut self, index: usize) -> T {
        assert!(index < self.len, "removal index out of bounds");
        // SAFETY: `index < len`, so the slot is initialized; it is moved out
        // and then rotated past the new length.
        let value = unsafe { self.items[index].assume_init_read() };
        self.items[index..self.len].rotate_left(1);
        self.len -= 1;
        value
    }

    /// Remove the element at `index` by moving the last element into its place.
    ///
    /// # Panics
    ///
    /// When `index >= len`.
    #[native(check = "index < self.len()", trap = OutOfBounds)]
    pub fn swap_remove(&mut self, index: usize) -> T {
        assert!(index < self.len, "removal index out of bounds");
        self.items.swap(index, self.len - 1);
        self.pop().expect("non-empty")
    }

    pub fn truncate(&mut self, len: usize) {
        while self.len > len {
            drop(self.pop());
        }
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Keep only the elements for which `keep` returns `true`, in order.
    #[native(no_panic = "both indices stay below the length, which is at most N")]
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let len = self.len;
        // A panicking `keep` leaks the rest instead of double-dropping.
        self.len = 0;
        let mut kept = 0;
        for i in 0..len {
            // SAFETY: `i < len`; every slot is visited once and either moved
            // down to `kept` or dropped.
            let value = unsafe { self.items[i].assume_init_read() };
            if keep(&value) {
                self.items[kept].write(value);
                kept += 1;
            }
        }
        self.len = kept;
    }

    #[native(skip)]
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` slots are initialized.
        unsafe { core::slice::from_raw_parts(self.items.as_ptr().cast(), self.len) }
    }

    #[native(skip)]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: the first `len` slots are initialized.
        unsafe { core::slice::from_raw_parts_mut(self.items.as_mut_ptr().cast(), self.len) }
    }

    #[native(skip)]
    pub fn iter(&self) -> core::slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    #[native(skip)]
    pub fn iter_mut(&mut self) -> core::slice::IterMut<'_, T> {
        self.as_mut_slice().iter_mut()
    }
}

impl<T, const N: usize> Drop for BoundedVec<T, N> {
    fn drop(&mut self) {
        self.clear();
    }
}

impl<T, const N: usize> Default for BoundedVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone, const N: usize> Clone for BoundedVec<T, N> {
    fn clone(&self) -> Self {
        let mut out = Self::new();
        for item in self.iter() {
            let _ = out.push(item.clone());
        }
        out
    }
}

impl<T, const N: usize> Deref for BoundedVec<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, const N: usize> DerefMut for BoundedVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T: PartialEq, const N: usize> PartialEq for BoundedVec<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq, const N: usize> Eq for BoundedVec<T, N> {}

impl<T: fmt::Debug, const N: usize> fmt::Debug for BoundedVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a BoundedVec<T, N> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T, const N: usize> FromIterator<T> for BoundedVec<T, N> {
    /// Collects up to `N` elements; later elements are dropped.
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut out = Self::new();
        for item in iter.into_iter().take(N) {
            let _ = out.push(item);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::BoundedVec;
    use alloc::rc::Rc;

    #[test]
    fn push_pop_insert_remove_retain() {
        let mut v: BoundedVec<i32, 4> = BoundedVec::new();
        assert!(v.push(1).is_ok());
        assert!(v.push(3).is_ok());
        assert!(v.insert(1, 2).is_ok());
        assert_eq!(&v[..], &[1, 2, 3]);
        assert!(v.push(4).is_ok());
        assert_eq!(v.push(5), Err(5));
        assert_eq!(v.insert(0, 0), Err(0));
        assert_eq!(v.remove(0), 1);
        v.retain(|x| x % 2 == 0);
        assert_eq!(&v[..], &[2, 4]);
        assert_eq!(v.pop(), Some(4));
        v[0] = 7;
        assert_eq!(v.iter().copied().sum::<i32>(), 7);
        v.clear();
        assert!(v.is_empty());
    }

    #[test]
    fn drops_every_live_element_once() {
        let marker = Rc::new(());
        {
            let mut v: BoundedVec<Rc<()>, 3> = BoundedVec::new();
            for _ in 0..3 {
                assert!(v.push(marker.clone()).is_ok());
            }
            drop(v.swap_remove(0));
            v.retain(|_| false);
            assert!(v.push(marker.clone()).is_ok());
            let copy = v.clone();
            assert_eq!(Rc::strong_count(&marker), 3);
            drop(copy);
        }
        assert_eq!(Rc::strong_count(&marker), 1);
    }
}
