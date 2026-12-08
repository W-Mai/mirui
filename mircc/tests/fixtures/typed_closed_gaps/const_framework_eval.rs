// `const` framework callables run at compile time through their native
// thunk: an array length, a `static`, `Fixed::from_f32` rounding and a
// const table all hold native's exact values. Native: 403258.
// expect: 403258
use mirui::prelude::*;

const LEN: usize = Fixed::from_int(3).to_int() as usize;
const TENTH: Fixed = Fixed::from_f32(0.1);
static SPEED: Fixed = Fixed::from_int(5);
const C: Color = Color::rgb(1, 2, 3);
const T: [Fixed; 2] = [Fixed::ONE, Fixed::from_int(4)];

fn probe() -> i32 {
    let a = [7i32; LEN];
    a.len() as i32 * 1000
        + TENTH.to_bits() * 10
        + SPEED.to_int()
        + C.b as i32
        + T[1].to_int() * 100000
}
