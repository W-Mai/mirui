use super::ModelLifetime;

#[test]
fn retired_incarnations_never_become_live_again() {
    let lifetime = ModelLifetime::new();
    assert_eq!(lifetime.current(), None);
    assert!(lifetime.activate());
    let first = lifetime.current().unwrap();
    assert!(lifetime.activate());
    assert_eq!(lifetime.current(), Some(first));
    lifetime.retire();
    lifetime.retire();
    assert_eq!(lifetime.current(), None);
    assert!(lifetime.activate());
    assert!(lifetime.current().unwrap() > first);
}

#[test]
fn exhausted_incarnation_cannot_wrap_or_be_reactivated() {
    let lifetime = ModelLifetime::new();
    lifetime.generation.set(u64::MAX - 1);
    assert!(lifetime.activate());
    assert_eq!(lifetime.current(), Some(u64::MAX));
    lifetime.retire();
    assert!(!lifetime.activate());
    assert_eq!(lifetime.current(), None);
    assert!(!lifetime.activate());
}

#[test]
fn retirement_watch_is_shared_and_cannot_follow_the_next_incarnation() {
    let lifetime = ModelLifetime::new();
    assert!(lifetime.activate());
    let first = lifetime.retirement_signal();
    let second = lifetime.retirement_signal();
    assert!(first.get() && second.get());
    lifetime.retire();
    assert!(!first.get() && !second.get());
    assert!(lifetime.activate());
    let replacement = lifetime.retirement_signal();
    assert!(replacement.get());
    assert!(!first.get() && !second.get());
}
