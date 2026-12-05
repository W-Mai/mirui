// A macro neither the module nor the standard set defines is rejected,
// with how to provide it.
// expect-errors: 1
// help-contains: define this one with `macro_rules!` in the module
pub fn probe() -> i32 {
    unknown_helper!(3)
}
