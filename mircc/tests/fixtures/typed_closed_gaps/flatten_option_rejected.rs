// `flatten` needs nested options or iterable items; rustc rejects it on an
// `Option<i32>` (E0599) and on an iterator of `i32`s (E0277).
// expect-errors: 2
fn probe() -> i32 {
    let o = Some(3);
    let a = o.flatten().unwrap_or(0);
    let mut b = 0;
    for x in [1, 2].into_iter().flatten() {
        b += x;
    }
    a + b
}
