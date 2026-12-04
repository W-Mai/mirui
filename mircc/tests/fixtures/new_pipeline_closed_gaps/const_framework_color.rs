// `const C: Color = Color::rgb(..)` was rejected (M0220). Native: 3.
// Accepted by the old pipeline.
// It now runs the native thunk at compile time.
// expect: 3
use mirui::prelude::*;

const C: Color = Color::rgb(1, 2, 3);

fn probe() -> i32 {
    C.b as i32
}
