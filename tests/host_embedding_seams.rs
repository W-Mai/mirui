use std::time::{Duration, Instant};

use mirui::app::App;
use mirui::app::lifecycle::SuspendRequest;
use mirui::app::plugins::FrameRateCapPlugin;
use mirui::ecs::{DeltaTimeMs, MonoClock};
use mirui::input::event::dispatch_input;
use mirui::input::event::focus::FocusState;
use mirui::input::event::input::{InputEvent, PointerKind};
use mirui::surface::FramebufferAccess;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::Hidden;
use mirui::ui::Style;
use mirui::ui::dirty::Dirty;
use mirui::ui::layout::{FlexDirection, LayoutStyle};
use mirui::ui::widgets::{Button, TextInput};

const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

fn sized_style(width: i32, height: i32) -> Style {
    Style {
        layout: LayoutStyle {
            width: Dimension::px(width),
            height: Dimension::px(height),
            ..LayoutStyle::default()
        },
        ..Style::default()
    }
}

#[test]
fn hit_test_and_wants_pointer_and_keyboard_report_active_ui_capture() {
    let mut app = App::headless(120, 100);
    let root = app
        .spawn_root()
        .transparent()
        .direction(FlexDirection::Column)
        .id();

    let (button, input) = app.compose(root, |tree| {
        let button = tree.spawn(
            Button::build()
                .style(sized_style(40, 20))
                .normal_color(Color::rgb(20, 120, 220)),
        );
        let input = tree.spawn(TextInput::build().style(sized_style(60, 20)));
        (button, input)
    });

    app.step();

    // Outside interactive widgets on transparent HUD background.
    assert_eq!(
        app.hit_test(Fixed::from_int(100), Fixed::from_int(80)),
        None
    );
    assert!(!app.wants_pointer());
    assert!(!app.wants_pointer_at(Fixed::from_int(100), Fixed::from_int(80)));
    assert!(!app.wants_keyboard());

    // Inside button bounds.
    assert_eq!(
        app.hit_test(Fixed::from_int(10), Fixed::from_int(10)),
        Some(button)
    );
    assert!(app.wants_pointer_at(Fixed::from_int(10), Fixed::from_int(10)));

    // Pointer down captures interaction even after cursor moves outside button bounds.
    dispatch_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(10),
            y: Fixed::from_int(10),
        },
        0,
        120,
        100,
    );
    assert!(app.wants_pointer());
    assert!(app.wants_pointer_at(Fixed::from_int(100), Fixed::from_int(80)));

    // Release clears pointer capture.
    dispatch_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerUp {
            button: mirui::surface::PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(100),
            y: Fixed::from_int(80),
        },
        16,
        120,
        100,
    );
    assert!(!app.wants_pointer());
    assert!(!app.wants_pointer_at(Fixed::from_int(100), Fixed::from_int(80)));

    // Focused live visible widget claims keyboard; hiding it releases keyboard claim.
    app.world.insert_resource(FocusState {
        focused: Some(input),
    });
    assert!(app.wants_keyboard());

    app.world.insert(input, Hidden);
    assert!(!app.wants_keyboard());
}

#[test]
fn manual_mono_clock_drives_independent_app_instances_without_globals() {
    let mut app_a = App::headless(32, 32);
    app_a.with_default_systems();
    app_a.add_resource(MonoClock::manual(1_000_000_000));
    app_a.spawn_root().id();

    let mut app_b = App::headless(32, 32);
    app_b.with_default_systems();
    app_b.add_resource(MonoClock::manual(5_000_000_000));
    app_b.spawn_root().id();

    app_a
        .world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(32);
    app_a.step();
    app_b.step();

    assert_eq!(app_a.world.resource::<MonoClock>().unwrap().now_ms(), 1_032);
    assert_eq!(app_b.world.resource::<MonoClock>().unwrap().now_ms(), 5_000);
    assert_eq!(app_a.world.resource::<DeltaTimeMs>().unwrap().0, 32);
    assert_eq!(app_b.world.resource::<DeltaTimeMs>().unwrap().0, 1);
}

#[test]
fn hidden_transparent_root_clears_to_transparent_not_surface() {
    for use_transparent_helper in [true, false] {
        let mut app = App::headless(16, 16);
        let root = if use_transparent_helper {
            app.spawn_root().transparent().id()
        } else {
            app.spawn_root().bg_color(TRANSPARENT).id()
        };

        app.compose(root, |tree| {
            tree.spawn(
                Button::build()
                    .style(sized_style(8, 8))
                    .normal_color(Color::rgb(240, 20, 30)),
            );
        });

        app.world.insert(root, Dirty);
        app.render_dirty().unwrap();
        {
            let fb = app.backend.framebuffer();
            let pixels = fb.read_pixels().unwrap();
            assert_eq!(pixels.get_pixel(2, 2), Color::rgb(240, 20, 30));
            assert_eq!(pixels.get_pixel(12, 12), TRANSPARENT);
        }

        app.world.insert(root, Hidden);
        app.render_dirty().unwrap();
        {
            let fb = app.backend.framebuffer();
            let pixels = fb.read_pixels().unwrap();
            assert_eq!(pixels.get_pixel(2, 2), TRANSPARENT);
            assert_eq!(pixels.get_pixel(12, 12), TRANSPARENT);
        }

        let snap = app.snapshot().unwrap().unwrap();
        assert_eq!(snap.read_pixels().unwrap().get_pixel(2, 2), TRANSPARENT);
    }
}

#[test]
fn app_step_is_non_blocking_when_suspended_or_frame_capped() {
    let mut app = App::headless(16, 16);
    app.add_resource(MonoClock::from_time_source());
    app.add_plugin(FrameRateCapPlugin::new(10));
    app.spawn_root().id();
    app.step();

    // Suspend the app; App::tick() would sleep 50ms per frame + frame cap.
    app.world.insert_resource(SuspendRequest::Suspend);
    let started = Instant::now();
    for _ in 0..5 {
        assert!(!app.step());
    }
    assert!(
        started.elapsed() < Duration::from_millis(40),
        "App::step() must not block caller thread (elapsed: {:?})",
        started.elapsed()
    );
}
