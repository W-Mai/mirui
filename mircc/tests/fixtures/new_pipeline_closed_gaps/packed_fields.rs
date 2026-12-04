// Fields of a packed native value (`Color`) read through their getters and
// written through their setters, directly, through `&mut` and inside a
// tuple; `+=` reads and writes back. Native: 271.
// expect: 271
use mirui::prelude::*;

fn bump(c: &mut Color) {
    c.g += 10;
}

fn probe() -> i32 {
    let mut c = Color::rgb(1, 2, 3);
    c.r = 200;
    bump(&mut c);
    let mut t = (0, Color::rgb(0, 0, 0));
    t.1.b = 50;
    c.r as i32 + c.g as i32 + c.b as i32 + t.1.b as i32 + (c.a as i32 - 255) + 6
}
