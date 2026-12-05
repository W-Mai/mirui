// The trait method has `self`, the impl's does not (E0186).
// expect-errors: 1
trait Make {
    fn make(&self) -> i32;
}

struct M;

impl Make for M {
    fn make() -> i32 {
        1
    }
}

pub fn probe() -> i32 {
    1
}
