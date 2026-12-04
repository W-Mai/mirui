// A range stored in a variable is not iterable (M0312); design 6.3 lists
// `for` over ranges. Native: 10.
// expect: 10
fn probe() -> i32 {
    let r = 0..5;
    let mut s = 0;
    for i in r {
        s += i;
    }
    s
}
