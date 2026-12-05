// `x.into()` needs `From` of the source type on the target (E0277).
// expect-errors: 1
struct Meters(i32);

impl From<i32> for Meters {
    fn from(v: i32) -> Meters {
        Meters(v)
    }
}

pub fn probe() -> i32 {
    let m: Meters = 3u8.into();
    m.0
}
