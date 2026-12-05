// A numeric literal passed to a `T: Into<Fixed>` parameter takes the one
// `From` source of its kind, as rustc infers: a float literal is `f32`, an
// integer literal falls back to `i32`. Native: 7.
// expect: 7
use mirui::prelude::*;

fn fixed<T: Into<Fixed>>(value: T) -> Fixed {
    value.into()
}

fn probe() -> i32 {
    (fixed(5.5) + fixed(2)).to_int()
}
