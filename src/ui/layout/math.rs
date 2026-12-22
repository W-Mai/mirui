//! Pure integer Q24.8 layout math kernels shared by `flex` and verified
//! unboundedly by Verus (`proofs/verus/ui/layout/math.rs`).

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Pure representation of flex main-axis space distribution modes.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JustifyMode {
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Pure representation of flex cross-axis alignment modes.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlignMode {
    FlexStart,
    FlexEnd,
    Center,
    Stretch,
}

/// Resolve non-negative `(min, max)` bounds in raw Q24.8 bits with CSS
/// `min`-wins-over-`max` precedence.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret.0 == verus_proofs::spec_min_bound(min),
            ret.1 == verus_proofs::spec_max_bound(min, max),
            ret.0 >= 0,
            match ret.1 {
                Some(mx) => mx >= ret.0,
                None => true,
            },
))]
#[inline]
pub(crate) const fn constrain_bounds_bits(
    min: Option<i32>,
    max: Option<i32>,
) -> (i32, Option<i32>) {
    let min_v = match min {
        Some(v) if v > 0 => v,
        _ => 0,
    };
    let max_v = match max {
        Some(v) => Some(if v > min_v { v } else { min_v }),
        None => None,
    };
    (min_v, max_v)
}

/// Clamp a raw Q24.8 size into `[min, max]` with `min >= 0` and `min`-wins-over-`max`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == verus_proofs::spec_constrain(size, min, max),
            ret >= 0,
            ret >= verus_proofs::spec_min_bound(min),
            match verus_proofs::spec_max_bound(min, max) {
                Some(mx) => ret <= mx,
                None => true,
            },
            (size >= verus_proofs::spec_min_bound(min)
                && match verus_proofs::spec_max_bound(min, max) {
                    Some(mx) => size <= mx,
                    None => true,
                }) ==> ret == size,
))]
#[inline]
pub(crate) const fn constrain_bits(size: i32, min: Option<i32>, max: Option<i32>) -> i32 {
    let (min_v, max_v) = constrain_bounds_bits(min, max);
    let capped = match max_v {
        Some(mx) => {
            if size < mx {
                size
            } else {
                mx
            }
        }
        None => size,
    };
    if capped > min_v { capped } else { min_v }
}

/// Distribute non-negative `free_bits` across `item_count` items on the main axis.
///
/// Returns `(leading_offset_bits, inter_item_gap_bits)`.
/// Safe for every `free_bits >= 0` and every `item_count: usize` (unbounded),
/// using only 32-bit division so embedded MCUs avoid 64-bit software division.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            free_bits >= 0,
        ensures
            ret.0 >= 0,
            ret.1 >= 0,
            item_count <= 1 ==> ret.0 <= free_bits,
            item_count > 1 ==> (ret.0 as int) + (ret.1 as int) * ((item_count - 1) as int) <= free_bits as int,
            match mode {
                JustifyMode::FlexStart => ret.0 == 0 && ret.1 == 0,
                JustifyMode::FlexEnd => ret.0 == free_bits && ret.1 == 0,
                JustifyMode::Center => {
                    ret.1 == 0
                        && 0 <= (free_bits as int) - 2 * (ret.0 as int)
                        && (free_bits as int) - 2 * (ret.0 as int) <= 1
                },
                JustifyMode::SpaceBetween => {
                    if item_count > 1 {
                        let gaps = (item_count - 1) as int;
                        ret.0 == 0
                            && 0 <= (free_bits as int) - (ret.1 as int) * gaps
                            && (free_bits as int) - (ret.1 as int) * gaps < gaps
                    } else {
                        ret.0 == 0 && ret.1 == 0
                    }
                },
                JustifyMode::SpaceAround => {
                    if item_count > 0 {
                        let n = item_count as int;
                        2 * (ret.0 as int) <= ret.1 as int
                            && 2 * (ret.0 as int) + (ret.1 as int) * (n - 1) <= free_bits as int
                            && 0 <= (free_bits as int) - (ret.1 as int) * n
                            && (free_bits as int) - (ret.1 as int) * n < n
                    } else {
                        ret.0 == 0 && ret.1 == 0
                    }
                },
                JustifyMode::SpaceEvenly => {
                    let slots = (item_count as int) + 1;
                    ret.0 == ret.1
                        && 0 <= (free_bits as int) - (ret.1 as int) * slots
                        && (free_bits as int) - (ret.1 as int) * slots < slots
                },
            },
))]
#[inline]
pub(crate) const fn justify_spacing_bits(
    mode: JustifyMode,
    free_bits: i32,
    item_count: usize,
) -> (i32, i32) {
    match mode {
        JustifyMode::FlexStart => (0, 0),
        JustifyMode::FlexEnd => (free_bits, 0),
        JustifyMode::Center => (free_bits / 2, 0),
        JustifyMode::SpaceBetween => {
            if item_count > 1 {
                let gaps = item_count - 1;
                let gap = if gaps > i32::MAX as usize {
                    0
                } else {
                    free_bits / (gaps as i32)
                };
                #[cfg(verus_keep_ghost)]
                proof! {
                    verus_proofs::lemma_justify_div_bound(free_bits as int, gaps as int, gap as int);
                }
                (0, gap)
            } else {
                (0, 0)
            }
        }
        JustifyMode::SpaceAround => {
            if item_count > 0 {
                let gap = if item_count > i32::MAX as usize {
                    0
                } else {
                    free_bits / (item_count as i32)
                };
                let offset = gap / 2;
                #[cfg(verus_keep_ghost)]
                proof! {
                    verus_proofs::lemma_justify_space_around(
                        free_bits as int,
                        item_count as int,
                        gap as int,
                        offset as int,
                    );
                }
                (offset, gap)
            } else {
                (0, 0)
            }
        }
        JustifyMode::SpaceEvenly => {
            let gap = if item_count >= i32::MAX as usize {
                0
            } else {
                free_bits / ((item_count as i32) + 1)
            };
            #[cfg(verus_keep_ghost)]
            proof! {
                verus_proofs::lemma_justify_space_evenly(
                    free_bits as int,
                    item_count as int,
                    gap as int,
                );
            }
            (gap, gap)
        }
    }
}

/// Compute cross-axis offset in raw Q24.8 bits for an item inside a line.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            line_cross_bits >= 0,
            item_cross_bits >= 0,
        ensures
            match mode {
                AlignMode::FlexStart | AlignMode::Stretch => ret == 0,
                AlignMode::FlexEnd => ret as int == (line_cross_bits as int) - (item_cross_bits as int),
                AlignMode::Center => {
                    let diff = (line_cross_bits as int) - (item_cross_bits as int);
                    item_cross_bits <= line_cross_bits ==> (
                        0 <= ret
                            && (ret as int) + (item_cross_bits as int) <= line_cross_bits as int
                            && 0 <= diff - 2 * (ret as int)
                            && diff - 2 * (ret as int) <= 1
                    )
                },
            },
            item_cross_bits <= line_cross_bits ==> (
                0 <= ret && (ret as int) + (item_cross_bits as int) <= line_cross_bits as int
            ),
))]
#[inline]
pub(crate) const fn align_offset_bits(
    mode: AlignMode,
    line_cross_bits: i32,
    item_cross_bits: i32,
) -> i32 {
    match mode {
        AlignMode::FlexStart | AlignMode::Stretch => 0,
        AlignMode::FlexEnd => line_cross_bits - item_cross_bits,
        AlignMode::Center => (line_cross_bits - item_cross_bits) / 2,
    }
}

/// Choose which violated-item bitmask to freeze during one CSS Flexbox §9.7 pass.
///
/// Only the majority-violation direction is frozen (`violation > 0` freezes
/// `min`-violators; `violation < 0` freezes `max`-violators), guaranteeing that
/// every frozen item is identically clamped in the global water-filling optimum.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            violation > 0 ==> ret == min_violated,
            violation < 0 ==> ret == max_violated,
            violation == 0 ==> ret == 0,
))]
#[inline]
pub(crate) const fn select_freeze_mask(
    violation: i64,
    min_violated: u64,
    max_violated: u64,
) -> u64 {
    if violation > 0 {
        min_violated
    } else if violation < 0 {
        max_violated
    } else {
        0
    }
}

/// Exact rational floor test for flex-shrink water-filling:
/// `active_reduction / active_weight >= reducible / weight`.
///
/// Uses cross-multiplied `i64` arithmetic instead of a truncated Q24.8 ratio,
/// avoiding division in the shrink solver loop and preventing precision loss
/// that would otherwise leave a flex container overflowing.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            active_reduction_bits >= 0,
            active_weight_bits > 0,
            reducible_bits >= 0,
            weight_bits >= 0,
        ensures
            ret == ((active_reduction_bits as int) * (weight_bits as int)
                >= (reducible_bits as int) * (active_weight_bits as int)),
))]
#[inline]
pub(crate) const fn shrink_hits_floor(
    active_reduction_bits: i32,
    active_weight_bits: i32,
    reducible_bits: i32,
    weight_bits: i32,
) -> bool {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_nonneg_i32_mul_fits_i64(active_reduction_bits, weight_bits);
        verus_proofs::lemma_nonneg_i32_mul_fits_i64(reducible_bits, active_weight_bits);
    }
    (active_reduction_bits as i64) * (weight_bits as i64)
        >= (reducible_bits as i64) * (active_weight_bits as i64)
}

/// Overflow-free proportional share `floor(total * weight / total_weight)` in raw Q24.8 bits.
///
/// Safe for every `total >= 0` and `0 <= weight <= total_weight` (`total_weight > 0`)
/// without shifting left into `Fixed64`, avoiding intermediate `i64` overflow.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            total_bits >= 0,
            weight_bits >= 0,
            total_weight_bits > 0,
            weight_bits <= total_weight_bits,
        ensures
            0 <= ret && ret <= total_bits,
            ret as int == ((total_bits as int) * (weight_bits as int)) / (total_weight_bits as int),
))]
#[inline]
pub(crate) const fn proportional_bits(
    total_bits: i32,
    weight_bits: i32,
    total_weight_bits: i32,
) -> i32 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_proportional_bits_bounds(total_bits, weight_bits, total_weight_bits);
    }
    (((total_bits as i64) * (weight_bits as i64)) / (total_weight_bits as i64)) as i32
}

#[cfg(verus_keep_ghost)]
#[path = "../../../proofs/verus/ui/layout/math.rs"]
mod verus_proofs;
