//! Pure dirty-tracking state machine and integer area/budget kernels verified
//! unboundedly by Verus (`proofs/verus/ui/dirty/math.rs`).

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Pending paint work, independent of layout preparation.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VisualDirty {
    #[default]
    New,
    Prepared,
    Transform,
    NewTransform,
    PreparedTransform,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl VisualDirty {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == matches!(self, Self::Transform | Self::NewTransform | Self::PreparedTransform),
    ))]
    pub(crate) const fn transforms_subtree(self) -> bool {
        matches!(
            self,
            Self::Transform | Self::NewTransform | Self::PreparedTransform
        )
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == if matches!(self, Self::Transform | Self::NewTransform | Self::PreparedTransform) {
                    Self::NewTransform
                } else {
                    Self::New
                },
                matches!(ret, Self::New | Self::NewTransform),
    ))]
    pub(crate) const fn with_content(self) -> Self {
        if self.transforms_subtree() {
            Self::NewTransform
        } else {
            Self::New
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == if matches!(self, Self::New | Self::NewTransform) {
                    Self::NewTransform
                } else {
                    Self::Transform
                },
                matches!(ret, Self::Transform | Self::NewTransform),
    ))]
    pub(crate) const fn with_transform(self) -> Self {
        if matches!(self, Self::New | Self::NewTransform) {
            Self::NewTransform
        } else {
            Self::Transform
        }
    }

    // A capture excludes its own transform; its containing capture includes it.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == if matches!(self, Self::New | Self::NewTransform) {
                    Self::New
                } else {
                    Self::Prepared
                },
    ))]
    pub(crate) const fn content_pending(self) -> Self {
        match self {
            Self::New | Self::NewTransform => Self::New,
            _ => Self::Prepared,
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == if matches!(self, Self::New | Self::NewTransform | Self::Transform) {
                    Self::New
                } else {
                    Self::Prepared
                },
    ))]
    pub(crate) const fn parent_pending(self) -> Self {
        match self {
            Self::New | Self::NewTransform | Self::Transform => Self::New,
            _ => Self::Prepared,
        }
    }

    /// Pure state transition executed by `VisualDirty::prepare`.
    ///
    /// Returns `(reported_state_for_collection, next_stored_state)`.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match (previous, layout_dirty) {
                    (Some(prev), true) => {
                        let reported = if matches!(prev, Self::Transform | Self::NewTransform | Self::PreparedTransform) {
                            Self::NewTransform
                        } else {
                            Self::New
                        };
                        let stored = if matches!(reported, Self::Transform | Self::NewTransform | Self::PreparedTransform) {
                            Self::PreparedTransform
                        } else {
                            Self::Prepared
                        };
                        ret == (Some(reported), Some(stored))
                    },
                    (Some(prev), false) => {
                        let stored = if matches!(prev, Self::Transform | Self::NewTransform | Self::PreparedTransform) {
                            Self::PreparedTransform
                        } else {
                            Self::Prepared
                        };
                        ret == (Some(prev), Some(stored))
                    },
                    (None, true) => ret == (Some(Self::New), Some(Self::Prepared)),
                    (None, false) => ret == (None, None),
                },
    ))]
    pub(crate) const fn prepare_transition(
        previous: Option<Self>,
        layout_dirty: bool,
    ) -> (Option<Self>, Option<Self>) {
        match previous {
            Some(prev) => {
                let state = if layout_dirty {
                    prev.with_content()
                } else {
                    prev
                };
                let stored = if state.transforms_subtree() {
                    Self::PreparedTransform
                } else {
                    Self::Prepared
                };
                (Some(state), Some(stored))
            }
            None if layout_dirty => (Some(Self::New), Some(Self::Prepared)),
            None => (None, None),
        }
    }

    /// Whether `acknowledge` may clear the entity's `VisualDirty` marker.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == matches!(self, Self::Prepared | Self::PreparedTransform),
    ))]
    pub(crate) const fn should_clear_on_acknowledge(self) -> bool {
        matches!(self, Self::Prepared | Self::PreparedTransform)
    }
}

/// Area of one target-clipped `u16 x u16` physical rectangle in pixels.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret as int == (width as int) * (height as int),
            ret as int <= (u16::MAX as int) * (u16::MAX as int),
))]
#[inline]
pub(crate) const fn physical_area(width: u16, height: u16) -> u32 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_u16_mul_fits_u32(width, height);
    }
    (width as u32) * (height as u32)
}

/// 1.5x redraw budget check: `bounds_area / original_area <= 3 / 2`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == ((bounds_area as int) * 2 <= (original_area as int) * 3),
))]
#[inline]
pub(crate) const fn within_redraw_budget(bounds_area: u32, original_area: u32) -> bool {
    (bounds_area as u64) * 2 <= (original_area as u64) * 3
}

/// Compare wasted-area per eliminated draw call:
/// `cand_extra / (cand_count - 1) < best_extra / (best_count - 1)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            cand_count >= 2 && cand_count <= 64,
            best_count >= 2 && best_count <= 64,
        ensures
            ret == ((cand_extra as int) * ((best_count - 1) as int)
                < (best_extra as int) * ((cand_count - 1) as int)),
))]
#[inline]
pub(crate) const fn better_merge_ratio(
    cand_extra: u32,
    cand_count: usize,
    best_extra: u32,
    best_count: usize,
) -> bool {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_merge_score_fits_u64(cand_extra, best_count - 1);
        verus_proofs::lemma_merge_score_fits_u64(best_extra, cand_count - 1);
    }
    (cand_extra as u64) * ((best_count - 1) as u64)
        < (best_extra as u64) * ((cand_count - 1) as u64)
}

/// Area of an integer pixel-aligned rectangle `[x0, x1) x [y0, y1)` within the
/// Q24.8 signed integer domain (`[-2^23, 2^23]`, span `<= 2^24`).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -8_388_608 <= x0 && x0 <= 8_388_608,
            -8_388_608 <= x1 && x1 <= 8_388_608,
            -8_388_608 <= y0 && y0 <= 8_388_608,
            -8_388_608 <= y1 && y1 <= 8_388_608,
        ensures
            ret as int == verus_proofs::spec_rect_area(x0 as int, y0 as int, x1 as int, y1 as int),
            ret <= 281_474_976_710_656u64,
))]
#[inline]
pub(crate) const fn rect_area_i32(x0: i32, y0: i32, x1: i32, y1: i32) -> u64 {
    let dx = (x1 as i64) - (x0 as i64);
    let dy = (y1 as i64) - (y0 as i64);
    let w = if dx > 0 { dx as u64 } else { 0 };
    let h = if dy > 0 { dy as u64 } else { 0 };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_q24_span_mul_fits_u64(w, h);
    }
    w * h
}

/// Whether two non-empty aligned integer rectangles `(x0, y0, x1, y1)` have an exact rectangular union.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == verus_proofs::spec_forms_rectangle(
                a.0 as int, a.1 as int, a.2 as int, a.3 as int,
                b.0 as int, b.1 as int, b.2 as int, b.3 as int,
            ),
))]
#[inline]
pub(crate) const fn rect_forms_rectangle_i32(
    a: (i32, i32, i32, i32),
    b: (i32, i32, i32, i32),
) -> bool {
    let (ax0, ay0, ax1, ay1) = a;
    let (bx0, by0, bx1, by1) = b;
    (ax0 <= bx0 && ax1 >= bx1 && ay0 <= by0 && ay1 >= by1)
        || (bx0 <= ax0 && bx1 >= ax1 && by0 <= ay0 && by1 >= ay1)
        || (ax0 == bx0 && ax1 == bx1 && ay0 <= by1 && by0 <= ay1)
        || (ay0 == by0 && ay1 == by1 && ax0 <= bx1 && bx0 <= ax1)
}

/// Extra pixels added by replacing two non-empty aligned rectangles `(x0, y0, x1, y1)` with their
/// bounding box: `area(union(a, b)) + area(intersect(a, b)) - area(a) - area(b)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -8_388_608 <= a.0 && a.0 < a.2 && a.2 <= 8_388_608,
            -8_388_608 <= a.1 && a.1 < a.3 && a.3 <= 8_388_608,
            -8_388_608 <= b.0 && b.0 < b.2 && b.2 <= 8_388_608,
            -8_388_608 <= b.1 && b.1 < b.3 && b.3 <= 8_388_608,
        ensures
            ret as int == verus_proofs::spec_merge_cost(
                a.0 as int, a.1 as int, a.2 as int, a.3 as int,
                b.0 as int, b.1 as int, b.2 as int, b.3 as int,
            ),
            verus_proofs::spec_forms_rectangle(
                a.0 as int, a.1 as int, a.2 as int, a.3 as int,
                b.0 as int, b.1 as int, b.2 as int, b.3 as int,
            ) ==> ret == 0,
))]
#[inline]
pub(crate) const fn rect_merge_cost_i32(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> u64 {
    let (ax0, ay0, ax1, ay1) = a;
    let (bx0, by0, bx1, by1) = b;
    let ux0 = if ax0 < bx0 { ax0 } else { bx0 };
    let uy0 = if ay0 < by0 { ay0 } else { by0 };
    let ux1 = if ax1 > bx1 { ax1 } else { bx1 };
    let uy1 = if ay1 > by1 { ay1 } else { by1 };

    let ix0 = if ax0 > bx0 { ax0 } else { bx0 };
    let iy0 = if ay0 > by0 { ay0 } else { by0 };
    let ix1 = if ax1 < bx1 { ax1 } else { bx1 };
    let iy1 = if ay1 < by1 { ay1 } else { by1 };

    let area_u = rect_area_i32(ux0, uy0, ux1, uy1);
    let area_i = rect_area_i32(ix0, iy0, ix1, iy1);
    let area_a = rect_area_i32(ax0, ay0, ax1, ay1);
    let area_b = rect_area_i32(bx0, by0, bx1, by1);

    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_rect_merge_cost_nonneg_and_exact(
            ax0 as int, ay0 as int, ax1 as int, ay1 as int,
            bx0 as int, by0 as int, bx1 as int, by1 as int,
        );
    }
    area_u + area_i - area_a - area_b
}

#[cfg(verus_keep_ghost)]
#[path = "../../../proofs/verus/ui/dirty/math.rs"]
mod verus_proofs;
