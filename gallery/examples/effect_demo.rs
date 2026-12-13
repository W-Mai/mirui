fn main() {
    let (w, h) = mirui::gallery::demos::effect_panels::DEFAULT_VIEW;
    gallery::run_configured(
        "mirui — effect widget demo",
        w,
        h,
        mirui::gallery::demos::effect_panels::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::effect_panels::setup_app(setup.app, parent);
            parent
        },
    );
}
