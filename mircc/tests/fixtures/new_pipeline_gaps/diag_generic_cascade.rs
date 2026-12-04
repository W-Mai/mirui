// Generic parameters are rejected (M0300, the help works), then every use
// of `T` adds M0100 `cannot find type T`. Design 7: no cascades.
// expect-errors: 1
fn id<T>(x: T) -> T {
    x
}

fn probe() -> i32 {
    id(3)
}
