// An impl const where the trait has a method (E0323).
// expect-errors: 1
trait Info {
    fn id() -> i32 {
        0
    }
}

struct I;

impl Info for I {
    const id: i32 = 1;
}

pub fn probe() -> i32 {
    1
}
