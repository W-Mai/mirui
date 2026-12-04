// `Color` fields (`r`, `g`, `b`, `a` are public) are not found (M0204).
// Native: 7.
// expect: 7
use mirui::prelude::*;

fn probe() -> i32 {
    let c = Color::rgb(1, 2, 3);
    c.a as i32 / 255 + c.b as i32 + c.g as i32 * 2 - 1
}
