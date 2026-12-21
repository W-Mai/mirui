use super::PhysicalDamage;
use crate::types::PhysicalRect;
use crate::ui::render_system::DIRTY_PLAN_RECT_CAPACITY;

struct Merge {
    bounds: PhysicalRect,
    members: usize,
    count: usize,
    original_area: u32,
    extra_area: u32,
}

impl PhysicalDamage {
    pub(super) fn coalesce_redraw(&mut self) {
        const { assert!(DIRTY_PLAN_RECT_CAPACITY <= usize::BITS as usize) };
        if self.len < 2 {
            return;
        }
        crate::core::sort::insertion_sort_by(&mut self.rects[..self.len], |a, b| {
            (a.y(), a.x(), a.height(), a.width()).cmp(&(b.y(), b.x(), b.height(), b.width()))
        });
        let mut original = [0; DIRTY_PLAN_RECT_CAPACITY];
        for (dst, rect) in original.iter_mut().zip(self.as_slice()) {
            *dst = area(*rect);
        }
        while self.len > 1 {
            let all = self.as_slice().iter().copied().reduce(union).unwrap();
            let mut best = self.merge_candidate(all, &original);
            for left in 0..self.len {
                for right in left + 1..self.len {
                    let bounds = union(self.rects[left], self.rects[right]);
                    if let Some(candidate) = self.merge_candidate(bounds, &original)
                        && best.as_ref().is_none_or(|best| {
                            u64::from(candidate.extra_area) * ((best.count - 1) as u64)
                                < u64::from(best.extra_area) * ((candidate.count - 1) as u64)
                        })
                    {
                        best = Some(candidate);
                    }
                }
            }
            let Some(best) = best else { break };
            let mut kept = 0;
            for index in 0..self.len {
                if best.members & (1 << index) == 0 {
                    self.rects[kept] = self.rects[index];
                    original[kept] = original[index];
                    kept += 1;
                }
            }
            self.rects[kept] = best.bounds;
            original[kept] = best.original_area;
            self.len = kept + 1;
            // Retained entries are already sorted; insert the merged entry in order.
            while kept > 0 {
                let key = |r: PhysicalRect| (r.y(), r.x(), r.height(), r.width());
                if key(self.rects[kept - 1]) <= key(self.rects[kept]) {
                    break;
                }
                self.rects.swap(kept - 1, kept);
                original.swap(kept - 1, kept);
                kept -= 1;
            }
        }
    }

    fn merge_candidate(
        &self,
        bounds: PhysicalRect,
        original: &[u32; DIRTY_PLAN_RECT_CAPACITY],
    ) -> Option<Merge> {
        let mut candidate = Merge {
            bounds,
            members: 0,
            count: 0,
            original_area: 0,
            extra_area: area(bounds),
        };
        for (index, rect) in self.as_slice().iter().copied().enumerate() {
            // Entries are ordered by top edge throughout coalescing.
            if rect.y() >= bounds.bottom() {
                break;
            }
            if rect.right() <= bounds.x()
                || rect.x() >= bounds.right()
                || rect.bottom() <= bounds.y()
            {
                continue;
            }
            if rect.x() < bounds.x()
                || rect.right() > bounds.right()
                || rect.y() < bounds.y()
                || rect.bottom() > bounds.bottom()
            {
                return None;
            }
            candidate.members |= 1 << index;
            candidate.count += 1;
            candidate.original_area += original[index];
            candidate.extra_area -= area(rect);
        }
        (candidate.count > 1
            && u64::from(area(bounds)) * 2 <= u64::from(candidate.original_area) * 3)
            .then_some(candidate)
    }
}

fn area(rect: PhysicalRect) -> u32 {
    // Disjoint target-clipped rectangles fit one u16-by-u16 pixel plane.
    // Area sums fit u32; budget and score products are widened at comparison.
    u32::from(rect.width()) * u32::from(rect.height())
}

fn union(a: PhysicalRect, b: PhysicalRect) -> PhysicalRect {
    let left = a.x().min(b.x());
    let top = a.y().min(b.y());
    PhysicalRect::new(
        left,
        top,
        a.right().max(b.right()) - left,
        a.bottom().max(b.bottom()) - top,
    )
    .expect("union of target-clipped rectangles")
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/dirty/physical.rs"]
mod tests;
