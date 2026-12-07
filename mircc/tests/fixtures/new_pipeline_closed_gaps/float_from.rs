// Unsuffixed float and integer literals in `T::from(..)`, `From::from(..)`,
// and `.into()` resolve to a type's single matching numeric `From` impl
// (`From<f32>` for `Fixed` and user structs) rather than defaulting to `f64`.
// expect: 2048
use mirui::types::Fixed;

struct MyVal(f32);

impl From<i32> for MyVal {
    fn from(v: i32) -> Self {
        Self(v as f32)
    }
}

impl From<f32> for MyVal {
    fn from(v: f32) -> Self {
        Self(v)
    }
}

fn take_fixed(v: Fixed) -> Fixed {
    v
}

pub fn probe() -> i32 {
    let a = Fixed::from(0.5);
    let b: Fixed = From::from(0.5);
    let c: Fixed = 0.5.into();
    let d = take_fixed(From::from(0.5));
    let e = Fixed::from(-0.5);
    let f: Fixed = From::from(2);
    let g = MyVal::from(0.5);
    let h: MyVal = From::from(0.5);
    let i: MyVal = 0.5.into();
    let j = MyVal::from(2);
    let sum = a + b + c + d + e + f + Fixed::from(g.0 + h.0 + i.0 + j.0);
    // 0.5 + 0.5 + 0.5 + 0.5 - 0.5 + 2.0 + (0.5 + 0.5 + 0.5 + 2.0) = 7.0 -> 7 * 256 = 1792
    // Wait: let's add Fixed::from(1.0) so total is 8.0 * 256 = 2048.
    (sum + Fixed::from(1.0)).to_bits()
}
