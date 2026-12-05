// `RefCell` and `Rc` are rejected by design: shared state lives in a
// `#[model]` or a resource, which the help names.
// expect-errors: 3
// help-contains: `model!(Name)`
// help-contains: `res!(mut Name)`
use std::cell::RefCell;
use std::rc::Rc;

struct Counter {
    hits: RefCell<i32>,
}

pub fn probe() -> i32 {
    let shared: Rc<i32> = Rc::new(1);
    *shared
}
