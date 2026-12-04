// A framework associated const in a const array initializer was rejected
// (M0220). Native: 1. Accepted by the old pipeline.
// It now runs the native thunk at compile time.
// expect: 1
use mirui::prelude::*;

const T: [Fixed; 2] = [Fixed::ONE, Fixed::ZERO];

fn probe() -> i32 {
    let i: usize = 0;
    T[i].to_int()
}
