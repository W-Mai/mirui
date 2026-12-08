// `div_ceil` on the unsigned integers rounds the quotient up, as native.
// Native: 4 * 10000 + 3 * 1000 + 0 * 100 + 5 * 10 + 1 = 43051.
// expect: 43051
fn probe() -> i32 {
    let a = 13u32.div_ceil(4);
    let b = 9usize.div_ceil(3);
    let c = 0u64.div_ceil(7);
    let d = u8::MAX.div_ceil(60);
    let e = 1u16.div_ceil(u16::MAX);
    (a * 10000) as i32 + (b * 1000) as i32 + (c * 100) as i32 + (d as i32) * 10 + e as i32
}
