use vstd::prelude::*;

use super::ColorFormat;

verus! {

pub open spec fn spec_bpp(fmt: ColorFormat) -> u8 {
    match fmt {
        ColorFormat::I1 | ColorFormat::A1 => 1,
        ColorFormat::I2 | ColorFormat::A2 => 2,
        ColorFormat::I4 | ColorFormat::A4 => 4,
        ColorFormat::I8 | ColorFormat::A8 | ColorFormat::L8 => 8,
        ColorFormat::RGB565 | ColorFormat::RGB565Swapped | ColorFormat::RGB565A8 => 16,
        ColorFormat::RGB888 => 24,
        ColorFormat::XRGB8888 | ColorFormat::RGBA8888 | ColorFormat::BGRA8888 => 32,
    }
}

pub assume_specification[ u64::div_ceil ](lhs: u64, rhs: u64) -> (ret: u64)
    requires
        rhs > 0,
    ensures
        ret as int == if lhs == 0 {
            0
        } else {
            (lhs as int - 1) / (rhs as int) + 1
        },
;

pub open spec fn spec_ceil_div_8(bits: int) -> int {
    if bits <= 0 {
        0
    } else {
        (bits - 1) / 8 + 1
    }
}

pub proof fn lemma_minimum_stride_monotone(fmt: ColorFormat, w1: u32, w2: u32)
    requires
        w1 <= w2,
        spec_ceil_div_8((w2 as int) * (spec_bpp(fmt) as int)) <= u32::MAX as int,
    ensures
        spec_ceil_div_8((w1 as int) * (spec_bpp(fmt) as int))
            <= spec_ceil_div_8((w2 as int) * (spec_bpp(fmt) as int)),
        spec_ceil_div_8((w1 as int) * (spec_bpp(fmt) as int)) <= u32::MAX as int,
{
    let bpp = spec_bpp(fmt);
    assert((w1 as int) * (bpp as int) <= (w2 as int) * (bpp as int)) by (nonlinear_arith)
        requires
            w1 <= w2,
            bpp >= 1,
    ;
}

} // verus!
