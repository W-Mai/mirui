// Option equality: `o == Some(3)` is rejected with a span at 1:1
// (`expected &Option<i32>, found _`). Native: 1. Accepted by the old pipeline.
// expect: 1
fn probe() -> i32 {
    let o = Some(3);
    if o == Some(3) { 1 } else { 0 }
}
