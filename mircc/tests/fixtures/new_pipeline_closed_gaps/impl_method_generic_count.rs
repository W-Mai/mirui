// The impl method has a type parameter the trait's lacks (E0049).
// expect-errors: 1
trait Pick {
    fn pick(&self, x: i32) -> i32;
}

struct K;

impl Pick for K {
    fn pick<T>(&self, x: i32) -> i32 {
        x
    }
}

pub fn probe() -> i32 {
    1
}
