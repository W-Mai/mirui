use core::ops::Range;

use crate::types::Fixed;
use crate::types::fixed::storage;

#[derive(Clone, Copy)]
pub(super) struct ItemGeometry {
    count: u32,
    extent: i64,
}

impl ItemGeometry {
    pub(super) fn new(count: u32, extent: Fixed) -> Option<Self> {
        let extent = i64::from(storage::to_i32(extent));
        if extent <= 0 || extent * i64::from(count) > i64::from(storage::to_i32(Fixed::MAX)) {
            return None;
        }
        Some(Self { count, extent })
    }

    pub(super) fn visible(self, offset: Fixed, viewport: Fixed) -> Range<u32> {
        let offset = i64::from(storage::to_i32(offset));
        let viewport = i64::from(storage::to_i32(viewport));
        let content = self.extent * i64::from(self.count);
        let start = offset.clamp(0, content);
        let end = (offset + viewport.max(0)).clamp(0, content);
        let first = (start / self.extent) as u32;
        if start >= end {
            return first..first;
        }
        first..((end + self.extent - 1) / self.extent) as u32
    }

    pub(super) fn retained(self, visible: Range<u32>, capacity: u32) -> Range<u32> {
        if visible.is_empty() {
            return visible;
        }
        const OVERSCAN: u32 = 2;
        let visible_count = visible.end - visible.start;
        let spare = capacity.saturating_sub(visible_count);
        let before = OVERSCAN.min(visible.start).min(spare);
        let after = OVERSCAN.min(self.count - visible.end).min(spare - before);
        visible.start - before..visible.start + visible_count.min(capacity) + after
    }

    pub(super) fn capacity(self, viewport: Fixed) -> u32 {
        let viewport = i64::from(storage::to_i32(viewport));
        if viewport <= 0 {
            return 0;
        }
        (((viewport + self.extent - 1) / self.extent + 5) as u32).min(self.count)
    }

    pub(super) fn position(self, index: u32) -> Fixed {
        debug_assert!(index <= self.count);
        Fixed::from_ratio(
            (self.extent * i64::from(index)) as i32,
            storage::to_i32(Fixed::ONE),
        )
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/ui/widgets/lazy_list/geometry.rs"]
mod tests;
