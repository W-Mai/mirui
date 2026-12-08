// A nested function cannot capture a local of the outer one (E0434).
// expect-errors: 1
fn outer() -> i32 {
    let base = 4;
    fn inner() -> i32 {
        base + 1
    }
    inner()
}

pub fn probe() -> i32 {
    outer()
}
