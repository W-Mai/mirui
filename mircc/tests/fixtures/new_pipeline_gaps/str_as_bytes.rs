// `str::as_bytes` is missing (M0205, no help); `bytes()` is in design 6.4.
// Native: 104.
// expect: 104
fn probe() -> i32 {
    let s = "hello";
    s.as_bytes()[0] as i32
}
