// A generic function is monomorphized at its use. Native: 3.
// expect: 3
fn id<T>(x: T) -> T {
    x
}

fn probe() -> i32 {
    id(3)
}
