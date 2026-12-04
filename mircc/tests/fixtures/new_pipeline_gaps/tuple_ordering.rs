// Ordering comparison on tuples is rejected (M0207); tuples and comparisons
// are design 6.1 / 6.3. Native: 1.
// expect: 1
fn probe() -> i32 {
    if (1, 2) < (1, 3) { 1 } else { 0 }
}
