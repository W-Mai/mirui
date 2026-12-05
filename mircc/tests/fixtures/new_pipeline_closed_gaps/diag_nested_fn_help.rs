// A fn item inside a fn body is accepted, as rustc accepts it (it used to
// be rejected with a help to move it to module level).
// expect: 9
fn probe() -> i32 {
    fn inner() -> i32 {
        9
    }
    inner()
}
