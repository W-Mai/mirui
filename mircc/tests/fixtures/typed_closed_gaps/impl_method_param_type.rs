// A method whose parameter type differs from the trait's is rejected (E0053).
// expect-errors: 1
// help-contains: exactly as the trait declares
trait Scale {
    fn scale(&self, k: i32) -> i32;
}

struct P(i32);

impl Scale for P {
    fn scale(&self, k: i64) -> i32 {
        self.0 * k as i32
    }
}

pub fn probe() -> i32 {
    P(2).scale(3)
}
