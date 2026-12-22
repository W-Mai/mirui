use vstd::prelude::*;

use super::{
    AlignMode, JustifyMode, align_offset_bits, constrain_bits, justify_spacing_bits,
    proportional_bits, shrink_hits_floor,
};

verus! {

pub open spec fn spec_min_bound(min: Option<i32>) -> i32 {
    match min {
        Some(v) => if v > 0 { v } else { 0 },
        None => 0,
    }
}

pub open spec fn spec_max_bound(min: Option<i32>, max: Option<i32>) -> Option<i32> {
    let min_v = spec_min_bound(min);
    match max {
        Some(v) => Some(if v > min_v { v } else { min_v }),
        None => None,
    }
}

pub open spec fn spec_constrain(size: i32, min: Option<i32>, max: Option<i32>) -> i32 {
    let min_v = spec_min_bound(min);
    let max_v = spec_max_bound(min, max);
    let capped = match max_v {
        Some(mx) => if size < mx { size } else { mx },
        None => size,
    };
    if capped > min_v { capped } else { min_v }
}

/// `constrain_bits` is idempotent across the entire `i32` domain.
pub proof fn lemma_constrain_idempotent(size: i32, min: Option<i32>, max: Option<i32>)
    ensures
        spec_constrain(spec_constrain(size, min, max), min, max) == spec_constrain(size, min, max),
{
}

/// `constrain_bits` is monotone in `size` across the entire `i32` domain.
pub proof fn lemma_constrain_monotone(s1: i32, s2: i32, min: Option<i32>, max: Option<i32>)
    requires
        s1 <= s2,
    ensures
        spec_constrain(s1, min, max) <= spec_constrain(s2, min, max),
{
}

/// Helper: exact Euclidean quotient bounds for `justify_spacing_bits` (SpaceBetween).
pub proof fn lemma_justify_div_bound(free_bits: int, denom: int, gap: int)
    requires
        0 <= free_bits <= i32::MAX as int,
        denom >= 1,
        (denom > i32::MAX as int ==> gap == 0),
        (denom <= i32::MAX as int ==> gap == free_bits / denom),
    ensures
        0 <= gap,
        gap * denom <= free_bits,
        0 <= free_bits - gap * denom,
        free_bits - gap * denom < denom,
{
    if denom > i32::MAX as int {
        assert(gap == 0 && gap * denom == 0 && free_bits < denom) by (nonlinear_arith)
            requires
                0 <= free_bits <= i32::MAX as int,
                denom > i32::MAX as int,
                gap == 0,
        ;
    } else {
        assert(0 <= gap && gap * denom <= free_bits && free_bits - gap * denom < denom)
            by (nonlinear_arith)
            requires
                0 <= free_bits,
                denom >= 1,
                gap == free_bits / denom,
        ;
    }
}

/// Helper: exact non-overshoot & remainder bounds for `SpaceAround`.
pub proof fn lemma_justify_space_around(free_bits: int, n: int, gap: int, offset: int)
    requires
        0 <= free_bits <= i32::MAX as int,
        n >= 1,
        (n > i32::MAX as int ==> gap == 0),
        (n <= i32::MAX as int ==> gap == free_bits / n),
        offset == gap / 2,
    ensures
        0 <= gap,
        0 <= offset,
        2 * offset <= gap,
        2 * offset + gap * (n - 1) <= free_bits,
        offset + gap * (n - 1) <= free_bits,
        0 <= free_bits - gap * n,
        free_bits - gap * n < n,
        (n == 1 ==> offset <= free_bits),
{
    lemma_justify_div_bound(free_bits, n, gap);
    assert(
        0 <= offset
            && 2 * offset <= gap
            && gap * (n - 1) + gap == gap * n
            && 2 * offset + gap * (n - 1) <= gap * n
            && offset + gap * (n - 1) <= gap * n
    ) by (nonlinear_arith)
        requires
            0 <= gap,
            n >= 1,
            offset == gap / 2,
    ;
}

/// Helper: exact non-overshoot & remainder bounds for `SpaceEvenly`.
pub proof fn lemma_justify_space_evenly(free_bits: int, n: int, gap: int)
    requires
        0 <= free_bits <= i32::MAX as int,
        n >= 0,
        (n >= i32::MAX as int ==> gap == 0),
        (n < i32::MAX as int ==> gap == free_bits / (n + 1)),
    ensures
        0 <= gap,
        gap <= free_bits,
        0 <= free_bits - gap * (n + 1),
        free_bits - gap * (n + 1) < n + 1,
        (n > 1 ==> gap + gap * (n - 1) <= free_bits),
{
    lemma_justify_div_bound(free_bits, n + 1, gap);
    assert(gap <= gap * (n + 1) && (n > 1 ==> gap + gap * (n - 1) == gap * n && gap * n <= gap * (n + 1)))
        by (nonlinear_arith)
        requires
            0 <= gap,
            n >= 0,
    ;
}

/// Product of any two non-negative `i32`s fits cleanly in `i64` without overflow.
pub proof fn lemma_nonneg_i32_mul_fits_i64(a: i32, b: i32)
    requires
        a >= 0,
        b >= 0,
    ensures
        0 <= (a as int) * (b as int) <= i64::MAX as int,
{
    assert(0 <= (a as int) * (b as int) <= (i32::MAX as int) * (i32::MAX as int))
        by (nonlinear_arith)
        requires
            0 <= a && a <= i32::MAX,
            0 <= b && b <= i32::MAX,
    ;
}

/// Bounds for `proportional_bits`: intermediate product fits `i64` and quotient stays in `[0, total]`.
pub proof fn lemma_proportional_bits_bounds(total: i32, weight: i32, total_weight: i32)
    requires
        total >= 0,
        weight >= 0,
        total_weight > 0,
        weight <= total_weight,
    ensures
        0 <= (total as int) * (weight as int) <= i64::MAX as int,
        0 <= ((total as int) * (weight as int)) / (total_weight as int) <= total as int,
{
    lemma_nonneg_i32_mul_fits_i64(total, weight);
    let q = ((total as int) * (weight as int)) / (total_weight as int);
    assert(0 <= q && q <= total as int) by (nonlinear_arith)
        requires
            total >= 0,
            weight >= 0,
            total_weight > 0,
            weight <= total_weight,
            q == ((total as int) * (weight as int)) / (total_weight as int),
    ;
}

/// Exact zero-gap property for two active flex-shrink items under `shrink_hits_floor`:
/// if both items satisfy strict `<` (`!shrink_hits_floor`), floor-truncating item 0
/// and giving the residual to item 1 NEVER exceeds item 1's `reducible_1`.
pub proof fn lemma_shrink_two_item_zero_gap(
    active_red: int,
    w0: int,
    w1: int,
    red0: int,
    red1: int,
)
    requires
        active_red >= 0,
        w0 > 0,
        w1 > 0,
        red0 >= 0,
        red1 >= 0,
        active_red * w0 < red0 * (w0 + w1),
        active_red * w1 < red1 * (w0 + w1),
    ensures
        ({
            let r0 = (active_red * w0) / (w0 + w1);
            let r1 = active_red - r0;
            0 <= r0 && r0 <= red0 && 0 <= r1 && r1 <= red1 && r0 + r1 == active_red
        }),
{
    let total_w = w0 + w1;
    let r0 = (active_red * w0) / total_w;
    let r1 = active_red - r0;
    assert(
        0 <= r0
            && r0 * total_w <= active_red * w0
            && active_red * w0 < r0 * total_w + total_w
    ) by (nonlinear_arith)
        requires
            active_red >= 0,
            w0 > 0,
            total_w == w0 + w1,
            total_w > 0,
            r0 == (active_red * w0) / total_w,
    ;
    assert(r0 < red0) by (nonlinear_arith)
        requires
            r0 * total_w <= active_red * w0,
            active_red * w0 < red0 * total_w,
            total_w > 0,
    ;
    assert(r1 * total_w == active_red * total_w - r0 * total_w) by (nonlinear_arith)
        requires
            r1 == active_red - r0,
    ;
    assert(active_red * total_w == active_red * w0 + active_red * w1) by (nonlinear_arith)
        requires
            total_w == w0 + w1,
    ;
    assert(r1 * total_w < red1 * total_w + total_w) by (nonlinear_arith)
        requires
            r1 * total_w == active_red * w0 + active_red * w1 - r0 * total_w,
            active_red * w0 < r0 * total_w + total_w,
            active_red * w1 < red1 * total_w,
    ;
    assert(r1 <= red1) by (nonlinear_arith)
        requires
            r1 * total_w < red1 * total_w + total_w,
            total_w > 0,
    ;
    assert(0 <= r1) by (nonlinear_arith)
        requires
            r0 * total_w <= active_red * w0,
            active_red * w0 <= active_red * total_w,
            total_w > 0,
            r1 == active_red - r0,
    ;
}

/// Unbounded monotonicity of the exact rational shrink ratio after freezing
/// any batch of floor-hitting items (`old_red / old_w <= new_red / new_w`):
/// freezing newly floor-hitting items (`frozen_red * old_w <= old_red * frozen_w`)
/// never decreases the shrink ratio for remaining active items, so the frozen
/// set is strictly monotone (`F_k ⊆ F_{k+1}`) and converges in `<= N` passes.
pub proof fn lemma_shrink_ratio_monotone_after_freeze(
    old_red: int,
    old_w: int,
    frozen_red: int,
    frozen_w: int,
)
    requires
        old_red >= 0,
        old_w > 0,
        0 <= frozen_w < old_w,
        frozen_red * old_w <= old_red * frozen_w,
    ensures
        ({
            let new_red = old_red - frozen_red;
            let new_w = old_w - frozen_w;
            new_w > 0 && old_red * new_w <= new_red * old_w
        }),
{
    let new_red = old_red - frozen_red;
    let new_w = old_w - frozen_w;
    assert(old_red * new_w <= new_red * old_w) by (nonlinear_arith)
        requires
            new_red == old_red - frozen_red,
            new_w == old_w - frozen_w,
            frozen_red * old_w <= old_red * frozen_w,
    ;
}

/// Bitmask bit-count helper over the low `k` bits of a `u64` mask.
pub open spec fn popcount_low(mask: u64, k: nat) -> nat
    decreases k,
{
    if k == 0 {
        0
    } else {
        let bit_idx = (k - 1) as nat;
        let bit_set: nat = if ((mask >> bit_idx) & 1u64) != 0 { 1 } else { 0 };
        popcount_low(mask, (k - 1) as nat) + bit_set
    }
}

pub proof fn lemma_popcount_low_le_k(mask: u64, k: nat)
    ensures
        popcount_low(mask, k) <= k,
    decreases k,
{
    if k > 0 {
        lemma_popcount_low_le_k(mask, (k - 1) as nat);
    }
}

pub proof fn lemma_popcount_low_disjoint_union(a: u64, b: u64, k: nat)
    requires
        k <= 64,
        (a & b) == 0u64,
    ensures
        popcount_low(a | b, k) == popcount_low(a, k) + popcount_low(b, k),
    decreases k,
{
    if k > 0 {
        let idx = (k - 1) as u64;
        assert(
            ((((a | b) >> idx) & 1u64) != 0)
                == ((((a >> idx) & 1u64) != 0) || (((b >> idx) & 1u64) != 0))
            && !((((a >> idx) & 1u64) != 0) && (((b >> idx) & 1u64) != 0))
        ) by (bit_vector)
            requires
                idx < 64u64,
                (a & b) == 0u64,
        ;
        lemma_popcount_low_disjoint_union(a, b, (k - 1) as nat);
    }
}

pub proof fn lemma_popcount_low_positive_if_bit_in_range(b: u64, bit_idx: nat, k: nat)
    requires
        bit_idx < k,
        k <= 64,
        ((b >> bit_idx) & 1u64) != 0,
    ensures
        popcount_low(b, k) >= 1,
    decreases k,
{
    if bit_idx + 1 < k {
        lemma_popcount_low_positive_if_bit_in_range(b, bit_idx, (k - 1) as nat);
    }
}

/// Every non-empty freeze step in `resolve_flex_unit_bitmask` strictly increases
/// the number of frozen items while staying bounded by `n <= 64`, proving
/// universal termination in at most `n` passes.
pub proof fn lemma_freeze_mask_strict_progress(
    frozen: u64,
    to_freeze: u64,
    witness_bit: nat,
    n: nat,
)
    requires
        n <= 64,
        witness_bit < n,
        (frozen & to_freeze) == 0u64,
        ((to_freeze >> witness_bit) & 1u64) != 0,
    ensures
        popcount_low(frozen | to_freeze, n) > popcount_low(frozen, n),
        popcount_low(frozen | to_freeze, n) <= n,
{
    lemma_popcount_low_disjoint_union(frozen, to_freeze, n);
    lemma_popcount_low_positive_if_bit_in_range(to_freeze, witness_bit, n);
    lemma_popcount_low_le_k(frozen | to_freeze, n);
}

// -----------------------------------------------------------------------------
// Unbounded W3C CSS Flexbox §9.7 water-filling optimality theorems (arbitrary N)
// -----------------------------------------------------------------------------

pub struct FlexItemSpec {
    pub grow: int,
    pub min: int,
    pub max: int,
}

pub open spec fn item_valid(it: FlexItemSpec) -> bool {
    it.grow > 0 && 0 <= it.min && it.min <= it.max
}

pub open spec fn all_valid(items: Seq<FlexItemSpec>) -> bool {
    forall|i: int| 0 <= i < items.len() ==> item_valid(#[trigger] items[i])
}

pub open spec fn clamped_item(it: FlexItemSpec, u: int) -> int {
    let raw = u * it.grow;
    if raw < it.min {
        it.min
    } else if raw > it.max {
        it.max
    } else {
        raw
    }
}

pub open spec fn item_violation(it: FlexItemSpec, u: int) -> int {
    clamped_item(it, u) - u * it.grow
}

pub open spec fn sum_clamped(items: Seq<FlexItemSpec>, u: int) -> int
    decreases items.len(),
{
    if items.len() == 0 {
        0
    } else {
        sum_clamped(items.drop_last(), u) + clamped_item(items.last(), u)
    }
}

pub open spec fn sum_raw(items: Seq<FlexItemSpec>, u: int) -> int
    decreases items.len(),
{
    if items.len() == 0 {
        0
    } else {
        sum_raw(items.drop_last(), u) + u * items.last().grow
    }
}

pub open spec fn sum_violation(items: Seq<FlexItemSpec>, u: int) -> int
    decreases items.len(),
{
    if items.len() == 0 {
        0
    } else {
        sum_violation(items.drop_last(), u) + item_violation(items.last(), u)
    }
}

pub open spec fn sum_min(items: Seq<FlexItemSpec>) -> int
    decreases items.len(),
{
    if items.len() == 0 {
        0
    } else {
        sum_min(items.drop_last()) + items.last().min
    }
}

pub open spec fn sum_max(items: Seq<FlexItemSpec>) -> int
    decreases items.len(),
{
    if items.len() == 0 {
        0
    } else {
        sum_max(items.drop_last()) + items.last().max
    }
}

/// For any unbounded number of items `N`, `sum_clamped(items, u)` is monotone in water level `u`.
pub proof fn lemma_water_filling_monotone(items: Seq<FlexItemSpec>, u1: int, u2: int)
    requires
        all_valid(items),
        u1 <= u2,
    ensures
        sum_clamped(items, u1) <= sum_clamped(items, u2),
    decreases items.len(),
{
    if items.len() > 0 {
        let last = items.last();
        assert(item_valid(last));
        assert(u1 * last.grow <= u2 * last.grow) by (nonlinear_arith)
            requires
                u1 <= u2,
                last.grow > 0,
        ;
        lemma_water_filling_monotone(items.drop_last(), u1, u2);
    }
}

/// For any unbounded number of items `N`, `sum_min <= sum_clamped(items, u) <= sum_max`.
pub proof fn lemma_water_filling_bounds(items: Seq<FlexItemSpec>, u: int)
    requires
        all_valid(items),
    ensures
        sum_min(items) <= sum_clamped(items, u),
        sum_clamped(items, u) <= sum_max(items),
    decreases items.len(),
{
    if items.len() > 0 {
        assert(item_valid(items.last()));
        lemma_water_filling_bounds(items.drop_last(), u);
    }
}

/// Fundamental identity: `sum_clamped(items, u) == sum_raw(items, u) + sum_violation(items, u)`.
pub proof fn lemma_clamped_equals_raw_plus_violation(items: Seq<FlexItemSpec>, u: int)
    ensures
        sum_clamped(items, u) == sum_raw(items, u) + sum_violation(items, u),
    decreases items.len(),
{
    if items.len() > 0 {
        lemma_clamped_equals_raw_plus_violation(items.drop_last(), u);
    }
}

/// Fundamental CSS Flexbox §9.7 optimality theorem (unbounded `N`):
///
/// Suppose `u` is the current candidate water level (`sum_raw(items, u) == target`)
/// and `u_opt` is any exact water-filling solution (`sum_clamped(items, u_opt) == target`):
/// - If total violation `V > 0`, then `u_opt < u`, so EVERY `min`-violating item at `u`
///   is ALSO `min`-clamped in the global optimum (`clamped_item(it, u_opt) == it.min`).
/// - If total violation `V < 0`, then `u_opt > u`, so EVERY `max`-violating item at `u`
///   is ALSO `max`-clamped in the global optimum (`clamped_item(it, u_opt) == it.max`).
/// - If total violation `V == 0`, then `u` ALREADY achieves the exact global target.
pub proof fn lemma_majority_freeze_preserves_global_optimum(
    items: Seq<FlexItemSpec>,
    u: int,
    u_opt: int,
    target: int,
    idx: int,
)
    requires
        all_valid(items),
        sum_raw(items, u) == target,
        sum_clamped(items, u_opt) == target,
        0 <= idx < items.len(),
    ensures
        sum_violation(items, u) == 0 ==> sum_clamped(items, u) == target,
        (sum_violation(items, u) > 0 && u * items[idx].grow < items[idx].min)
            ==> clamped_item(items[idx], u_opt) == items[idx].min,
        (sum_violation(items, u) < 0 && u * items[idx].grow > items[idx].max)
            ==> clamped_item(items[idx], u_opt) == items[idx].max,
{
    lemma_clamped_equals_raw_plus_violation(items, u);
    let it = items[idx];
    assert(item_valid(it));

    if sum_violation(items, u) > 0 {
        if u_opt >= u {
            lemma_water_filling_monotone(items, u, u_opt);
            assert(false);
        }
        if u * it.grow < it.min {
            assert(u_opt * it.grow < u * it.grow) by (nonlinear_arith)
                requires
                    u_opt < u,
                    it.grow > 0,
            ;
            assert(clamped_item(it, u_opt) == it.min);
        }
    } else if sum_violation(items, u) < 0 {
        if u_opt <= u {
            lemma_water_filling_monotone(items, u_opt, u);
            assert(false);
        }
        if u * it.grow > it.max {
            assert(u_opt * it.grow > u * it.grow) by (nonlinear_arith)
                requires
                    u_opt > u,
                    it.grow > 0,
            ;
            assert(clamped_item(it, u_opt) == it.max);
        }
    }
}

/// Smoke-check executable callers compose cleanly under Verus.
pub fn verified_layout_math_smoke() {
    let c = constrain_bits(-10, Some(5), Some(3));
    assert(c == 5);
    let (off, gap) = justify_spacing_bits(JustifyMode::SpaceEvenly, 100, 3);
    assert(off == 25 && gap == 25);
    let align_off = align_offset_bits(AlignMode::Center, 100, 30);
    assert(align_off == 35);
    let hits = shrink_hits_floor(512, 26624, 256, 16384);
    assert(hits);
    let misses = shrink_hits_floor(512, 26624, 5120, 10240);
    assert(!misses);
    let share = proportional_bits(256, 10, 40);
    assert(share == 64);
}

} // verus!
