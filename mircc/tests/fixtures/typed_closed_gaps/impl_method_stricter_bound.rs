// An impl method may not require more than the trait method (E0276).
// expect-errors: 1
trait Keep {
    fn keep<T>(&self, x: T) -> T;
}

struct K;

impl Keep for K {
    fn keep<T: Copy>(&self, x: T) -> T {
        x
    }
}

pub fn probe() -> i32 {
    K.keep(3)
}
