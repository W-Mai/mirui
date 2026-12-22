use alloc::alloc::{alloc, dealloc};
use core::alloc::Layout;
use core::mem::{MaybeUninit, align_of, size_of};
use core::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PayloadError {
    SizeOverflow,
    InvalidLayout,
    AllocationFailed,
    Capacity { required: usize, available: usize },
    Alignment { required: usize, available: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PayloadLayout {
    size: usize,
    alignment: usize,
}

impl PayloadLayout {
    pub(crate) const fn of<T>() -> Self {
        let size = size_of::<T>();
        Self {
            size,
            alignment: if size == 0 { 1 } else { align_of::<T>() },
        }
    }

    pub(crate) const fn required(self, used: usize) -> Result<(usize, usize), PayloadError> {
        if self.size == 0 {
            return Ok((0, 1));
        }
        let Some(offset) = align_up(used, self.alignment) else {
            return Err(PayloadError::SizeOverflow);
        };
        let Some(end) = offset.checked_add(self.size) else {
            return Err(PayloadError::SizeOverflow);
        };
        Ok((end, self.alignment))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PayloadRequirements {
    bytes: usize,
    count: usize,
    alignment_weight: usize,
    minimum_alignment: usize,
    maximum_alignment: usize,
}

impl PayloadRequirements {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: 0,
            count: 0,
            alignment_weight: 0,
            minimum_alignment: 1,
            maximum_alignment: 1,
        }
    }

    pub(crate) const fn include<T>(self, count: usize) -> Option<Self> {
        let layout = PayloadLayout::of::<T>();
        if count == 0 || layout.size == 0 {
            return Some(self);
        }
        let Some(bytes) = layout.size.checked_mul(count) else {
            return None;
        };
        let Some(weight) = layout.alignment.checked_mul(count) else {
            return None;
        };
        let Some(bytes) = self.bytes.checked_add(bytes) else {
            return None;
        };
        let Some(alignment_weight) = self.alignment_weight.checked_add(weight) else {
            return None;
        };
        let Some(total) = self.count.checked_add(count) else {
            return None;
        };
        let minimum_alignment = if self.count == 0 || layout.alignment < self.minimum_alignment {
            layout.alignment
        } else {
            self.minimum_alignment
        };
        let maximum_alignment = if layout.alignment > self.maximum_alignment {
            layout.alignment
        } else {
            self.maximum_alignment
        };
        Some(Self {
            bytes,
            count: total,
            alignment_weight,
            minimum_alignment,
            maximum_alignment,
        })
    }

    pub(crate) const fn limits(self) -> Option<(usize, usize)> {
        // Charge each alignment rise to the current item above the minimum,
        // or to the preceding item below the maximum; either bound covers every order.
        let Some(minimum_weight) = self.count.checked_mul(self.minimum_alignment) else {
            return None;
        };
        let Some(forward) = self.alignment_weight.checked_sub(minimum_weight) else {
            return None;
        };
        let padding = match self.count.checked_mul(self.maximum_alignment) {
            Some(maximum_weight) => {
                let Some(backward) = maximum_weight.checked_sub(self.alignment_weight) else {
                    return None;
                };
                if backward < forward {
                    backward
                } else {
                    forward
                }
            }
            None => forward,
        };
        let Some(bytes) = self.bytes.checked_add(padding) else {
            return None;
        };
        Some((bytes, self.maximum_alignment))
    }
}

/// Byte storage; the owning record queue consumes or drops every stored value.
pub(crate) struct PayloadArena {
    data: NonNull<MaybeUninit<u8>>,
    capacity: usize,
    alignment: usize,
    len: usize,
}

impl Default for PayloadArena {
    fn default() -> Self {
        Self {
            data: NonNull::dangling(),
            capacity: 0,
            alignment: 1,
            len: 0,
        }
    }
}

impl PayloadArena {
    pub(crate) fn required<T>(&self) -> Result<(usize, usize), PayloadError> {
        self.required_layout(PayloadLayout::of::<T>())
    }

    pub(crate) fn required_layout(
        &self,
        layout: PayloadLayout,
    ) -> Result<(usize, usize), PayloadError> {
        layout.required(self.len)
    }

    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    pub(crate) fn alignment(&self) -> usize {
        self.alignment
    }

    pub(crate) fn reserve(&mut self, bytes: usize, alignment: usize) -> Result<(), PayloadError> {
        Layout::from_size_align(bytes, alignment).map_err(|_| PayloadError::InvalidLayout)?;
        if bytes <= self.capacity && alignment <= self.alignment {
            return Ok(());
        }
        let capacity = bytes.max(self.capacity);
        let alignment = alignment.max(self.alignment);
        let layout = Layout::from_size_align(capacity, alignment)
            .map_err(|_| PayloadError::InvalidLayout)?;
        if capacity == 0 {
            return Ok(());
        }

        // SAFETY: layout is non-zero and valid.
        let allocation = unsafe { alloc(layout) };
        let data = NonNull::new(allocation.cast::<MaybeUninit<u8>>())
            .ok_or(PayloadError::AllocationFailed)?;
        if self.capacity != 0 {
            // SAFETY: both allocations cover len bytes, do not overlap, and
            // no payload references survive a reservation by the record queue.
            unsafe {
                core::ptr::copy_nonoverlapping(self.data.as_ptr(), data.as_ptr(), self.len);
                dealloc(
                    self.data.as_ptr().cast::<u8>(),
                    Layout::from_size_align_unchecked(self.capacity, self.alignment),
                );
            }
        }
        self.data = data;
        self.capacity = capacity;
        self.alignment = alignment;
        Ok(())
    }

    #[inline(never)]
    fn check_slot(&self, layout: PayloadLayout) -> Result<(usize, usize), PayloadError> {
        let (end, alignment) = layout.required(self.len)?;
        if layout.size == 0 {
            return Ok((0, 0));
        }
        if alignment > self.alignment {
            return Err(PayloadError::Alignment {
                required: alignment,
                available: self.alignment,
            });
        }
        if end > self.capacity {
            return Err(PayloadError::Capacity {
                required: end,
                available: self.capacity,
            });
        }
        Ok((end - layout.size, end))
    }

    pub(crate) fn try_store<T: 'static>(&mut self, value: T) -> Result<usize, (PayloadError, T)> {
        let (offset, end) = match self.check_slot(PayloadLayout::of::<T>()) {
            Ok(slot) => slot,
            Err(error) => return Err((error, value)),
        };
        if size_of::<T>() == 0 {
            // SAFETY: aligned dangling storage transfers ownership of a ZST.
            unsafe { NonNull::<T>::dangling().as_ptr().write(value) };
            return Ok(0);
        }
        // SAFETY: capacity and base/offset alignment were checked without
        // relocating the buffer. This slot has no previous live value.
        unsafe { self.data.as_ptr().add(offset).cast::<T>().write(value) };
        self.len = end;
        Ok(offset)
    }

    pub(crate) fn ptr(&mut self, offset: usize) -> *mut u8 {
        self.data.as_ptr().wrapping_add(offset).cast::<u8>()
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }
}

impl Drop for PayloadArena {
    fn drop(&mut self) {
        if self.capacity == 0 {
            return;
        }
        // SAFETY: the record owner already consumed/dropped all values.
        // This allocation was made with the same layout.
        unsafe {
            dealloc(
                self.data.as_ptr().cast::<u8>(),
                Layout::from_size_align_unchecked(self.capacity, self.alignment),
            );
        }
    }
}

const fn align_up(value: usize, alignment: usize) -> Option<usize> {
    match value.checked_add(alignment - 1) {
        Some(value) => Some(value & !(alignment - 1)),
        None => None,
    }
}

/// The pointer must hold one unread T paired with its owning record.
pub(crate) unsafe fn read_stored<T>(payload: *mut u8) -> T {
    if size_of::<T>() == 0 {
        // SAFETY: the caller owns one logical T and dangling is ZST-aligned.
        return unsafe { NonNull::<T>::dangling().as_ptr().read() };
    }
    // SAFETY: the caller supplies a live, aligned T and consumes it once.
    unsafe { payload.cast::<T>().read() }
}

/// The pointer must hold one unconsumed T paired with its owning record.
pub(crate) unsafe fn drop_stored<T>(payload: *mut u8) {
    if size_of::<T>() == 0 {
        // SAFETY: the caller owns one logical T.
        unsafe { NonNull::<T>::dangling().as_ptr().drop_in_place() };
    } else {
        // SAFETY: the caller supplies a live, aligned T and destroys it once.
        unsafe { payload.cast::<T>().drop_in_place() };
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ecs/payload.rs"]
mod tests;
