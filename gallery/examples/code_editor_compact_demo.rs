fn main() {
    let (width, height) = mirui::gallery::demos::code_editor_compact::VIEWPORT;
    gallery::run(
        "mirui — Code Editor Compact (100K)",
        width,
        height,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::code_editor_compact::setup_app(setup.app, parent);
            parent
        },
    );
}
