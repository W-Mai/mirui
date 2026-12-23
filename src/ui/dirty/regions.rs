use alloc::vec::Vec;

use super::math;
use crate::types::{Fixed, Rect};

pub(crate) struct RegionSet<const N: usize> {
    rects: [Rect; N],
    len: usize,
}

impl<const N: usize> RegionSet<N> {
    pub const fn new() -> Self {
        Self {
            rects: [Rect::ZERO; N],
            len: 0,
        }
    }

    pub fn as_slice(&self) -> &[Rect] {
        &self.rects[..self.len]
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn insert(&mut self, rect: Rect) {
        if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
            return;
        }
        let (x0, y0, x1, y1) = rect.pixel_bounds();
        let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
        assert!(N > 0);
        if self.len < N {
            self.rects[self.len] = rect;
            self.len += 1;
        } else {
            let get = |index| if index == N { rect } else { self.rects[index] };
            let pair = cheapest_pair(N + 1, get);
            self.rects[pair.0] = get(pair.0).union(&get(pair.1));
            if pair.1 != N {
                self.rects[pair.1] = rect;
            }
        }
        self.merge_rectangular_unions();
    }

    fn merge_rectangular_unions(&mut self) {
        'merge: loop {
            for left in 0..self.len {
                for right in left + 1..self.len {
                    if forms_rectangle(self.rects[left], self.rects[right]) {
                        self.rects[left] = self.rects[left].union(&self.rects[right]);
                        self.len -= 1;
                        self.rects[right] = self.rects[self.len];
                        continue 'merge;
                    }
                }
            }
            break;
        }
    }
}

pub(super) fn normalize(input: &mut Vec<Rect>, output: &mut Vec<Rect>) {
    output.resize(output.capacity(), Rect::ZERO);
    let len = normalize_into(input, output);
    output.truncate(len);
}

pub(super) fn normalize_into(input: &mut Vec<Rect>, output: &mut [Rect]) -> usize {
    assert!(!output.is_empty() || input.is_empty());
    let mut active = 0;
    for index in 0..input.len() {
        let rect = input[index];
        if rect.w > Fixed::ZERO && rect.h > Fixed::ZERO {
            let (x0, y0, x1, y1) = rect.pixel_bounds();
            input[active] = Rect::new(x0, y0, x1 - x0, y1 - y0);
            active += 1;
        }
    }
    // Each retry removes at least one active rectangle, so at most `input.len() - 1`
    // passes can run before `active <= 1`.
    for _ in 1..input.len() {
        if active <= 1 {
            break;
        }
        crate::core::sort::insertion_sort_by(&mut input[..active], |a, b| {
            (a.x, a.y, a.w, a.h).cmp(&(b.x, b.y, b.w, b.h))
        });
        if let Some(len) = scan_bands(&input[..active], output) {
            input.clear();
            return len;
        }
        let (left, right) = cheapest_pair(active, |index| input[index]);
        let other = input[right];
        active -= 1;
        if right < active {
            input[right] = input[active];
        }
        input[left] = input[left].union(&other);
    }
    if active == 1 {
        output[0] = input[0];
    }
    input.clear();
    active
}

fn scan_bands(input: &[Rect], output: &mut [Rect]) -> Option<usize> {
    let mut len = 0;
    let Some(first) = input.first() else {
        return Some(0);
    };
    let mut top = first.y;
    for rect in &input[1..] {
        top = top.min(rect.y);
    }
    while let Some(bottom) = next_band_bottom(input, top) {
        let mut cursor = None;
        while let Some((left, right)) = merged_interval(input, top, bottom, cursor) {
            let rect = Rect {
                x: left,
                y: top,
                w: right - left,
                h: bottom - top,
            };
            let mut merged = false;
            for previous in &mut output[..len] {
                if previous.x == rect.x && previous.w == rect.w && previous.y + previous.h == top {
                    previous.h += rect.h;
                    merged = true;
                    break;
                }
            }
            if !merged {
                if len < output.len() {
                    output[len] = rect;
                    len += 1;
                } else {
                    return None;
                }
            }
            cursor = Some(right);
        }
        top = bottom;
    }
    Some(len)
}

fn next_band_bottom(input: &[Rect], top: Fixed) -> Option<Fixed> {
    let mut bottom: Option<Fixed> = None;
    for rect in input {
        let y0 = rect.y;
        if y0 > top && bottom.is_none_or(|cur| y0 < cur) {
            bottom = Some(y0);
        }
        let y1 = rect.y + rect.h;
        if y1 > top && bottom.is_none_or(|cur| y1 < cur) {
            bottom = Some(y1);
        }
    }
    bottom
}

fn merged_interval(
    input: &[Rect],
    top: Fixed,
    bottom: Fixed,
    after: Option<Fixed>,
) -> Option<(Fixed, Fixed)> {
    let mut interval = None;
    // Input is ordered by x, so a gap cannot be bridged by a later entry.
    for rect in input {
        let end = rect.x + rect.w;
        if rect.y > top || rect.y + rect.h < bottom || after.is_some_and(|after| end <= after) {
            continue;
        }
        match &mut interval {
            None => interval = Some((rect.x, end)),
            Some((_, right)) if rect.x <= *right => *right = (*right).max(end),
            Some(_) => break,
        }
    }
    interval
}

fn cheapest_pair(count: usize, get: impl Fn(usize) -> Rect) -> (usize, usize) {
    if count <= 2 {
        return (0, 1);
    }
    let mut best = (0, 1);
    let mut cost = u64::MAX;
    for left in 0..count {
        for right in left + 1..count {
            let a = get(left);
            let b = get(right);
            let extra = merge_cost(a, b);
            if extra < cost {
                cost = extra;
                best = (left, right);
            }
        }
    }
    best
}

// RegionSet entries are nonempty and pixel-aligned.
fn forms_rectangle(a: Rect, b: Rect) -> bool {
    math::rect_forms_rectangle_i32(a.pixel_bounds(), b.pixel_bounds())
}

fn merge_cost(a: Rect, b: Rect) -> u64 {
    math::rect_merge_cost_i32(a.pixel_bounds(), b.pixel_bounds())
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/dirty/regions.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/dirty/regions.rs"]
mod kani_proofs;
