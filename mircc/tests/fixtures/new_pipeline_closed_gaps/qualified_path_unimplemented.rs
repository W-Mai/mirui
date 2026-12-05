// `<T as Tr>::f` needs `T: Tr` (E0277).
// expect-errors: 1
// help-contains: implement the trait
trait Make {
    fn make() -> i32;
}

struct A;
struct B;

impl Make for A {
    fn make() -> i32 {
        1
    }
}

pub fn probe() -> i32 {
    <B as Make>::make()
}
