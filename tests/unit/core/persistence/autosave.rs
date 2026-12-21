use super::*;

#[test]
fn interval_inputs_share_millisecond_semantics_without_narrowing() {
    let expected = Some(Duration::from_secs(1));
    assert_eq!(1000.try_into_duration(), expected);
    assert_eq!(1000_u64.try_into_duration(), expected);
    assert_eq!(Duration::from_secs(1).try_into_duration(), expected);
    assert_eq!((-1).try_into_duration(), None);
    assert_eq!(u128::MAX.try_into_duration(), None);
    let large = u128::from(u64::MAX) * 1000 + 999;
    assert_eq!(
        large.try_into_duration(),
        Some(Duration::new(u64::MAX, 999_000_000))
    );
    assert_eq!((large + 1).try_into_duration(), None);
}

#[test]
fn interval_configuration_and_missing_clock_do_not_create_elapsed_time() {
    let mut timer = Autosave::default();
    timer.configure(10);
    timer.reset(Some(0));
    assert!(!timer.due(Some(5_000_000)));
    timer.configure(-1);
    assert!(timer.due(Some(10_000_000)));
    timer.reset(Some(10_000_000));
    assert!(!timer.due(None));
    assert!(!timer.due(Some(100_000_000)));
    assert!(timer.due(Some(110_000_000)));
    timer.configure(0);
    assert!(!timer.enabled());
    assert!(!timer.due(Some(200_000_000)));
    timer.configure(Duration::from_nanos(1));
    assert!(!timer.due(Some(300_000_000)));
    assert!(timer.due(Some(300_000_001)));
    timer.configure(Duration::ZERO);
    assert!(!timer.enabled());
}

#[test]
fn nanosecond_deltas_preserve_submillisecond_and_long_intervals() {
    let mut timer = Autosave::default();
    timer.configure(Duration::from_nanos(500));
    timer.reset(Some(u64::MAX - 200));
    assert!(!timer.due(Some(98)));
    assert!(timer.due(Some(299)));

    timer.configure(Duration::from_secs(100 * 24 * 60 * 60));
    timer.reset(Some(0));
    assert!(!timer.due(Some(u64::from(u32::MAX) * 1_000_000)));
    assert!(timer.due(Some(100 * 24 * 60 * 60 * 1_000_000_000)));

    timer.configure(Duration::MAX);
    timer.reset(Some(0));
    assert!(!timer.due(Some(u64::MAX)));
    assert!(!timer.due(Some(u64::MAX - 1)));
}
