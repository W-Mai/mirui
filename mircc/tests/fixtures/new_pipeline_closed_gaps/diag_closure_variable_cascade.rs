// A closure stored in a variable is rejected (design 6.3: use a named fn or
// a fn pointer; that alternative works), but two follow-on errors are added:
// M0201 `type annotations needed` on the binding and M0206 `_ is not
// callable` on each call. Design 7: failed items must not cascade.
// expect-errors: 1
fn probe() -> i32 {
    let f = |x: i32| x * 2;
    f(3)
}
