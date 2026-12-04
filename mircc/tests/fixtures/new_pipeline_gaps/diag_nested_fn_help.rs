// A fn item inside a fn body is rejected with help `move this item into a
// host extension crate`; moving it to module level works and is the
// alternative to suggest. The call then adds M0100 `cannot find value inner`.
// expect-errors: 1
// help-contains: module
fn probe() -> i32 {
    fn inner() -> i32 {
        9
    }
    inner()
}
