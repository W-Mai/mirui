// A closure that captures a variable does not coerce to a `fn` pointer
// (E0308).
// expect-errors: 1
fn run(f: fn(i32) -> i32, x: i32) -> i32 {
    f(x)
}

pub fn probe() -> i32 {
    let k = 3;
    run(|x| x * k, 2)
}
