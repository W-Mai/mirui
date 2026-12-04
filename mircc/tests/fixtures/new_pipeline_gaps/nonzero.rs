// `core::num::NonZeroU16`: `new`, `get`, `MIN`. Native: 7 + 1 + 1 = 9.
// expect: 9
use core::num::NonZeroU16;

fn probe() -> i32 {
    let a = NonZeroU16::new(7).unwrap();
    let none = NonZeroU16::new(0).is_none();
    a.get() as i32 + NonZeroU16::MIN.get() as i32 + none as i32
}
