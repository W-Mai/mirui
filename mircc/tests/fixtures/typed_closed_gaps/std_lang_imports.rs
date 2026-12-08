// A language type imported by its full path is reported where it is used,
// as without the import, not as an unresolved import.
// expect-errors: 2
// help-not: unresolved import
use std::rc::Rc;

fn probe() -> i32 {
    let r: Rc<i32> = Rc::new(1);
    *r
}
