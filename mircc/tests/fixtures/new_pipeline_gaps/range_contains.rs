// `Range::contains` is missing (M0205, no help). Native: 1.
// expect: 1
fn probe() -> i32 {
    let x = 3;
    if (0..5).contains(&x) { 1 } else { 0 }
}
