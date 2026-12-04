// Derived `Debug` writes each field with `{:?}`, so framework fields use
// their native formatting.
// expect: 1
use mirui::prelude::*;

#[derive(Debug)]
struct Body {
    x: Fixed,
    tag: Option<(u8, char)>,
}

fn probe() -> i32 {
    let b = Body { x: Fixed::from_int(2), tag: Some((7, 'q')) };
    if format!("{:?}", b) == "Body { x: Fixed(2), tag: Some((7, 'q')) }" { 1 } else { 0 }
}
