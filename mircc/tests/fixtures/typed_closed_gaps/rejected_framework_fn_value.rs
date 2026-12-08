// A concrete framework function named as a value is lifted into a plain `fn`
// pointer wrapper, matching native Rust.
// expect: 12
use mirui::types::Fixed;

fn apply(f: fn(i32) -> Fixed, v: i32) -> i32 {
    f(v).to_int()
}

pub fn probe() -> i32 {
    apply(Fixed::from_int, 12)
}
