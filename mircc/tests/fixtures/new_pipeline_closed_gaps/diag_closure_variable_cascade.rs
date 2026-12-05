// A closure stored in a variable and called is accepted, as in Rust (it
// used to be rejected, with follow-on errors on the binding and the call).
// expect: 6
fn probe() -> i32 {
    let f = |x: i32| x * 2;
    f(3)
}
