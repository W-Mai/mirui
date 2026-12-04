// `Fixed64` items are missing from the API catalog (M0106): `from_fixed`,
// `from_int`, `ZERO`. Native: 5.
// expect: 5
use mirui::prelude::*;
use mirui::types::Fixed64;

fn probe() -> i32 {
    let a = Fixed64::from_fixed(Fixed::from_int(2)) + Fixed64::from_int(3) + Fixed64::ZERO;
    a.to_fixed().to_int()
}
