use super::*;
use crate::app::App;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::surface::CursorIcon;
use crate::test_support::tracked_allocations;
use crate::ui::Hidden;
use crate::ui::theme::WidgetState;
use crate::ui::view::PaintCtx;

#[test]
fn hsv_rgb_roundtrip_invariants() {
    let samples = [
        Color::rgb(0, 0, 0),
        Color::rgb(255, 255, 255),
        Color::rgb(255, 0, 0),
        Color::rgb(0, 255, 0),
        Color::rgb(0, 0, 255),
        Color::rgb(255, 255, 0),
        Color::rgb(0, 255, 255),
        Color::rgb(255, 0, 255),
        Color::rgb(128, 128, 128),
        Color::rgba(45, 130, 210, 123),
        Color::rgba(199, 63, 17, 1),
        Color::rgba(12, 240, 99, 0),
    ];

    for c in samples {
        let hsva = color_to_hsva(c);
        assert!(hsva.h >= 0.0 && hsva.h < 360.0);
        assert!(hsva.s >= 0.0 && hsva.s <= 1.0);
        assert!(hsva.v >= 0.0 && hsva.v <= 1.0);
        assert_eq!(hsva.a, c.a);

        let back = hsva_to_color(hsva);
        assert_eq!(back.a, c.a, "straight alpha must roundtrip identically");
        assert!(
            back.r.abs_diff(c.r) <= 1 && back.g.abs_diff(c.g) <= 1 && back.b.abs_diff(c.b) <= 1,
            "RGB roundtrip drift too large: {c:?} -> {hsva:?} -> {back:?}"
        );
    }
}

#[test]
fn hex_format_and_parse_roundtrip() {
    let mut buf = [0u8; 9];
    let c = Color::rgba(0x1A, 0x2B, 0x3C, 0x80);
    assert_eq!(format_hex(c, false, &mut buf), "#1A2B3C");
    assert_eq!(format_hex(c, true, &mut buf), "#1A2B3C80");

    assert_eq!(parse_hex("#1A2B3C80"), Some(c));
    assert_eq!(parse_hex("1a2b3c"), Some(Color::rgb(0x1A, 0x2B, 0x3C)));
    assert_eq!(parse_hex("#F0A"), Some(Color::rgb(0xFF, 0x00, 0xAA)));
    assert_eq!(
        parse_hex("#F0A8"),
        Some(Color::rgba(0xFF, 0x00, 0xAA, 0x88))
    );
    assert_eq!(parse_hex("invalid"), None);
    assert_eq!(parse_hex("#12345"), None);
}

#[test]
fn color_picker_preserves_hue_when_scrubbing_to_black_and_straight_alpha() {
    let mut picker = ColorPicker::new(Color::rgba(0, 255, 0, 128));
    assert!((picker.hsva.h - 120.0).abs() < 0.5);
    assert_eq!(picker.color.a, 128);

    let changed = picker.set_hsva(Hsva::new(120.0, 1.0, 0.0, 128));
    assert!(changed.is_some());
    assert_eq!(picker.color, Color::rgba(0, 0, 0, 128));
    assert!((picker.hsva.h - 120.0).abs() < 0.5);

    picker.set_hsva(Hsva::new(picker.hsva.h, 1.0, 1.0, 128));
    assert_eq!(picker.color, Color::rgba(0, 255, 0, 128));
}

#[test]
fn color_picker_popover_swatch_mode_opens_and_resolves_region_cursors() {
    let mut app = App::headless(320, 260);
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root).spawn(
        ColorPicker::build(Color::rgba(50, 100, 200, 255))
            .mode(ColorPickerMode::Popover)
            .show_alpha(true),
    );
    app.render().unwrap();
    assert!(!app.world.get::<ColorPicker>(entity).unwrap().open);

    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    assert_eq!(
        resolve_color_picker_cursor(&app.world, entity, true, true, Some((cx, cy))),
        Some(CursorIcon::Pointer)
    );

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: cx,
        y: cy,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: cx,
        y: cy,
    });
    app.render().unwrap();
    assert!(app.world.get::<ColorPicker>(entity).unwrap().open);
    let popup = app
        .world
        .get::<ColorPickerState>(entity)
        .and_then(|s| s.popup)
        .expect("popover created");
    assert!(!app.world.has::<Hidden>(popup));

    // Inside popup: SV square -> Crosshair, Hue bar -> Pointer, Hex box -> Text.
    let pop_rect = app.world.get::<ComputedRect>(popup).unwrap().0;
    let geom = panel_geometry(
        Rect::new(Fixed::ZERO, Fixed::ZERO, pop_rect.w, pop_rect.h),
        true,
    );
    assert_eq!(
        resolve_color_picker_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + geom.sv.x + Fixed::from_int(8),
                pop_rect.y + geom.sv.y + Fixed::from_int(8)
            ))
        ),
        Some(CursorIcon::Crosshair)
    );
    assert_eq!(
        resolve_color_picker_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + geom.hue.x + Fixed::from_int(8),
                pop_rect.y + geom.hue.y + Fixed::from_int(4)
            ))
        ),
        Some(CursorIcon::Pointer)
    );
    assert_eq!(
        resolve_color_picker_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + geom.hex_box.x + Fixed::from_int(8),
                pop_rect.y + geom.hex_box.y + Fixed::from_int(4)
            ))
        ),
        Some(CursorIcon::Text)
    );

    // Active drag cursor reflects active part cleanly.
    app.world
        .get_mut::<ColorPickerState>(entity)
        .unwrap()
        .active_part = ActivePart::SvSquare;
    assert_eq!(
        resolve_color_picker_active_cursor(&app.world),
        Some(CursorIcon::Crosshair)
    );
    app.world
        .get_mut::<ColorPickerState>(entity)
        .unwrap()
        .active_part = ActivePart::HueBar;
    assert_eq!(
        resolve_color_picker_active_cursor(&app.world),
        Some(CursorIcon::ColResize)
    );
    app.world
        .get_mut::<ColorPickerState>(entity)
        .unwrap()
        .active_part = ActivePart::None;
    assert_eq!(resolve_color_picker_active_cursor(&app.world), None);
}

#[test]
fn color_picker_steady_state_render_performs_zero_allocations() {
    let mut world = World::new();
    world.insert_resource(Theme::dark());
    let entity = world.spawn_empty();
    let picker = ColorPicker::new(Color::rgba(120, 40, 200, 180));
    let state = ColorPickerState::new(&picker);
    world.insert(entity, picker);
    world.insert(entity, state);

    let render = view().render().unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 220, 210);
    let mut renderer = crate::test_support::StubRenderer {
        route: crate::render::renderer::RenderRoute::Native,
        flushes: 0,
        submits: 0,
        fail_flush: None,
    };
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );
    assert_eq!(
        tracked_allocations(|| render(&world, entity, &mut paint)),
        0
    );
}

#[test]
fn hsv_to_rgb_handles_non_finite_channels_without_panicking() {
    assert_eq!(hsv_to_rgb(f32::NAN, f32::NAN, f32::NAN), (0, 0, 0));
    assert_eq!(hsv_to_rgb(f32::INFINITY, 1.0, 1.0), (255, 0, 0));
    assert_eq!(hsv_to_rgb(120.0, f32::NAN, 0.5), (128, 128, 128));
    assert_eq!(hsv_to_rgb(120.0, 1.0, f32::NEG_INFINITY), (0, 0, 0));

    let mut picker = ColorPicker::new(Color::rgb(255, 0, 0));
    let _ = picker.set_hsva(Hsva::new(f32::NAN, f32::NAN, f32::INFINITY, 128));
    assert!(picker.hsva.h.is_finite() && picker.hsva.s.is_finite() && picker.hsva.v.is_finite());
    assert_eq!(picker.hsva.s, 0.0);
    assert_eq!(picker.hsva.v, 0.0);

    let mut state = ColorPickerState::new(&picker);
    state.cached_hue = f32::NAN;
    let _ = picker.set_hsva(Hsva::new(120.0, 1.0, 1.0, 255));
    state.sync_paints(&picker);
    assert_eq!(state.cached_hue, 120.0);
}

#[test]
fn open_color_picker_popup_does_not_invalidate_on_idle_frames_and_hex_escape_stays_open() {
    let mut app = App::headless(320, 260);
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root).spawn(
        ColorPicker::build(Color::rgba(50, 100, 200, 255))
            .mode(ColorPickerMode::Popover)
            .show_alpha(true),
    );
    app.render().unwrap();
    app.world.get_mut::<ColorPicker>(entity).unwrap().open = true;
    app.render().unwrap();
    app.render().unwrap();

    let popup = app
        .world
        .get::<ColorPickerState>(entity)
        .and_then(|s| s.popup)
        .expect("popover created");
    let style_rev_before = app.world.component_revision::<Style>();
    let popover_rev_before = app.world.component_revision::<Popover>();
    app.step();
    assert_eq!(app.world.component_revision::<Style>(), style_rev_before);
    assert_eq!(
        app.world.component_revision::<Popover>(),
        popover_rev_before
    );
    assert!(!app.world.has::<crate::ui::dirty::Dirty>(popup));

    app.world
        .get_mut::<ColorPickerState>(entity)
        .unwrap()
        .editing_hex = true;
    app.world
        .resource_mut::<crate::input::event::focus::FocusState>()
        .unwrap()
        .focused = Some(popup);
    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(
        !app.world
            .get::<ColorPickerState>(entity)
            .unwrap()
            .editing_hex
    );
    assert!(
        app.world.get::<ColorPicker>(entity).unwrap().open,
        "Escape during hex edit must not dismiss enclosing popover"
    );
    assert!(!app.world.has::<Hidden>(popup));
}

#[test]
fn idle_closed_color_picker_reaches_step_outcome_idle() {
    use crate::app::{App, AppConfig, StepOutcome};
    use crate::surface::framebuf::FramebufSurface;

    let mut app = App::builder(FramebufSurface::headless(160, 80))
        .config(AppConfig::default())
        .build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        cx.spawn(
            ColorPicker::build(Color::rgba(0, 0, 0, 0))
                .mode(ColorPickerMode::Popover)
                .show_alpha(true),
        );
    });
    app.step();
    let _ = app.try_step().unwrap();
    let _ = app.try_step().unwrap();

    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
}

#[test]
fn color_picker_reactive_ui_dsl_syncs_color_and_hsva() {
    use crate::app::App;
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let color_sig = Signal::new(Color::rgb(255, 0, 0));
    let hsva_sig = Signal::new(Hsva::new(120.0, 1.0, 1.0, 255));
    let mut app = App::headless(280, 240);
    let root = app.spawn_root().id();
    let (by_color, by_hsva) = app.compose(root, |cx| {
        let c = color_sig.clone();
        let h = hsva_sig.clone();
        let a = ui! {
            ColorPicker (color: ${ c.get() }, width: 120, height: 120)
        };
        let b = ui! {
            ColorPicker (hsva: ${ h.get() }, width: 120, height: 120)
        };
        (a, b)
    });
    app.render().unwrap();

    // Initial mount syncs color -> hsva and hsva -> color.
    let cp_a = app.world.get::<ColorPicker>(by_color).unwrap();
    assert_eq!(cp_a.color, Color::rgb(255, 0, 0));
    assert!((cp_a.hsva.h - 0.0).abs() < 1e-3 && (cp_a.hsva.s - 1.0).abs() < 1e-3);

    let cp_b = app.world.get::<ColorPicker>(by_hsva).unwrap();
    assert_eq!(cp_b.color, Color::rgb(0, 255, 0));

    // Reactive color change updates hsva; transitioning to black preserves prior Hue.
    color_sig.set(Color::rgb(0, 0, 255));
    app.render().unwrap();
    let cp_a = app.world.get::<ColorPicker>(by_color).unwrap();
    assert!((cp_a.hsva.h - 240.0).abs() < 1e-2);

    color_sig.set(Color::rgb(0, 0, 0));
    app.render().unwrap();
    let cp_a = app.world.get::<ColorPicker>(by_color).unwrap();
    assert_eq!(cp_a.color, Color::rgb(0, 0, 0));
    assert!(
        (cp_a.hsva.h - 240.0).abs() < 1e-2,
        "transitioning to black must preserve prior hue"
    );

    // Reactive hsva hue change on black preserves the new hue without overwriting it.
    hsva_sig.set(Hsva::new(300.0, 0.0, 0.0, 255));
    app.render().unwrap();
    let cp_b = app.world.get::<ColorPicker>(by_hsva).unwrap();
    assert_eq!(cp_b.color, Color::rgb(0, 0, 0));
    assert!((cp_b.hsva.h - 300.0).abs() < 1e-2);

    // Non-finite HSVA inputs recover cleanly without infinite dirty loops.
    hsva_sig.set(Hsva::new(f32::NAN, 1.0, 1.0, 255));
    app.render().unwrap();
    let cp_b = app.world.get::<ColorPicker>(by_hsva).unwrap();
    assert!(cp_b.hsva.h.is_finite());
}

#[test]
fn color_picker_reactive_mode_switch_hides_popup_and_open_color_update_invalidates_popup() {
    use crate::app::App;
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let mode = Signal::new(ColorPickerMode::Popover);
    let open = Signal::new(true);
    let color = Signal::new(Color::rgb(255, 0, 0));

    let mut app = App::headless(280, 240);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let m = mode.clone();
        let o = open.clone();
        let c = color.clone();
        ui! {
            ColorPicker (
                mode: ${ m.get() },
                open: ${ o.get() },
                color: ${ c.get() },
                width: 96,
                height: 28
            )
        }
    });
    app.render().unwrap();
    app.render().unwrap();
    let popup = app
        .world
        .get::<ColorPickerState>(entity)
        .and_then(|s| s.popup)
        .expect("popover created");
    assert!(!app.world.has::<Hidden>(popup));

    // Reactive color change while Popover is open must visually invalidate the popup entity.
    color.set(Color::rgb(0, 200, 120));
    crate::ui::lifecycle::prepare(&mut app.world);
    assert!(
        app.world.has::<crate::ui::dirty::VisualDirty>(popup)
            || app.world.has::<crate::ui::dirty::Dirty>(popup),
        "reactive color update while ColorPicker popover is open must invalidate popup"
    );
    app.render().unwrap();

    // Switching mode from Popover -> Inline while open MUST hide the popup (no orphan overlay).
    mode.set(ColorPickerMode::Inline);
    app.render().unwrap();
    assert!(
        app.world.has::<Hidden>(popup),
        "switching ColorPicker from Popover to Inline must hide existing popup"
    );
}
