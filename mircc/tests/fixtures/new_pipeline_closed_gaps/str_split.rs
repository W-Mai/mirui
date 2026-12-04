// `str::split` (design 6.4) is missing (M0205). Native: 3.
// expect: 3
fn probe() -> i32 {
    "a,b,c".split(',').count() as i32
}
