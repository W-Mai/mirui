use super::*;

#[cfg(feature = "std")]
#[test]
fn std_monotonic_across_calls() {
    let a = clock_now_ns();
    let b = clock_now_ns();
    let c = clock_now_ns();
    assert!(b >= a, "b={b} a={a}");
    assert!(c >= b, "c={c} b={b}");
    assert!(is_clock_installed());
}
