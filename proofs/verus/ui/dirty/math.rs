use vstd::prelude::*;

use super::{
    VisualDirty, better_merge_ratio, physical_area, rect_area_i32, rect_forms_rectangle_i32,
    rect_merge_cost_i32, within_redraw_budget,
};

verus! {

// -----------------------------------------------------------------------------
// Layer 1: VisualDirty state machine soundness & monotonicity
// -----------------------------------------------------------------------------

/// `with_content` and `with_transform` commute for every `VisualDirty` state.
pub(crate) proof fn lemma_visual_dirty_commutes(s: VisualDirty)
    ensures
        ({
            let ct = match s {
                VisualDirty::Transform | VisualDirty::NewTransform | VisualDirty::PreparedTransform => {
                    VisualDirty::NewTransform
                },
                VisualDirty::New | VisualDirty::Prepared => VisualDirty::New,
            };
            let ct_t = match ct {
                VisualDirty::New | VisualDirty::NewTransform => VisualDirty::NewTransform,
                _ => VisualDirty::Transform,
            };
            let tc = match s {
                VisualDirty::New | VisualDirty::NewTransform => VisualDirty::NewTransform,
                _ => VisualDirty::Transform,
            };
            let tc_c = match tc {
                VisualDirty::Transform | VisualDirty::NewTransform | VisualDirty::PreparedTransform => {
                    VisualDirty::NewTransform
                },
                _ => VisualDirty::New,
            };
            ct_t == VisualDirty::NewTransform && tc_c == VisualDirty::NewTransform
        }),
{
}

/// No-lost-invalidation protocol proof:
/// After any `prepare_transition`, if no new invalidation arrives, `acknowledge`
/// clears the marker cleanly; if either `with_content` or `with_transform` fires
/// before `acknowledge`, `should_clear_on_acknowledge` is guaranteed `false`.
pub(crate) fn verified_visual_dirty_protocol(previous: Option<VisualDirty>, layout_dirty: bool) {
    let (reported, stored) = VisualDirty::prepare_transition(previous, layout_dirty);
    match stored {
        Some(post_prepare) => {
            assert(reported.is_some());
            // Clean steady state: without intervening invalidation, acknowledge clears.
            let clears_clean = post_prepare.should_clear_on_acknowledge();
            assert(clears_clean);
            // Intervening content invalidation survives acknowledge.
            let after_content = post_prepare.with_content();
            let clears_after_content = after_content.should_clear_on_acknowledge();
            assert(!clears_after_content);
            let cp = after_content.content_pending();
            let pp = after_content.parent_pending();
            assert(cp == VisualDirty::New);
            assert(pp == VisualDirty::New);
            // Intervening transform invalidation survives acknowledge.
            let after_transform = post_prepare.with_transform();
            let clears_after_transform = after_transform.should_clear_on_acknowledge();
            assert(!clears_after_transform);
            let ts = after_transform.transforms_subtree();
            let pp2 = after_transform.parent_pending();
            assert(ts);
            assert(pp2 == VisualDirty::New);
            // Commutativity of both invalidations.
            let both_ct = after_content.with_transform();
            let both_tc = after_transform.with_content();
            assert(both_ct == VisualDirty::NewTransform);
            assert(both_tc == VisualDirty::NewTransform);
        }
        None => {
            assert(reported.is_none());
            assert(previous.is_none() && !layout_dirty);
        }
    }
}

// -----------------------------------------------------------------------------
// Layer 5: PhysicalDamage 1.5x budget, score ordering, and unbounded cascading
// -----------------------------------------------------------------------------

pub proof fn lemma_u16_mul_fits_u32(w: u16, h: u16)
    ensures
        (w as int) * (h as int) <= (u16::MAX as int) * (u16::MAX as int),
        (u16::MAX as int) * (u16::MAX as int) <= u32::MAX as int,
{
    assert((w as int) * (h as int) <= (u16::MAX as int) * (u16::MAX as int)) by (nonlinear_arith)
        requires
            0 <= w <= u16::MAX,
            0 <= h <= u16::MAX,
    ;
}

pub proof fn lemma_merge_score_fits_u64(extra: u32, delta_count: int)
    requires
        1 <= delta_count && delta_count <= 63,
    ensures
        0 <= (extra as int) * delta_count <= u64::MAX as int,
{
    assert(0 <= (extra as int) * delta_count <= (u32::MAX as int) * 63) by (nonlinear_arith)
        requires
            0 <= extra <= u32::MAX,
            1 <= delta_count <= 63,
    ;
}

/// `better_merge_ratio` induces a strict weak order (irreflexive, asymmetric, transitive)
/// over all `(extra, count)` candidates with `2 <= count <= 64`.
pub proof fn lemma_better_merge_ratio_strict_order(
    e1: u32,
    c1: usize,
    e2: u32,
    c2: usize,
    e3: u32,
    c3: usize,
)
    requires
        2 <= c1 && c1 <= 64,
        2 <= c2 && c2 <= 64,
        2 <= c3 && c3 <= 64,
    ensures
        !((e1 as int) * ((c1 - 1) as int) < (e1 as int) * ((c1 - 1) as int)),
        ((e1 as int) * ((c2 - 1) as int) < (e2 as int) * ((c1 - 1) as int))
            ==> !((e2 as int) * ((c1 - 1) as int) < (e1 as int) * ((c2 - 1) as int)),
        ((e1 as int) * ((c2 - 1) as int) < (e2 as int) * ((c1 - 1) as int)
            && (e2 as int) * ((c3 - 1) as int) < (e3 as int) * ((c2 - 1) as int))
            ==> ((e1 as int) * ((c3 - 1) as int) < (e3 as int) * ((c1 - 1) as int)),
{
    let d1 = (c1 - 1) as int;
    let d2 = (c2 - 1) as int;
    let d3 = (c3 - 1) as int;
    if (e1 as int) * d2 < (e2 as int) * d1 && (e2 as int) * d3 < (e3 as int) * d2 {
        assert((e1 as int) * d3 < (e3 as int) * d1) by (nonlinear_arith)
            requires
                (e1 as int) * d2 < (e2 as int) * d1,
                (e2 as int) * d3 < (e3 as int) * d2,
                d1 > 0 && d2 > 0 && d3 > 0,
        ;
    }
}

/// Unbounded cascading 1.5x budget invariant for `PhysicalDamage::coalesce_redraw`:
///
/// Suppose every active slot `i` tracks `(cur_i, orig_i)` satisfying `2 * cur_i <= 3 * orig_i`
/// (initially `cur_i == orig_i`). Replacing any subset `M` with a merged bounding box
/// `(bounds_area, sum_{i in M} orig_i)` that satisfies `2 * bounds_area <= 3 * merged_orig`
/// preserves BOTH the per-slot invariant AND the global `2 * total_cur <= 3 * total_orig`
/// invariant across ANY unbounded number of slots and ANY number of cascading merge rounds.
pub struct SlotBudget {
    pub cur: int,
    pub orig: int,
}

pub open spec fn slot_within_budget(s: SlotBudget) -> bool {
    0 <= s.orig && 0 <= s.cur && s.cur * 2 <= s.orig * 3
}

pub open spec fn all_slots_within_budget(slots: Seq<SlotBudget>) -> bool {
    forall|i: int| 0 <= i < slots.len() ==> slot_within_budget(#[trigger] slots[i])
}

pub open spec fn sum_cur(slots: Seq<SlotBudget>) -> int
    decreases slots.len(),
{
    if slots.len() == 0 {
        0
    } else {
        sum_cur(slots.drop_last()) + slots.last().cur
    }
}

pub open spec fn sum_orig(slots: Seq<SlotBudget>) -> int
    decreases slots.len(),
{
    if slots.len() == 0 {
        0
    } else {
        sum_orig(slots.drop_last()) + slots.last().orig
    }
}

pub proof fn lemma_global_budget_from_slots(slots: Seq<SlotBudget>)
    requires
        all_slots_within_budget(slots),
    ensures
        sum_cur(slots) * 2 <= sum_orig(slots) * 3,
    decreases slots.len(),
{
    if slots.len() > 0 {
        assert(slot_within_budget(slots.last()));
        lemma_global_budget_from_slots(slots.drop_last());
    }
}

pub proof fn lemma_merge_step_preserves_budget_and_terminates(
    kept: Seq<SlotBudget>,
    merged_cur: int,
    merged_orig: int,
    merged_count: nat,
    old_len: nat,
)
    requires
        all_slots_within_budget(kept),
        0 <= merged_orig,
        0 <= merged_cur,
        merged_cur * 2 <= merged_orig * 3,
        merged_count >= 2,
        old_len == kept.len() + merged_count,
    ensures
        ({
            let next = kept.push(SlotBudget {
                cur: merged_cur,
                orig: merged_orig,
            });
            all_slots_within_budget(next)
                && sum_cur(next) * 2 <= sum_orig(next) * 3
                && next.len() < old_len
        }),
{
    let next = kept.push(SlotBudget {
        cur: merged_cur,
        orig: merged_orig,
    });
    assert(all_slots_within_budget(next)) by {
        assert forall|i: int| 0 <= i < next.len() implies slot_within_budget(#[trigger] next[i]) by {
            if i < kept.len() {
                assert(next[i] == kept[i]);
            }
        };
    };
    lemma_global_budget_from_slots(next);
}

// -----------------------------------------------------------------------------
// Layer 6: Exact integer merge_cost non-underflow & exact-union zero-cost proofs
// -----------------------------------------------------------------------------

pub open spec fn spec_min_int(a: int, b: int) -> int {
    if a < b { a } else { b }
}

pub open spec fn spec_max_int(a: int, b: int) -> int {
    if a > b { a } else { b }
}

pub open spec fn spec_rect_area(x0: int, y0: int, x1: int, y1: int) -> int {
    let w = if x1 > x0 { x1 - x0 } else { 0 };
    let h = if y1 > y0 { y1 - y0 } else { 0 };
    w * h
}

pub open spec fn spec_forms_rectangle(
    ax0: int,
    ay0: int,
    ax1: int,
    ay1: int,
    bx0: int,
    by0: int,
    bx1: int,
    by1: int,
) -> bool {
    (ax0 <= bx0 && ax1 >= bx1 && ay0 <= by0 && ay1 >= by1)
        || (bx0 <= ax0 && bx1 >= ax1 && by0 <= ay0 && by1 >= ay1)
        || (ax0 == bx0 && ax1 == bx1 && ay0 <= by1 && by0 <= ay1)
        || (ay0 == by0 && ay1 == by1 && ax0 <= bx1 && bx0 <= ax1)
}

pub open spec fn spec_merge_cost(
    ax0: int,
    ay0: int,
    ax1: int,
    ay1: int,
    bx0: int,
    by0: int,
    bx1: int,
    by1: int,
) -> int {
    let ux0 = spec_min_int(ax0, bx0);
    let uy0 = spec_min_int(ay0, by0);
    let ux1 = spec_max_int(ax1, bx1);
    let uy1 = spec_max_int(ay1, by1);
    let ix0 = spec_max_int(ax0, bx0);
    let iy0 = spec_max_int(ay0, by0);
    let ix1 = spec_min_int(ax1, bx1);
    let iy1 = spec_min_int(ay1, by1);
    spec_rect_area(ux0, uy0, ux1, uy1)
        + spec_rect_area(ix0, iy0, ix1, iy1)
        - spec_rect_area(ax0, ay0, ax1, ay1)
        - spec_rect_area(bx0, by0, bx1, by1)
}

pub proof fn lemma_q24_span_mul_fits_u64(w: u64, h: u64)
    requires
        w <= 16_777_216u64,
        h <= 16_777_216u64,
    ensures
        (w as int) * (h as int) <= 281_474_976_710_656int,
{
    assert((w as int) * (h as int) <= 16_777_216int * 16_777_216int) by (nonlinear_arith)
        requires
            0 <= w <= 16_777_216u64,
            0 <= h <= 16_777_216u64,
    ;
}

/// Core 2D inclusion-exclusion inequality for any two non-empty rectangles:
/// `area(union(a, b)) + area(intersect(a, b)) >= area(a) + area(b)`,
/// with equality (`cost == 0`) whenever `forms_rectangle(a, b)` holds.
pub proof fn lemma_rect_merge_cost_nonneg_and_exact(
    ax0: int,
    ay0: int,
    ax1: int,
    ay1: int,
    bx0: int,
    by0: int,
    bx1: int,
    by1: int,
)
    requires
        ax0 < ax1 && ay0 < ay1,
        bx0 < bx1 && by0 < by1,
    ensures
        spec_merge_cost(ax0, ay0, ax1, ay1, bx0, by0, bx1, by1) >= 0,
        spec_forms_rectangle(ax0, ay0, ax1, ay1, bx0, by0, bx1, by1)
            ==> spec_merge_cost(ax0, ay0, ax1, ay1, bx0, by0, bx1, by1) == 0,
{
    let ux0 = spec_min_int(ax0, bx0);
    let uy0 = spec_min_int(ay0, by0);
    let ux1 = spec_max_int(ax1, bx1);
    let uy1 = spec_max_int(ay1, by1);
    let ix0 = spec_max_int(ax0, bx0);
    let iy0 = spec_max_int(ay0, by0);
    let ix1 = spec_min_int(ax1, bx1);
    let iy1 = spec_min_int(ay1, by1);

    let wa = ax1 - ax0;
    let ha = ay1 - ay0;
    let wb = bx1 - bx0;
    let hb = by1 - by0;
    let wu = ux1 - ux0;
    let hu = uy1 - uy0;
    let wi = if ix1 > ix0 { ix1 - ix0 } else { 0 };
    let hi = if iy1 > iy0 { iy1 - iy0 } else { 0 };

    // 1D bounds: wu >= max(wa, wb), wu + wi >= wa + wb, hu >= max(ha, hb), hu + hi >= ha + hb.
    assert(wu >= wa && wu >= wb && wu + wi >= wa + wb);
    assert(hu >= ha && hu >= hb && hu + hi >= ha + hb);

    // Proof of `wu * hu + wi * hi >= wa * ha + wb * hb` via the identity:
    //   (wu - wa) * (hu - hb) >= 0  (when wa >= wb or symmetrically)
    // Case split on whether intervals overlap on x and/or y.
    if ix1 > ix0 && iy1 > iy0 {
        // Both axes overlap: wu + wi == wa + wb and hu + hi == ha + hb.
        assert(wu + wi == wa + wb && hu + hi == ha + hb);
        assert(wu * hu + wi * hi >= wa * ha + wb * hb) by (nonlinear_arith)
            requires
                wa > 0 && ha > 0 && wb > 0 && hb > 0,
                wi > 0 && hi > 0,
                wu >= wa && wu >= wb && hu >= ha && hu >= hb,
                wu + wi == wa + wb,
                hu + hi == ha + hb,
        ;
    } else if ix1 <= ix0 {
        // Disjoint on x: wi == 0 and wu >= wa + wb.
        assert(wi == 0 && wu >= wa + wb);
        assert(wu * hu >= wa * ha + wb * hb) by (nonlinear_arith)
            requires
                wa > 0 && ha > 0 && wb > 0 && hb > 0,
                wu >= wa + wb,
                hu >= ha && hu >= hb,
        ;
    } else {
        // Disjoint on y: hi == 0 and hu >= ha + hb.
        assert(hi == 0 && hu >= ha + hb);
        assert(wu * hu >= wa * ha + wb * hb) by (nonlinear_arith)
            requires
                wa > 0 && ha > 0 && wb > 0 && hb > 0,
                hu >= ha + hb,
                wu >= wa && wu >= wb,
        ;
    }

    if spec_forms_rectangle(ax0, ay0, ax1, ay1, bx0, by0, bx1, by1) {
        if ax0 <= bx0 && ax1 >= bx1 && ay0 <= by0 && ay1 >= by1 {
            assert(wu == wa && hu == ha && wi == wb && hi == hb);
        } else if bx0 <= ax0 && bx1 >= ax1 && by0 <= ay0 && by1 >= ay1 {
            assert(wu == wb && hu == hb && wi == wa && hi == ha);
        } else if ax0 == bx0 && ax1 == bx1 && ay0 <= by1 && by0 <= ay1 {
            assert(wu == wa && wu == wb && wi == wa && hu + hi == ha + hb);
            assert(wu * hu + wi * hi == wa * ha + wb * hb) by (nonlinear_arith)
                requires
                    wu == wa && wb == wa && wi == wa,
                    hu + hi == ha + hb,
            ;
        } else {
            assert(hu == ha && hu == hb && hi == ha && wu + wi == wa + wb);
            assert(wu * hu + wi * hi == wa * ha + wb * hb) by (nonlinear_arith)
                requires
                    hu == ha && hb == ha && hi == ha,
                    wu + wi == wa + wb,
            ;
        }
    }
}

/// Smoke-check executable callers compose cleanly under Verus.
pub(crate) fn verified_dirty_math_smoke() {
    let a = physical_area(320, 240);
    assert(a == 76_800);
    let ok = within_redraw_budget(150, 100);
    assert(ok);
    let over = within_redraw_budget(151, 100);
    assert(!over);
    let better = better_merge_ratio(10, 3, 12, 3);
    assert(better);
    let cost = rect_merge_cost_i32((0, 0, 10, 10), (10, 0, 20, 10));
    let exact = rect_forms_rectangle_i32((0, 0, 10, 10), (10, 0, 20, 10));
    assert(exact);
    assert(cost == 0);
    let area = rect_area_i32(-10, -5, 10, 5);
    assert(area == 200) by (nonlinear_arith)
        requires
            area as int == spec_rect_area(-10, -5, 10, 5),
    ;
}

} // verus!
