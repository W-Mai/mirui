fn main() {
    let (width, height) = mirui::gallery::demos::chord_prompter::VIEWPORT;
    gallery::run_configured(
        "mirui — Chord Prompter",
        width,
        height,
        mirui::gallery::demos::chord_prompter::app_builder,
        |setup| {
            let root = setup.app.spawn_root().id();
            mirui::gallery::demos::chord_prompter::setup_app(setup.app, root);
            root
        },
    );
}
