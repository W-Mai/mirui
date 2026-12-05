// A literal whose type an error left unknown is not range-checked as an
// `i32`: rustc reports the unknown function only.
// expect-errors: 1
pub fn probe() -> i32 {
    let h = seed();
    let next = h.wrapping_mul(1099511628211);
    next as i32
}
