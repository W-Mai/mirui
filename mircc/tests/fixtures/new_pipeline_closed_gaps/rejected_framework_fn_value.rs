// A framework function named as a value is rejected; the help wraps it in
// a closure, which works (see `framework_fn_wrapped.rs`).
// expect-errors: 1
// help-contains: `|v| Fixed::from_int(v)`
use mirui::types::Fixed;

fn apply(f: fn(i32) -> Fixed, v: i32) -> i32 {
    f(v).to_int()
}

pub fn probe() -> i32 {
    apply(Fixed::from_int, 12)
}
