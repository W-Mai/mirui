fn main() {
    let (w, h) = mirui::gallery::demos::workbench::VIEWPORT;
    gallery::run("mirui - Workbench", w, h, |setup| {
        let parent = setup.app.spawn_root().id();
        mirui::gallery::demos::workbench::setup_app(setup.app, parent);
        parent
    });
}
