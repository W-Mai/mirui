fn main() {
    let (w, h) = mirui::gallery::demos::offscreen_modal::DEFAULT_VIEW;
    gallery::run_configured(
        "mirui — OffscreenRender + WidgetTransform animation (auto-toggle 5s)",
        w,
        h,
        mirui::gallery::demos::offscreen_modal::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::offscreen_modal::setup_app(setup.app, parent);
            parent
        },
    );
}
