// `Fixed` compares with an `i32` on either side through the native
// `PartialEq<i32>` / `PartialOrd<i32>` impls, exactly: an integer beyond
// the `Fixed` range is above or below every value.
// expect: 1
use mirui::types::Fixed;

fn bits(conds: &[bool]) -> i32 {
    let mut out = 0;
    for c in conds {
        out = out * 2 + i32::from(*c);
    }
    out
}

pub fn probe() -> i32 {
    let w = Fixed::from_int(200);
    let half = Fixed::from_ratio(1, 2);
    let big: i32 = 40_000;
    let small = -40_000;
    let a = bits(&[w < 256, w <= 200, w == 200, w != 200, w > 199, w >= 201]);
    let b = bits(&[half > 0, half < 1, 0 < half, 1 > half, half == 0]);
    let c = bits(&[w < big, w > big, w != big, big > w, w > small, small < w, small == w]);
    let d = bits(&[-5 < w, w > -5]);
    let i = 3;
    let e = bits(&[w > i, i < w]);
    if a == 0b111010 && b == 0b11110 && c == 0b1011110 && d == 0b11 && e == 0b11 {
        1
    } else {
        a * 10000 + b * 100 + c
    }
}
