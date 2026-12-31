fn main() {
    let (w, h) = mirui::gallery::demos::material_studio::VIEWPORT;
    gallery::run("mirui - Material Studio", w, h, |setup| {
        let parent = setup.app.spawn_root().id();
        mirui::gallery::demos::material_studio::setup_app(setup.app, parent);
        parent
    });
}
