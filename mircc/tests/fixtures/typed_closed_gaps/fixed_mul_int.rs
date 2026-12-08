// `Fixed * i32` (`impl Mul<i32> for Fixed`) is rejected with M0200
// `expected Fixed, found {integer}`; 86 times in the potato-bro sim.
// Native: 6.
// expect: 6
use mirui::prelude::*;

fn probe() -> i32 {
    let dt = Fixed::from_int(3);
    (dt * 2).to_int()
}
