//! Shared pure Q24.8 track specification and water-filling column solver.
//!
//! Used by both [`Grid`](crate::ui::widgets::Grid) and [`Table`](crate::ui::widgets::Table)
//! so column sizing, percentage clamping, and proportional water-filling share one
//! allocation-free fixed-point implementation.

use crate::types::Fixed;

/// Column sizing track for [`Grid`](crate::ui::widgets::Grid).
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Track {
    /// Fixed logical width in pixels.
    Fixed(Fixed),
    /// Percentage (`0..=100`) of the container's available width.
    Percent(Fixed),
    /// Size to the natural width of single-column items in this column.
    Auto,
    /// Proportional share of remaining space (`weight >= 0`, clamped to `min`
    /// and optional `max` when `max > 0`).
    Flex {
        weight: Fixed,
        min: Fixed,
        max: Fixed,
    },
    /// Repeat as many equal-width columns of at least `min` (and at most `max`
    /// when `max > 0`) as fit inside the container width.
    Adaptive { min: Fixed, max: Fixed },
}

const _: () = assert!(core::mem::size_of::<Track>() == 16);

#[mirui::native]
impl Track {
    /// Fixed pixel track: `Track::fixed(80)`.
    #[inline]
    pub const fn fixed(px: i32) -> Self {
        Self::Fixed(Fixed::from_int(px))
    }

    /// Fixed pixel track from a fractional `Fixed` value.
    #[inline]
    pub const fn fixed_val(px: Fixed) -> Self {
        Self::Fixed(px)
    }

    /// Percentage track (`0..=100`): `Track::pct(25)`.
    #[inline]
    pub const fn pct(percent: i32) -> Self {
        Self::Percent(Fixed::from_int(percent))
    }

    /// Percentage track from a fractional `Fixed` value.
    #[inline]
    pub const fn pct_val(percent: Fixed) -> Self {
        Self::Percent(percent)
    }

    /// Content-sized column track: `Track::auto()`.
    #[inline]
    pub const fn auto() -> Self {
        Self::Auto
    }

    /// Proportional flexible track: `Track::flex(1)`.
    #[inline]
    pub const fn flex(weight: i32) -> Self {
        Self::Flex {
            weight: Fixed::from_int(weight),
            min: Fixed::ZERO,
            max: Fixed::ZERO,
        }
    }

    /// Proportional flexible track with a fractional `Fixed` weight.
    #[inline]
    pub const fn flex_val(weight: Fixed) -> Self {
        Self::Flex {
            weight,
            min: Fixed::ZERO,
            max: Fixed::ZERO,
        }
    }

    /// Equal-weight flexible track clamped to `[min, max]` pixels (`max <= 0` = unbounded).
    #[inline]
    pub const fn flex_range(min: i32, max: i32) -> Self {
        Self::Flex {
            weight: Fixed::ONE,
            min: Fixed::from_int(min),
            max: Fixed::from_int(max),
        }
    }

    /// Weighted flexible track with explicit `Fixed` `min`/`max` bounds (`max <= 0` = unbounded).
    #[inline]
    pub const fn flex_bounds(weight: Fixed, min: Fixed, max: Fixed) -> Self {
        Self::Flex { weight, min, max }
    }

    /// Repeat as many equal-width columns of at least `min` pixels as fit inside the grid.
    #[inline]
    pub const fn adaptive(min: i32) -> Self {
        Self::Adaptive {
            min: Fixed::from_int(min),
            max: Fixed::ZERO,
        }
    }

    /// Repeat as many equal-width columns in `[min, max]` pixels as fit inside the grid.
    #[inline]
    pub const fn adaptive_range(min: i32, max: i32) -> Self {
        Self::Adaptive {
            min: Fixed::from_int(min),
            max: Fixed::from_int(max),
        }
    }

    /// Adaptive track from a `Fixed` minimum column width.
    #[inline]
    pub const fn adaptive_val(min: Fixed) -> Self {
        Self::Adaptive {
            min,
            max: Fixed::ZERO,
        }
    }

    /// Adaptive track from `Fixed` `[min, max]` bounds (`max <= 0` = unbounded).
    #[inline]
    pub const fn adaptive_bounds(min: Fixed, max: Fixed) -> Self {
        Self::Adaptive { min, max }
    }
}

/// Resolved non-auto track sizing rule consumed by [`solve_tracks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackKind {
    Fixed(Fixed),
    Percent(Fixed),
    Flex(Fixed),
}

/// Single normalized column specification for [`solve_tracks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrackSpec {
    pub(crate) kind: TrackKind,
    pub(crate) min: Fixed,
    /// `<= 0` means unbounded.
    pub(crate) max: Fixed,
}

impl TrackSpec {
    pub(crate) const FLEX_ONE: Self = Self {
        kind: TrackKind::Flex(Fixed::ONE),
        min: Fixed::ZERO,
        max: Fixed::ZERO,
    };
}

#[inline]
fn clamp_track(value: Fixed, min: Fixed, max: Fixed) -> Fixed {
    let lo = min.max(Fixed::ZERO);
    let clamped = value.max(lo);
    if max > Fixed::ZERO {
        clamped.min(max.max(lo))
    } else {
        clamped
    }
}

/// Deterministically resolve `specs` into `out` (`out.len() == specs.len()`) using
/// pure Q24.8 fixed-point water-filling with zero heap allocations.
///
/// Returns the total resolved width `sum(out) + column_gap * (n - 1)`.
pub(crate) fn solve_tracks(
    specs: &[TrackSpec],
    avail_width: Fixed,
    column_gap: Fixed,
    out: &mut [Fixed],
) -> Fixed {
    let n = specs.len().min(out.len());
    if n == 0 {
        return Fixed::ZERO;
    }
    let gap = column_gap.max(Fixed::ZERO);
    let gap_total = if n > 1 {
        gap * Fixed::from_int((n - 1) as i32)
    } else {
        Fixed::ZERO
    };
    let avail = avail_width.max(Fixed::ZERO);

    // Sentinel marking unfrozen `Flex` slots without allocating a separate bitset
    // (every resolved width is non-negative, so `to_bits() < 0` is unambiguous).
    const UNFROZEN: Fixed = Fixed::from_bits(-1);

    let mut fixed_sum = Fixed::ZERO;
    let mut fill_weight = Fixed::ZERO;
    for i in 0..n {
        let spec = specs[i];
        match spec.kind {
            TrackKind::Fixed(w) => {
                let resolved = clamp_track(w, spec.min, spec.max);
                out[i] = resolved;
                fixed_sum += resolved;
            }
            TrackKind::Percent(pct) => {
                let p = pct.clamp(Fixed::ZERO, Fixed::from_int(100));
                let resolved = clamp_track(avail * p / Fixed::from_int(100), spec.min, spec.max);
                out[i] = resolved;
                fixed_sum += resolved;
            }
            TrackKind::Flex(w) => {
                out[i] = UNFROZEN;
                fill_weight += w.max(Fixed::ZERO);
            }
        }
    }

    let rem = (avail - gap_total - fixed_sum).max(Fixed::ZERO);
    if fill_weight > Fixed::ZERO {
        let mut frozen_sum = Fixed::ZERO;
        let mut remaining_weight = fill_weight;
        let mut any_clamped = true;
        while any_clamped && remaining_weight > Fixed::ZERO {
            any_clamped = false;
            let free = (rem - frozen_sum).max(Fixed::ZERO);
            let pass_weight = remaining_weight;

            // Evaluate net violation delta so opposing `min` and `max` bounds freeze
            // in exact water-filling order without prematurely capping unaffected tracks.
            let mut min_violations = 0usize;
            let mut max_violations = 0usize;
            let mut net_delta_bits: i64 = 0;
            for i in 0..n {
                if out[i].to_bits() >= 0 {
                    continue;
                }
                let TrackKind::Flex(w) = specs[i].kind else {
                    continue;
                };
                let w = w.max(Fixed::ZERO);
                let share = free * w / pass_weight;
                let lo = specs[i].min.max(Fixed::ZERO);
                if share < lo {
                    min_violations += 1;
                    net_delta_bits += i64::from(lo.to_bits()) - i64::from(share.to_bits());
                } else if specs[i].max > Fixed::ZERO {
                    let hi = specs[i].max.max(lo);
                    if share > hi {
                        max_violations += 1;
                        net_delta_bits += i64::from(hi.to_bits()) - i64::from(share.to_bits());
                    }
                }
            }
            if min_violations == 0 && max_violations == 0 {
                break;
            }
            let freeze_min = min_violations > 0 && (max_violations == 0 || net_delta_bits >= 0);
            let freeze_max = max_violations > 0 && (min_violations == 0 || net_delta_bits <= 0);

            for i in 0..n {
                if out[i].to_bits() >= 0 {
                    continue;
                }
                let TrackKind::Flex(w) = specs[i].kind else {
                    continue;
                };
                let w = w.max(Fixed::ZERO);
                let share = free * w / pass_weight;
                let lo = specs[i].min.max(Fixed::ZERO);
                if freeze_min && share < lo {
                    out[i] = lo;
                    frozen_sum += lo;
                    remaining_weight -= w;
                    any_clamped = true;
                } else if freeze_max && specs[i].max > Fixed::ZERO {
                    let hi = specs[i].max.max(lo);
                    if share > hi {
                        out[i] = hi;
                        frozen_sum += hi;
                        remaining_weight -= w;
                        any_clamped = true;
                    }
                }
            }
        }

        let free = (rem - frozen_sum).max(Fixed::ZERO);
        for i in 0..n {
            if out[i].to_bits() >= 0 {
                continue;
            }
            let TrackKind::Flex(w) = specs[i].kind else {
                continue;
            };
            let w = w.max(Fixed::ZERO);
            let share = if remaining_weight > Fixed::ZERO {
                free * w / remaining_weight
            } else {
                Fixed::ZERO
            };
            out[i] = clamp_track(share, specs[i].min, specs[i].max);
        }
    } else {
        for i in 0..n {
            if out[i].to_bits() < 0 {
                out[i] = specs[i].min.max(Fixed::ZERO);
            }
        }
    }

    let mut sum = gap_total;
    for &w in &out[..n] {
        sum += w;
    }
    sum
}
