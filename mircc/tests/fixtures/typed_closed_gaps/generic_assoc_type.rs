// Generic associated types are outside the subset, with a clear help.
// expect-errors: 2
// help-contains: move the parameter onto the trait
trait Store {
    type Slot<T>;
    fn size(&self) -> i32;
}

struct S;

impl Store for S {
    type Slot<T> = Option<T>;
    fn size(&self) -> i32 {
        1
    }
}

pub fn probe() -> i32 {
    S.size()
}
