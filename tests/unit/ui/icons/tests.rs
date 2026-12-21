use super::*;
use crate::render::path::PathCmd;

fn all_icons() -> impl Iterator<Item = IconAsset> {
    IconId::ALL.iter().copied().map(IconAsset::from)
}

#[test]
fn icon_set_has_twenty_icons() {
    assert_eq!(all_icons().count(), 20);
}

#[test]
fn icon_asset_converts_to_a_borrowed_path() {
    let path = Path::from(ICON_HOME);
    assert!(path.is_borrowed());
    assert_eq!(IconAsset::VIEWBOX, 24);
}

#[test]
fn every_icon_starts_with_moveto_and_is_closed() {
    for (i, icon) in all_icons().enumerate() {
        let icon = icon.path();
        assert!(!icon.cmds.is_empty(), "icon {i} empty");
        assert!(
            matches!(icon.cmds[0], PathCmd::MoveTo(_)),
            "icon {i} missing MoveTo at index 0",
        );
        assert!(
            icon.cmds.iter().any(|c| matches!(c, PathCmd::Close)),
            "icon {i} missing Close",
        );
    }
}
