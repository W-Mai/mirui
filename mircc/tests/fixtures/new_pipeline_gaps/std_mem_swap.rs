// `core::mem::swap` is not found (M0100, no help). Native: 2.
// expect: 2
fn probe() -> i32 {
    let mut a = 1;
    let mut b = 2;
    core::mem::swap(&mut a, &mut b);
    a
}
