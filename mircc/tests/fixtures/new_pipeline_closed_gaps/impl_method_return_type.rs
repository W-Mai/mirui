// A method whose return type differs from the trait's is rejected (E0053).
// expect-errors: 1
trait Size {
    fn size(&self) -> u32;
}

struct B;

impl Size for B {
    fn size(&self) -> i32 {
        4
    }
}

pub fn probe() -> i32 {
    1
}
