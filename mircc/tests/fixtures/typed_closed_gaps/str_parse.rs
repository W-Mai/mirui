// `str::parse` (design 6.4) is missing (M0205). Native: 42.
// expect: 42
fn probe() -> i32 {
    "42".parse::<i32>().unwrap_or(0)
}
