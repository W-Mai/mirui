// `bool::then` is missing (M0205) and its closure argument gets a second
// error (M0308). Native: 5.
// expect: 5
fn probe() -> i32 {
    (3 > 2).then(|| 5).unwrap_or(0)
}
