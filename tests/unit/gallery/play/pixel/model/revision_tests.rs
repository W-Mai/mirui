use super::*;

#[test]
fn exhausted_edit_revision_never_revalidates_an_old_snapshot() {
    let mut model = PixelModel {
        edit_revision: u64::MAX - 1,
        ..PixelModel::default()
    };
    model.select_frame(1);
    assert_eq!(model.selection_revision(), None);
    model.select_frame(0);
    assert_eq!(model.selection_revision(), None);
    assert!(model.replace_frame(PixelFrame::EMPTY).is_err());
}
