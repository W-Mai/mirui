// `Ord` methods on an integer variable whose type falls back to `i32`:
// rejected as an ambiguous numeric type (M0217); rustc accepts trait methods
// here (only inherent ones such as `abs` need a suffix). Native: 8.
// Accepted by the old pipeline.
// expect: 8
fn probe() -> i32 {
    let a = 15;
    a.min(10).max(2).clamp(3, 8)
}
