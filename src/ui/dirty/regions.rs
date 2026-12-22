use alloc::vec::Vec;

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
    input.retain(|rect| rect.w > Fixed::ZERO && rect.h > Fixed::ZERO);
    for rect in input.iter_mut() {
        let (x0, y0, x1, y1) = rect.pixel_bounds();
        *rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
    }
    loop {
        for index in 1..input.len() {
            let key = |rect: Rect| (rect.x, rect.y, rect.w, rect.h);
            let mut cursor = index;
            while cursor > 0 && key(input[cursor]) < key(input[cursor - 1]) {
                input.swap(cursor, cursor - 1);
                cursor -= 1;
            }
        }
        if let Some(len) = scan_bands(input, output) {
            input.clear();
            return len;
        }
        // Each retry removes an input rectangle, so bounded output always terminates.
        let (left, right) = cheapest_pair(input.len(), |index| input[index]);
        let other = input.swap_remove(right);
        input[left] = input[left].union(&other);
    }
}

fn scan_bands(input: &[Rect], output: &mut [Rect]) -> Option<usize> {
    let mut len = 0;
    let Some(mut top) = input.iter().map(|rect| rect.y).min() else {
        return Some(0);
    };
    while let Some(bottom) = input
        .iter()
        .flat_map(|rect| [rect.y, rect.y + rect.h])
        .filter(|&edge| edge > top)
        .min()
    {
        let mut cursor = None;
        while let Some((left, right)) = merged_interval(input, top, bottom, cursor) {
            let rect = Rect {
                x: left,
                y: top,
                w: right - left,
                h: bottom - top,
            };
            if let Some(previous) = output[..len].iter_mut().find(|previous| {
                previous.x == rect.x && previous.w == rect.w && previous.y + previous.h == top
            }) {
                previous.h += rect.h;
            } else if len < output.len() {
                output[len] = rect;
                len += 1;
            } else {
                return None;
            }
            cursor = Some(right);
        }
        top = bottom;
    }
    Some(len)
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
    let ax = a.x + a.w;
    let ay = a.y + a.h;
    let bx = b.x + b.w;
    let by = b.y + b.h;
    (a.x <= b.x && ax >= bx && a.y <= b.y && ay >= by)
        || (b.x <= a.x && bx >= ax && b.y <= a.y && by >= ay)
        || (a.x == b.x && a.w == b.w && a.y <= by && b.y <= ay)
        || (a.y == b.y && a.h == b.h && a.x <= bx && b.x <= ax)
}

fn merge_cost(a: Rect, b: Rect) -> u64 {
    area(a.union(&b)) + a.intersect(&b).map_or(0, area) - area(a) - area(b)
}

fn area(rect: Rect) -> u64 {
    // `Fixed::to_int()` is bounded to 24 signed bits (span <= 2^24),
    // so pixel area is at most 2^48 and fits cleanly in u64 without __multi3.
    let (x0, y0, x1, y1) = rect.pixel_bounds();
    (i64::from(x1) - i64::from(x0)).max(0) as u64 * (i64::from(y1) - i64::from(y0)).max(0) as u64
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/dirty/regions.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/dirty/regions.rs"]
mod kani_proofs;
