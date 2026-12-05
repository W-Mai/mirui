// A method of `impl<T> Pair<T>` is checked against the impl's bounds.
// expect-errors: 1
// help-contains: T: PartialOrd
struct Pair<T> {
    a: T,
    b: T,
}

impl<T> Pair<T> {
    fn bigger(&self) -> bool {
        self.a > self.b
    }
}

pub fn probe() -> i32 {
    Pair { a: 1, b: 2 }.bigger() as i32
}
