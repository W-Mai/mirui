// `Fixed64` constructors, constants and operators through the catalog;
// its two-word values cross native calls as word halves. Native: 5.
// expect: 5
use mirui::prelude::*;
use mirui::types::Fixed64;

fn probe() -> i32 {
    let a = Fixed64::from_fixed(Fixed::from_int(2)) + Fixed64::from_int(3) + Fixed64::ZERO;
    a.to_fixed().to_int()
}
