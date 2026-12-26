fn main() {
    let (width, height) = mirui::gallery::demos::code_editor::VIEWPORT;
    gallery::run("mirui — Code Editor (100K)", width, height, |setup| {
        let parent = setup.app.spawn_root().id();
        mirui::gallery::demos::code_editor::setup_app(setup.app, parent);
        parent
    });
}
