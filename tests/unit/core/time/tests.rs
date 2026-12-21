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

#[cfg(feature = "std")]
#[test]
fn mock_overrides_when_installed() {
    let _guard = mock::install();
    mock::set_ns(42);
    assert_eq!(clock_now_ns(), 42);
    mock::advance_ms(1);
    assert_eq!(clock_now_ns(), 42 + 1_000_000);
}

#[cfg(feature = "std")]
#[test]
fn mock_uninstall_restores_real_clock() {
    {
        let _guard = mock::install();
        mock::set_ns(123);
        assert_eq!(clock_now_ns(), 123);
    }
    let real = clock_now_ns();
    assert_ne!(real, 123);
}
