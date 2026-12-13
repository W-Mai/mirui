fn main() {
    let (width, height) = mirui::gallery::demos::page_studio::DEMO_SIZE
        .fixed_size()
        .expect("Page Studio has a fixed canvas size");
    gallery::run_configured(
        "mirui — Page Studio",
        width,
        height,
        mirui::gallery::demos::page_studio::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::page_studio::setup_app(setup.app, parent);
            parent
        },
    );
}
