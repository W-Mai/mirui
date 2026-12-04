// `{:?}` and `{:>N?}` of a described type run its native `Debug` with the
// placeholder's spec; a derived `Debug` over it forwards each field.
// expect: 1
use mirui::prelude::*;

#[derive(Debug)]
struct Swatch {
    c: Color,
}

fn probe() -> i32 {
    let c = Color::rgb(1, 2, 3);
    let a = format!("{:?}", c) == "Color { r: 1, g: 2, b: 3, a: 255 }";
    let b = format!("{:?}", Swatch { c }) == "Swatch { c: Color { r: 1, g: 2, b: 3, a: 255 } }";
    let w = format!("[{:>6?}]", Fixed::from_int(1)) == "[Fixed(1)]";
    if a && b && w { 1 } else { 0 }
}
