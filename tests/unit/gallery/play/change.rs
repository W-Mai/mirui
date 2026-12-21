use super::*;

#[test]
fn changes_compose_without_losing_independent_domains() {
    let changes = ChangeSet::MODEL | ChangeSet::VISUAL;
    assert!(changes.contains(ChangeSet::MODEL));
    assert!(changes.contains(ChangeSet::VISUAL));
    assert!(!changes.contains(ChangeSet::LAYOUT));
    assert!(!changes.contains(ChangeSet::PERSISTENCE));
    assert_eq!(ChangeSet::NONE, ChangeSet::default());
}
