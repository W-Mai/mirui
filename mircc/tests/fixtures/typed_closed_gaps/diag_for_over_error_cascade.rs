// A `for` loop over an expression whose type is already an error adds an
// M0312 diagnostic with an empty message (202 in the corpus), on top of
// the original error.
// expect-errors: 1
fn probe() -> i32 {
    let mut s = 0;
    for x in missing() {
        s += x;
    }
    s
}
