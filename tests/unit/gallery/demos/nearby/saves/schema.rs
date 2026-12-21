use super::*;
#[test]
fn file_actions_are_derived_from_owned_record_kinds() {
    let mut r = Record {
        key: "x".into(),
        kind: Kind::Sram,
        slot: None,
        title: String::new(),
        path: String::new(),
        bytes: 1,
        modified: 0,
        time_label: String::new(),
        revision: String::new(),
        thumbnail: String::new(),
        thumbnail_size: (0, 0),
        thumbnail_revision: None,
        source: SourceMatch::Unrecorded,
        core: String::new(),
    };
    assert!(r.can(Operation::Backup));
    assert!(!r.can(Operation::Delete));
    assert!(!r.can(Operation::Load));
    r.kind = Kind::State;
    assert!(r.can(Operation::Load));
    r.source = SourceMatch::Conflict;
    assert!(!r.can(Operation::Load));
    r.kind = Kind::Backup;
    assert!(!r.can(Operation::Restore));
    assert!(!r.can(Operation::Backup));
}
