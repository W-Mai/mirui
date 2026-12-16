// Native: 104.
// expect: 104
fn probe() -> i32 {
    let s = "hello";
    s.as_bytes()[0] as i32
}
