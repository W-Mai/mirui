fn main() {
    let (w, h) = mirui::gallery::demos::widgets::DEFAULT_VIEW;
    gallery::run_configured(
        "mirui - widgets",
        w,
        h,
        mirui::gallery::demos::widgets::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::widgets::setup_app(setup.app, parent);
            parent
        },
    );
}
