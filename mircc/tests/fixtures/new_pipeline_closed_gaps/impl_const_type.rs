// An associated const of a different type than the trait declares (E0326).
// expect-errors: 1
trait Limit {
    const MAX: u8;
}

struct L;

impl Limit for L {
    const MAX: i32 = 7;
}

pub fn probe() -> i32 {
    L::MAX as i32
}
