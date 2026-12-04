// Lossless numeric `.into()` and `From::from` between integer and float
// types. Native: 300 + 70000 + 5 + 2 = 70307.
// expect: 70307
fn widen(x: u16) -> u32 {
    x.into()
}

fn probe() -> i32 {
    let a: i32 = 300u16.into();
    let b: u64 = widen(70000u32 as u16).into();
    let f: f64 = 5i32.into();
    let g: f32 = f32::from(2u8);
    a + (b as i32 + 70000 - 4464) + f as i32 + g as i32
}
