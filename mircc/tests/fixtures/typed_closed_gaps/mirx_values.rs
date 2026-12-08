// `mirx`'s value types at their `mirx` paths: colors, fixed-point values,
// points, transforms, line caps and gradient stops build as native, in a
// constant stop table too, and values convert to and from mirui's own.
// Native: 1 + 10 + 100 + 1000 + 10000 + 100000 = 111111.
// expect: 111111
use mirx::scene::{GradientStop, LineCap, SpreadMode};
use mirx::types::{Color, Fixed, Point, Transform};

const STOPS: &[GradientStop] = &[
    GradientStop {
        offset: Fixed::ZERO,
        color: Color::rgb(52, 196, 176),
    },
    GradientStop {
        offset: Fixed::from_ratio(55, 100),
        color: Color::rgba(68, 138, 224, 128),
    },
    GradientStop {
        offset: Fixed::ONE,
        color: Color::rgb(246, 176, 72),
    },
];

fn probe() -> i32 {
    let c = Color::rgb(1, 2, 3);
    let color = c.r as i32 + c.g as i32 + c.b as i32 == 6 && c.a == 255;
    let mid = STOPS[1];
    let stop = mid.color.a == 128 && mid.offset == Fixed::from_ratio(55, 100);
    let p: Point = mirui::types::Point::new(3, 4).into();
    let back: mirui::types::Point = p.into();
    let point = back == mirui::types::Point::new(3, 4);
    let t = Transform::translate(Fixed::from_int(5), Fixed::ZERO);
    let transform = t.tx == Fixed::from_int(5) && Transform::IDENTITY.m00 == Fixed::ONE;
    let enums = LineCap::Round != LineCap::Butt && SpreadMode::Pad == SpreadMode::Pad;
    let f: mirui::types::Fixed = Fixed::from_int(7).into();
    let fixed = f == mirui::types::Fixed::from_int(7);
    color as i32
        + 10 * stop as i32
        + 100 * point as i32
        + 1000 * transform as i32
        + 10000 * enums as i32
        + 100000 * fixed as i32
}
