// A default method may use only what its trait (and supertraits) declare,
// even when every implementing type has the method.
// expect-errors: 1
trait Shape {
    fn sides(&self) -> u32;
    fn describe(&self) -> u32 {
        self.sides() + self.corners()
    }
}

struct Sq;

impl Sq {
    fn corners(&self) -> u32 {
        4
    }
}

impl Shape for Sq {
    fn sides(&self) -> u32 {
        4
    }
}

pub fn probe() -> i32 {
    Sq.describe() as i32
}
