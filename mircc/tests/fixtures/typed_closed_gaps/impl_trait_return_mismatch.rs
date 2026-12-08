// The body of a function returning `impl Fn(i32) -> i32` must return a
// closure, as in Rust.
// expect-errors: 1
fn adder(k: i32) -> impl Fn(i32) -> i32 {
    k
}

fn probe() -> i32 {
    let f = adder(1);
    f(2)
}
