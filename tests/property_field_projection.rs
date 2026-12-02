use mirui::core::reactive::Signal;
use mirui::prelude::*;

#[test]
fn builder_projection_drives_multiple_bindings_through_the_app() {
    let mut app = App::headless(64, 64);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    let source = Signal::new(12);
    let read = source.clone();
    let panel = app.compose(root, |cx| {
        let size = cx.animated_value(SNAPPY, move || read.get());
        ui! {
            View (width: ${ size.get() }, height: ${ size.get() })
        }
    });
    let size = |app: &App<_, _>| {
        let rect = &app.world.get::<mirui::ui::ComputedRect>(panel).unwrap().0;
        (rect.w, rect.h)
    };

    app.render().unwrap();
    assert_eq!(size(&app), (Fixed::from_int(12), Fixed::from_int(12)));

    without_animation(|| source.set(24));
    app.render_dirty().unwrap();
    assert_eq!(size(&app), (Fixed::from_int(24), Fixed::from_int(24)));

    app.set_motion_policy(MotionPolicy::Reduced);
    source.set(36);
    app.render_dirty().unwrap();
    assert_eq!(size(&app), (Fixed::from_int(36), Fixed::from_int(36)));
}
