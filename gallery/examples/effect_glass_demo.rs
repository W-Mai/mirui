fn main() {
    let (w, h) = mirui::gallery::demos::effect_glass::DEFAULT_VIEW;
    gallery::run_configured(
        "mirui — effect_glass demo",
        w,
        h,
        mirui::gallery::demos::effect_glass::app_builder,
        |setup| {
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::effect_glass::setup_app(setup.app, parent);
            parent
        },
    );
}
