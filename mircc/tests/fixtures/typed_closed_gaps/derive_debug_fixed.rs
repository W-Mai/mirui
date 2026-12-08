// `#[derive(Debug)]` on a struct with a `Fixed` field is rejected with
// M0205 `Fixed does not implement Debug` (the cause of most potato-bro sim
// first errors). Native: 2.
// expect: 2
use mirui::prelude::*;

#[derive(Clone, Copy, Debug)]
struct Body {
    x: Fixed,
}

fn probe() -> i32 {
    let b = Body { x: Fixed::from_int(2) };
    b.x.to_int()
}
