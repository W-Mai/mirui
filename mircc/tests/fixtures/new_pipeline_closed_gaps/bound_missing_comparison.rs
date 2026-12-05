// A comparison needs `PartialOrd` in the bounds, even when every instance
// is comparable.
// expect-errors: 1
// help-contains: T: PartialOrd
fn largest<T: Copy>(xs: &[T]) -> T {
    let mut best = xs[0];
    for &x in xs {
        if x > best {
            best = x;
        }
    }
    best
}

pub fn probe() -> i32 {
    largest(&[1, 5, 3])
}
