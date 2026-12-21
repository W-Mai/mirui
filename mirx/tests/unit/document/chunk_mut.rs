use super::*;
use crate::meta::{MetaEntry, MetaValueRef};

#[test]
fn typed_replacement_and_explicit_edits_stay_scoped_to_the_handle() {
    let mut original = Meta::new();
    original.push(MetaEntry::text("name", "before")).unwrap();
    let mut document = Document::new();
    let id = document.push_meta(&original).unwrap();

    let mut replacement = Meta::new();
    replacement.push(MetaEntry::text("name", "after")).unwrap();
    document
        .get_mut(id)
        .unwrap()
        .replace_meta(&replacement)
        .unwrap();
    let mut edit = document.get_mut(id).unwrap().edit_meta().unwrap();
    edit.push(MetaEntry::text("kind", "asset")).unwrap();
    edit.commit().unwrap();

    let mut discarded = document.get_mut(id).unwrap().edit_meta().unwrap();
    discarded
        .push(MetaEntry::text("discarded", "true"))
        .unwrap();
    drop(discarded);

    let view = document.meta_at(id).unwrap();
    assert_eq!(view.len(), 2);
    assert_eq!(
        view.get_first("name").unwrap().value,
        MetaValueRef::Text("after")
    );
    assert_eq!(
        view.get_first("kind").unwrap().value,
        MetaValueRef::Text("asset")
    );
    assert!(view.get_first("discarded").is_none());
}
