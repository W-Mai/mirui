use vstd::prelude::*;

use super::BandStripIter;
use crate::types::physical_rect::{
    PhysicalRect,
    verus_proofs::{spec_contains, spec_empty, spec_h, spec_valid, spec_w, spec_x, spec_y},
};

verus! {

pub open(super) spec fn spec_exhausted(iter: BandStripIter) -> bool {
    iter.cur_y >= iter.end_y || iter.cur_x >= iter.end_x
}

pub open(super) spec fn spec_wf(iter: BandStripIter) -> bool {
    iter.start_x <= iter.cur_x
        && iter.cur_x <= iter.end_x
        && iter.cur_y <= iter.end_y
        && iter.strip_w >= 1
        && iter.strip_h >= 1
        && (iter.cur_y < iter.end_y ==> iter.cur_x < iter.end_x)
}

pub open(super) spec fn spec_step_post(
    prev: BandStripIter,
    next: BandStripIter,
    ret: Option<PhysicalRect>,
) -> bool {
    if spec_exhausted(prev) {
        ret.is_none() && next == prev
    } else {
        match ret {
            Some(strip) => {
                let rem_x = (prev.end_x as int) - (prev.cur_x as int);
                let rem_y = (prev.end_y as int) - (prev.cur_y as int);
                let w = if rem_x < prev.strip_w as int { rem_x } else { prev.strip_w as int };
                let h = if rem_y < prev.strip_h as int { rem_y } else { prev.strip_h as int };
                spec_valid(strip)
                    && !spec_empty(strip)
                    && spec_x(strip) == prev.cur_x
                    && spec_y(strip) == prev.cur_y
                    && spec_w(strip) as int == w
                    && spec_h(strip) as int == h
                    && next.start_x == prev.start_x
                    && next.end_x == prev.end_x
                    && next.end_y == prev.end_y
                    && next.strip_w == prev.strip_w
                    && next.strip_h == prev.strip_h
                    && if (prev.cur_x as int) + w < prev.end_x as int {
                        next.cur_x as int == (prev.cur_x as int) + w
                            && next.cur_y == prev.cur_y
                    } else {
                        next.cur_x == prev.start_x
                            && next.cur_y as int == (prev.cur_y as int) + h
                    }
            },
            None => false,
        }
    }
}

pub open(super) spec fn spec_inv(iter: BandStripIter, area: PhysicalRect, cap_pixels: usize) -> bool {
    spec_valid(area)
        && spec_wf(iter)
        && if spec_empty(area) || cap_pixels == 0 {
            spec_exhausted(iter)
                && iter.start_x == 0
                && iter.end_x == 0
                && iter.end_y == 0
                && iter.cur_x == 0
                && iter.cur_y == 0
        } else {
            iter.start_x == spec_x(area)
                && iter.end_x as int == (spec_x(area) as int) + (spec_w(area) as int)
                && iter.end_y as int == (spec_y(area) as int) + (spec_h(area) as int)
                && spec_y(area) <= iter.cur_y && iter.cur_y <= iter.end_y
                && (iter.cur_y == iter.end_y ==> iter.cur_x == iter.start_x)
                && iter.strip_w <= spec_w(area)
                && iter.strip_h <= spec_h(area)
                && (iter.strip_w as int) * (iter.strip_h as int) <= cap_pixels as int
                && (iter.strip_w < spec_w(area) ==> iter.strip_h == 1)
                && (iter.cur_x > iter.start_x ==> iter.strip_h == 1)
        }
}

pub open(super) spec fn spec_visited(iter: BandStripIter, area: PhysicalRect, px: int, py: int) -> bool {
    spec_contains(area, px, py)
        && !spec_empty(area)
        && (py < iter.cur_y as int || (py == iter.cur_y as int && px < iter.cur_x as int))
}

pub open(super) spec fn spec_remaining_pixels(iter: BandStripIter, area: PhysicalRect) -> int {
    if spec_exhausted(iter) || spec_empty(area) {
        0
    } else {
        ((iter.end_y as int) - (iter.cur_y as int)) * (spec_w(area) as int)
            - ((iter.cur_x as int) - (iter.start_x as int))
    }
}

pub proof fn lemma_remaining_nonneg(iter: BandStripIter, area: PhysicalRect, cap_pixels: usize)
    requires
        spec_inv(iter, area, cap_pixels),
    ensures
        spec_remaining_pixels(iter, area) >= 0,
        !spec_exhausted(iter) ==> spec_remaining_pixels(iter, area) > 0,
{
    if !spec_exhausted(iter) && !spec_empty(area) {
        let rows = (iter.end_y as int) - (iter.cur_y as int);
        let area_w = spec_w(area) as int;
        let done_x = (iter.cur_x as int) - (iter.start_x as int);
        assert(rows >= 1);
        assert(done_x < area_w);
        assert(rows * area_w >= area_w) by (nonlinear_arith)
            requires
                rows >= 1,
                area_w >= 1,
        ;
    }
}

pub proof fn lemma_strip_dims_within_cap(w: usize, h: usize, cap_pixels: usize, sh: usize)
    requires
        w >= 1,
        h >= 1,
        w <= cap_pixels,
        sh == if cap_pixels / w >= h { h } else { cap_pixels / w },
    ensures
        sh >= 1,
        sh <= h,
        (w as int) * (sh as int) <= cap_pixels as int,
{
    let q = cap_pixels / w;
    assert(q >= 1) by (nonlinear_arith)
        requires
            w >= 1,
            cap_pixels >= w,
            q == cap_pixels / w,
    ;
    assert((w as int) * (q as int) <= cap_pixels as int) by (nonlinear_arith)
        requires
            w >= 1,
            cap_pixels >= w,
            q == cap_pixels / w,
    ;
    if q >= h {
        assert((w as int) * (h as int) <= (w as int) * (q as int)) by (nonlinear_arith)
            requires
                w >= 1,
                h <= q,
        ;
    }
}

pub proof fn lemma_next_strip_step(
    prev: BandStripIter,
    next: BandStripIter,
    area: PhysicalRect,
    cap_pixels: usize,
    strip: PhysicalRect,
)
    requires
        spec_inv(prev, area, cap_pixels),
        !spec_exhausted(prev),
        spec_step_post(prev, next, Some(strip)),
    ensures
        spec_inv(next, area, cap_pixels),
        spec_valid(strip),
        !spec_empty(strip),
        (spec_w(strip) as int) * (spec_h(strip) as int) <= cap_pixels as int,
        spec_remaining_pixels(next, area) >= 0,
        spec_remaining_pixels(next, area)
            == spec_remaining_pixels(prev, area) - (spec_w(strip) as int) * (spec_h(strip) as int),
        spec_remaining_pixels(next, area) < spec_remaining_pixels(prev, area),
        forall|px: int, py: int|
            #[trigger] spec_contains(strip, px, py) ==> (spec_contains(area, px, py)
                && !spec_visited(prev, area, px, py)),
        forall|px: int, py: int|
            #[trigger] spec_visited(next, area, px, py) == (spec_visited(prev, area, px, py)
                || spec_contains(strip, px, py)),
{
    let w = spec_w(strip) as int;
    let h = spec_h(strip) as int;
    let area_w = spec_w(area) as int;
    let prev_rows = (prev.end_y as int) - (prev.cur_y as int);
    let prev_done_x = (prev.cur_x as int) - (prev.start_x as int);

    assert(w >= 1 && h >= 1);
    assert(w * h >= 1) by (nonlinear_arith)
        requires
            w >= 1,
            h >= 1,
    ;
    assert(w * h <= (prev.strip_w as int) * (prev.strip_h as int)) by (nonlinear_arith)
        requires
            1 <= w <= prev.strip_w as int,
            1 <= h <= prev.strip_h as int,
    ;
    assert(w * h <= cap_pixels as int);

    let next_x = (prev.cur_x as int) + w;
    if next_x < prev.end_x as int {
        assert(w == prev.strip_w as int);
        assert(prev.strip_w < spec_w(area));
        assert(prev.strip_h == 1);
        assert(h == 1);
        assert(w * h == w) by (nonlinear_arith)
            requires
                h == 1,
        ;
        assert(prev_rows * area_w - (prev_done_x + w)
            == prev_rows * area_w - prev_done_x - w * h);
        lemma_remaining_nonneg(next, area, cap_pixels);
    } else {
        assert(next_x == prev.end_x as int);
        if prev.cur_x > prev.start_x {
            assert(prev.strip_h == 1);
            assert(h == 1);
            assert(w == (prev.end_x as int) - (prev.cur_x as int));
            assert(prev_done_x + w == area_w);
            assert((prev_rows - 1) * area_w
                == prev_rows * area_w - prev_done_x - w * h)
                by (nonlinear_arith)
                requires
                    h == 1,
                    prev_done_x + w == area_w,
            ;
            if prev_rows == 1 {
                assert(spec_exhausted(next));
                assert((prev_rows - 1) * area_w == 0) by (nonlinear_arith)
                    requires
                        prev_rows == 1,
                ;
            } else {
                assert(!spec_exhausted(next));
                lemma_remaining_nonneg(next, area, cap_pixels);
            }
        } else {
            assert(prev.cur_x == prev.start_x);
            assert(w == area_w);
            assert((prev_rows - h) * area_w == prev_rows * area_w - w * h)
                by (nonlinear_arith)
                requires
                    w == area_w,
            ;
            if prev_rows == h {
                assert(spec_exhausted(next));
                assert((prev_rows - h) * area_w == 0) by (nonlinear_arith)
                    requires
                        prev_rows == h,
                ;
            } else {
                assert(!spec_exhausted(next));
                lemma_remaining_nonneg(next, area, cap_pixels);
            }
        }
    }
}

/// Verified full-exhaustion loop proving termination, disjointness, capacity
/// compliance, and exact 100% pixel coverage for every valid `PhysicalRect`
/// and every `cap_pixels > 0`.
pub fn verified_band_strip_complete_partition(area: PhysicalRect, cap_pixels: usize)
    requires
        spec_valid(area),
        !spec_empty(area),
        cap_pixels > 0,
{
    let mut iter = BandStripIter::new(area, cap_pixels);
    proof {
        lemma_remaining_nonneg(iter, area, cap_pixels);
    }
    let mut running = true;
    while running
        invariant
            spec_valid(area),
            !spec_empty(area),
            cap_pixels > 0,
            spec_inv(iter, area, cap_pixels),
            spec_remaining_pixels(iter, area) >= 0,
            !running ==> (spec_exhausted(iter)
                && (forall|px: int, py: int|
                    #[trigger] spec_contains(area, px, py) ==> spec_visited(iter, area, px, py))),
        decreases
            (if running { 1int } else { 0int }),
            spec_remaining_pixels(iter, area),
    {
        let ghost prev = iter;
        let step = iter.next_strip();
        match step {
            Some(strip) => {
                proof {
                    lemma_next_strip_step(prev, iter, area, cap_pixels, strip);
                }
            }
            None => {
                running = false;
            }
        }
    }
}

} // verus!
