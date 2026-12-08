// A `const fn` from the framework in a const initializer was rejected
// (M0220 `framework functions cannot be called in constants`). Native: 3.
// Accepted by the old pipeline.
// It now runs the native thunk at compile time.
// expect: 3
use mirui::prelude::*;

const SPEEDS: [Fixed; 2] = [Fixed::from_int(1), Fixed::from_int(2)];

fn probe() -> i32 {
    SPEEDS[0].to_int() + SPEEDS[1].to_int()
}
