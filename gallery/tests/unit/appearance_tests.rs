#[test]
fn host_appearance_keeps_custom_palettes_and_selects_only_registered_family_members() {
    let mut app = mirui::gallery::demos::nearby::app_builder(
        mirui::surface::framebuf::FramebufSurface::headless(640, 480),
    )
    .build();
    for dark in [false, true] {
        let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
        assert!(app.themes().get(id).is_some());
        app.set_theme(id).unwrap();
    }
    mirui::gallery::showcase_theme::install(&mut app);
    for dark in [false, true] {
        let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
        assert!(app.themes().get(id).is_some());
        app.set_theme(id).unwrap();
    }
    let iris = app.spawn_root().id();
    mirui::gallery::demos::iris::setup_app(&mut app, iris);
    for dark in [false, true] {
        let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
        assert!(app.themes().get(id).is_some());
        app.set_theme(id).unwrap();
        assert_eq!(app.theme().id().as_str(), id);
    }
    let root = app.spawn_root().id();
    mirui::gallery::demos::nearby::setup_app(&mut app, root);
    assert_eq!(app.theme().id().as_str(), "forest");
    assert_eq!(
        super::appearance_theme_id(app.theme().id().as_str(), true),
        None
    );
    assert_eq!(
        super::appearance_theme_id(app.theme().id().as_str(), false),
        None
    );
}
