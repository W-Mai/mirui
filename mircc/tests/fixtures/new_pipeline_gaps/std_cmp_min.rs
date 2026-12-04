// `core::cmp::min` / `max` are not found (M0100, no help). Native: 7.
// expect: 7
fn probe() -> i32 {
    core::cmp::min(3, 4) + core::cmp::max(3, 4)
}
