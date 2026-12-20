//! Compact zero-allocation in-place sorting helpers for MCU code-size hygiene.
//!
//! `slice::sort_unstable*` monomorphizes Rust's driftsort (~3-6 KiB per
//! element/comparator pair on RV32IMC and Xtensa). Small fixed-capacity slices
//! use insertion sort directly, and variable-length internal slices use a
//! compact in-place heapsort with O(n log n) worst-case time and zero heap
//! allocation.

use core::cmp::Ordering;

use crate::ecs::Entity;

/// Stable O(n^2) in-place insertion sort for small slices (e.g. <= 32 items).
#[inline]
pub(crate) fn insertion_sort_by<T>(slice: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    for i in 1..slice.len() {
        let mut j = i;
        while j > 0 && cmp(&slice[j - 1], &slice[j]) == Ordering::Greater {
            slice.swap(j - 1, j);
            j -= 1;
        }
    }
}

/// Compact O(n log n) worst-case in-place sort (insertion sort for tiny slices,
/// sift-down heapsort otherwise). Zero heap allocations and tiny code footprint.
pub(crate) fn heapsort_by<T>(slice: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    let len = slice.len();
    if len <= 16 {
        insertion_sort_by(slice, cmp);
        return;
    }

    let mut start = len / 2;
    while start > 0 {
        start -= 1;
        sift_down(slice, start, len, &mut cmp);
    }

    let mut end = len;
    while end > 1 {
        end -= 1;
        slice.swap(0, end);
        sift_down(slice, 0, end, &mut cmp);
    }
}

fn sift_down<T>(
    slice: &mut [T],
    mut root: usize,
    end: usize,
    cmp: &mut impl FnMut(&T, &T) -> Ordering,
) {
    loop {
        let left = root * 2 + 1;
        if left >= end {
            break;
        }
        let mut largest = left;
        let right = left + 1;
        if right < end && cmp(&slice[right], &slice[left]) == Ordering::Greater {
            largest = right;
        }
        if cmp(&slice[largest], &slice[root]) != Ordering::Greater {
            break;
        }
        slice.swap(root, largest);
        root = largest;
    }
}

/// Single shared non-generic sort for `Entity` slices ordered by `(id, generation)`.
#[cold]
#[inline(never)]
pub(crate) fn sort_entities(entities: &mut [Entity]) {
    heapsort_by(entities, |a, b| {
        (a.id, a.generation).cmp(&(b.id, b.generation))
    });
}

#[cfg(test)]
#[path = "../../tests/unit/core/sort.rs"]
mod tests;
