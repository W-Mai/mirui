fn main() {
    let (w, h) = mirui::gallery::demos::offscreen::DEFAULT_VIEW;
    gallery::run_configured(
        "mirui — OffscreenRender demo (auto-toggle every 5s)",
        w,
        h,
        mirui::gallery::demos::offscreen::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::offscreen::setup_app(setup.app, parent);
            parent
        },
    );
}
