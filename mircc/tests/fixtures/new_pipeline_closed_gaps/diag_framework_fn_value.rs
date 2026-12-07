// Using a framework function as a value is rejected by design with M0314 and
// an actionable closure-wrapper help.
// expect-errors: 1
// help-contains: wrap the call in a closure
use mirui::types::Fixed;

pub fn probe() -> i32 {
    let f = Fixed::from_int;
    let _ = f;
    0
}
