// A closure must take as many arguments as its `Fn` bound passes (E0593).
// expect-errors: 1
fn apply<F: Fn(i32) -> i32>(f: F) -> i32 {
    f(1)
}

pub fn probe() -> i32 {
    apply(|x, y| x + y)
}
