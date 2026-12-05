// `<`, `<=`, `>`, `>=` on a described type deriving `PartialOrd` go
// through its described comparison methods.
// expect: 1011
use mirui::types::Fixed64;

pub fn probe() -> i32 {
    let a = Fixed64::from_int(3);
    let b = Fixed64::from_int(5);
    i32::from(a < b) * 1000 + i32::from(a > b) * 100 + i32::from(b >= b) * 10 + i32::from(a <= b)
}
