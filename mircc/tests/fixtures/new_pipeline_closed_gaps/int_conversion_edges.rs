// `from` / `try_from` bounds per source and target type, `std::mem` and
// `std::cmp` helpers on non-integer types.
// expect: 1111111
fn probe() -> i32 {
    let mut r = 0;
    if u8::try_from(-1i32).is_err() { r += 1; }
    if i8::try_from(200u8).is_err() { r += 10; }
    if i64::try_from(u64::MAX).is_err() && u32::try_from(7i64) == Ok(7) { r += 100; }
    if u32::from(true) + u32::from('a') == 98 { r += 1000; }
    let mut a = (1, 'x');
    let mut b = (2, 'y');
    std::mem::swap(&mut a, &mut b);
    if a.0 == 2 && b.1 == 'x' { r += 10000; }
    let old = std::mem::replace(&mut a.0, 5);
    if old == 2 && std::mem::take(&mut a.0) == 5 && a.0 == 0 { r += 100000; }
    if std::cmp::max("ab", "b") == "b" && core::cmp::min(2.5f32 as i32, 1) == 1 { r += 1000000; }
    r
}
