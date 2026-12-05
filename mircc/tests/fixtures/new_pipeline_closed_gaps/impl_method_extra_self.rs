// The impl method has `self`, the trait's does not (E0185).
// expect-errors: 1
trait Make {
    fn make() -> i32;
}

struct M;

impl Make for M {
    fn make(&self) -> i32 {
        1
    }
}

pub fn probe() -> i32 {
    1
}
