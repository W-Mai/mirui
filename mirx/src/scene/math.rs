#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ({
                let xi = x as int;
                let yi = y as int;
                let mag = xi * xi + yi * yi;
                ret <==> (254 * 254 <= mag && mag <= 258 * 258)
            }),
))]
#[inline(always)]
pub(crate) const fn is_unit_tangent_q24_8(x: i32, y: i32) -> bool {
    let ax = if x >= 0 {
        x as u64
    } else {
        (-(x as i64)) as u64
    };
    let ay = if y >= 0 {
        y as u64
    } else {
        (-(y as i64)) as u64
    };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_abs_sq_sum_u64(x, y, ax, ay);
    }
    let magnitude = ax * ax + ay * ay;
    magnitude >= 254_u64 * 254_u64 && magnitude <= 258_u64 * 258_u64
}

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/scene/math.rs"]
mod verus_proofs;
