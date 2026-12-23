use vstd::prelude::*;

verus! {

pub proof fn lemma_abs_sq_sum_u64(x: i32, y: i32, ax: u64, ay: u64)
    requires
        ax as int == if x >= 0 { x as int } else { -(x as int) },
        ay as int == if y >= 0 { y as int } else { -(y as int) },
    ensures
        ax <= 2_147_483_648u64,
        ay <= 2_147_483_648u64,
        (ax as int) * (ax as int) <= 4_611_686_018_427_387_904int,
        (ay as int) * (ay as int) <= 4_611_686_018_427_387_904int,
        (ax as int) * (ax as int) + (ay as int) * (ay as int) <= u64::MAX as int,
        (ax as int) * (ax as int) + (ay as int) * (ay as int)
            == (x as int) * (x as int) + (y as int) * (y as int),
{
    assert(ax <= 2_147_483_648u64 && ay <= 2_147_483_648u64);
    assert(
        (ax as int) * (ax as int) <= 2_147_483_648int * 2_147_483_648int
            && (ay as int) * (ay as int) <= 2_147_483_648int * 2_147_483_648int
    ) by (nonlinear_arith)
        requires
            0 <= ax as int <= 2_147_483_648int,
            0 <= ay as int <= 2_147_483_648int,
    ;
    assert(
        (ax as int) * (ax as int) == (x as int) * (x as int)
            && (ay as int) * (ay as int) == (y as int) * (y as int)
    ) by (nonlinear_arith)
        requires
            ax as int == x as int || ax as int == -(x as int),
            ay as int == y as int || ay as int == -(y as int),
    ;
}

} // verus!
