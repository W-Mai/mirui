// `Fixed` implements `Ord` natively, but `max` / `min` are missing from the
// API catalog (M0205). Native: 3. Accepted by the old pipeline.
// expect: 3
use mirui::prelude::*;

fn probe() -> i32 {
    let a = Fixed::from_int(3);
    a.max(Fixed::ONE).min(Fixed::from_int(10)).to_int()
}
