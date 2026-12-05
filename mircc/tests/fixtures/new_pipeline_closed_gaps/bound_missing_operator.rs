// A generic body using `+` its bounds do not provide is rejected at the
// definition, although the only instance (`i32`) would work.
// expect-errors: 1
// help-contains: std::ops::Add
fn twice<T: Copy>(x: T) -> T {
    x + x
}

pub fn probe() -> i32 {
    twice(2)
}
