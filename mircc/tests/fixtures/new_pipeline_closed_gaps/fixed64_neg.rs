// Unary `-` on a `Fixed64` runs its native `Neg` impl, as on a value, a
// field and a negated sum. Native: -3 * 100 + 7 * 10 + 5 = -225.
// expect: -225
use mirui::types::Fixed64;

struct Span {
    lo: Fixed64,
}

fn probe() -> i32 {
    let a = -Fixed64::from_int(3);
    let s = Span { lo: Fixed64::from_int(-7) };
    let b = -s.lo;
    let c = -(Fixed64::from_int(2) + Fixed64::from_int(-7));
    a.to_fixed().to_int() * 100 + b.to_fixed().to_int() * 10 + c.to_fixed().to_int()
}
