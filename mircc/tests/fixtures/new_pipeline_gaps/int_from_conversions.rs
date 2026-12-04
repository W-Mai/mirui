// `i32::from(u8)` and `u8::try_from(i32)` are missing (M0205, no help).
// Native: 2 (3 + -1).
// expect: 2
fn probe() -> i32 {
    let a: u8 = 3;
    let b: i32 = 300;
    i32::from(a) + u8::try_from(b).map(|v| v as i32).unwrap_or(-1)
}
