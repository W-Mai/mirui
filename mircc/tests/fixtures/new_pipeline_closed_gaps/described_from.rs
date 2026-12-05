// `From` impls the API catalog describes: `T::from(x)` and `x.into()`
// pick the impl whose source is the argument's type, and a literal takes
// the one source of its kind, as rustc selects among the impls.
// expect: 13
use mirui::types::Fixed;

fn probe() -> i32 {
    let a = Fixed::from(7);
    let b: Fixed = 3.into();
    let c = Fixed::from(2u16);
    let d: Fixed = 1u16.into();
    (a + b + c + d).to_int()
}
