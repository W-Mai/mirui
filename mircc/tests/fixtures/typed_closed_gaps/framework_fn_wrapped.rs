// A framework function wrapped in a closure works where a function value
// is taken: an adapter's argument and a `fn` pointer.
// expect: 1206
use mirui::types::Fixed;

fn apply(f: fn(i32) -> Fixed, v: i32) -> i32 {
    f(v).to_int()
}

pub fn probe() -> i32 {
    let total: i32 = [1, 2, 3]
        .iter()
        .map(|v| Fixed::from_int(*v))
        .map(|f| f.to_int())
        .sum();
    apply(|v| Fixed::from_int(v), 12) * 100 + total
}
