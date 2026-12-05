// The impl method takes a different number of parameters (E0050).
// expect-errors: 1
trait Add2 {
    fn add2(&self, a: i32, b: i32) -> i32;
}

struct A;

impl Add2 for A {
    fn add2(&self, a: i32) -> i32 {
        a
    }
}

pub fn probe() -> i32 {
    1
}
