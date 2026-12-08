// `s[1..3].len()` is rejected (M0314 `a range index must be borrowed`);
// rustc auto-borrows for the method call. Native: 2.
// expect: 2
fn probe() -> i32 {
    let s = "hello";
    s[1..3].len() as i32
}
