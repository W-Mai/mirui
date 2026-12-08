// `From` impls the API catalog describes: `T::from(x)` and `x.into()`
// pick the impl whose source is the argument's type, and a literal takes
// the one source of its kind, as rustc selects among the impls. A value
// of the type itself converts through `impl<T> From<T> for T`.
// expect: 19
use mirui::types::Fixed;

fn probe() -> i32 {
    let a = Fixed::from(7);
    let b: Fixed = 3.into();
    let c = Fixed::from(2u16);
    let d: Fixed = 1u16.into();
    let e = Fixed::from(a);
    let f: Fixed = b.into();
    (a + b + c + d + e - f + Fixed::from(2)).to_int()
}
