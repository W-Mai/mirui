// `+=` / `-=` on `Fixed64` locals, struct fields and array elements go
// through its native `AddAssign` / `SubAssign`. Native: 17.
// expect: 17
use mirui::prelude::*;
use mirui::types::Fixed64;

struct Acc {
    v: Fixed64,
}

fn probe() -> i32 {
    let mut a = Fixed64::from_int(2);
    a += Fixed64::from_int(5);
    a -= Fixed64::from_int(1);
    let mut acc = Acc { v: Fixed64::ZERO };
    acc.v += a;
    acc.v += a;
    acc.v -= Fixed64::from_int(2);
    let mut arr = [Fixed64::ONE; 2];
    arr[1] += acc.v;
    (arr[1] + a).to_fixed().to_int()
}
