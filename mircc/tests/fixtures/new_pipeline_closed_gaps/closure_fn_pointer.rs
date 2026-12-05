// A closure that captures nothing coerces to a `fn` pointer, as in Rust.
// expect: 20
fn run(f: fn(i32) -> i32, x: i32) -> i32 {
    f(x)
}

pub fn probe() -> i32 {
    let g: fn(i32) -> i32 = |x| x - 1;
    run(|x| x * 7, 2) + run(|y: i32| -> i32 { y + 1 }, 1) + g(5)
}
