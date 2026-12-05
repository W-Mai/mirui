// An associated type without a default must be given (E0046).
// expect-errors: 1
trait Unit {
    type Of;
    fn one(&self) -> i32;
}

struct U;

impl Unit for U {
    fn one(&self) -> i32 {
        1
    }
}

pub fn probe() -> i32 {
    U.one()
}
