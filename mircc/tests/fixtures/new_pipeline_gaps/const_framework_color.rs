// `const C: Color = Color::rgb(..)` is rejected (M0220). Native: 3.
// Accepted by the old pipeline.
// expect: 3
use mirui::prelude::*;

const C: Color = Color::rgb(1, 2, 3);

fn probe() -> i32 {
    C.b as i32
}
