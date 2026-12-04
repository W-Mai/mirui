// Deferred initialisation `let a; a = 5;` is valid Rust without `mut` but
// is rejected with a misleading M0211 (`not declared mut`). Native: 5.
// expect: 5
fn probe() -> i32 {
    let a;
    a = 5;
    a
}
