// A `const` block with a `let mut` binding and packed field writes.
// Native: r = 200, g = 2 + 10 -> 212.
// expect: 212
use mirui::prelude::*;

const C: Color = {
    let mut c = Color::rgb(1, 2, 3);
    c.r = 200;
    c.g += 10;
    c
};

fn probe() -> i32 {
    C.r as i32 + C.g as i32
}
