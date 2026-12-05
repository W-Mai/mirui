// A nested function cannot use the outer function's generic parameter
// (E0401).
// expect-errors: 2
fn wrap<T: Copy>(x: T) -> T {
    fn inner(v: T) -> T {
        v
    }
    inner(x)
}

pub fn probe() -> i32 {
    wrap(3)
}
