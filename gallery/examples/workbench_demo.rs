fn main() {
    gallery::run("mirui - workbench demo", 480, 360, |setup| {
        let parent = setup.app.spawn_root().id();
        mirui::gallery::demos::workbench::setup_app(setup.app, parent);
        parent
    });
}
