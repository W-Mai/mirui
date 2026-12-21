use super::{Candidate, PersistenceState};

#[test]
fn stale_confirmation_and_saturated_revisions_remain_pending() {
    let state = Candidate::default();
    assert!(state.pending());
    state.confirm(state.stamp());
    assert!(!state.pending());
    let old = state.stamp();
    state.changed();
    state.confirm(old);
    assert!(state.pending());
    state.confirm(state.stamp());
    assert!(!state.pending());
    state.revision.set(u64::MAX - 1);
    state.changed();
    state.confirm(u64::MAX);
    state.changed();
    assert_eq!(state.stamp(), u64::MAX);
    assert!(state.pending());
}
