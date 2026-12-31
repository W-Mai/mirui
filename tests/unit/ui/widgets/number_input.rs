use super::*;
use crate::app::App;
use crate::input::event::input::{
    InputEvent, KEY_BACKSPACE, KEY_ESCAPE, KEY_RETURN, Key, PhysicalKey, PointerButton,
    PointerKind, TextCommitted,
};
use crate::surface::CursorIcon;
use crate::test_support::tracked_allocations;
use crate::ui::theme::WidgetState;
use crate::ui::view::PaintCtx;

#[test]
fn format_and_parse_number_zero_alloc_and_edge_cases() {
    let mut buf = [0u8; 64];
    assert_eq!(format_number(42.0, 0, &mut buf), "42");
    assert_eq!(format_number(-0.0001, 2, &mut buf), "0.00");
    assert_eq!(format_number(-12.345, 2, &mut buf), "-12.35");
    assert_eq!(format_number(3.5, 3, &mut buf), "3.500");
    assert_eq!(format_number(f32::NAN, 1, &mut buf), "0.0");
    assert!(!format_number(1e15, 2, &mut buf).contains("9223372036854"));
    assert!(format_number(-1e15, 2, &mut buf).starts_with('-'));

    assert_eq!(parse_number("  42.5px ", "", "px"), Some(42.5));
    assert_eq!(parse_number("$-10.25", "$", ""), Some(-10.25));
    assert_eq!(parse_number("not-a-number", "", ""), None);
    assert_eq!(parse_number("NaN", "", ""), None);
}

#[test]
fn number_input_clamp_step_and_drag_sensitivity() {
    let mut ni = NumberInput::new(150.0, 0.0, 100.0)
        .with_step(5.0)
        .with_precision(1)
        .with_drag_speed(0.5);
    assert_eq!(ni.value, 100.0);

    let ev = ni.step_by(-1.0).unwrap();
    assert_eq!(ev.previous, 100.0);
    assert_eq!(ev.value, 95.0);

    let drag_ev = ni
        .apply_drag_from(95.0, Fixed::from_int(-20), false)
        .unwrap();
    assert_eq!(drag_ev.value, 85.0);

    let fine_ev = ni.apply_drag_from(85.0, Fixed::from_int(20), true).unwrap();
    assert_eq!(fine_ev.value, 86.0);

    assert!(ni.set_value(-50.0).is_some());
    assert_eq!(ni.value, 0.0);
    assert!(ni.step_by(-1.0).is_none());
}

#[derive(Default)]
struct NumberLog {
    values: alloc::vec::Vec<f32>,
    committed: alloc::vec::Vec<f32>,
    cancelled: usize,
}

#[crate::event]
fn on_num_changed(ev: event!(ValueChanged), log: res!(mut NumberLog)) {
    log.values.push(ev.value);
}

#[crate::event]
fn on_num_committed(ev: event!(Committed), log: res!(mut NumberLog)) {
    log.committed.push(ev.value);
}

#[crate::event]
fn on_num_cancelled(_ev: event!(EditCancelled), log: res!(mut NumberLog)) {
    log.cancelled += 1;
}

#[test]
fn number_input_stepper_cursor_text_edit_commit_and_escape_cancel() {
    let mut app = App::headless(240, 100);
    app.world.insert_resource(NumberLog::default());
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root).spawn(
        NumberInput::build(10.0, 0.0, 100.0)
            .step(2.0)
            .precision(0)
            .show_steppers(true)
            .on_event(NumberInput::ValueChanged, on_num_changed::callback())
            .on_event(NumberInput::Committed, on_num_committed::callback())
            .on_event(NumberInput::EditCancelled, on_num_cancelled::callback()),
    );
    app.render().unwrap();

    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    let mid_y = rect.y + rect.h / Fixed::from_int(2);
    let plus_x = rect.x + rect.w - Fixed::from_int(6);
    let center_x = rect.x + rect.w / Fixed::from_int(2);

    // Cursor differentiates steppers (Pointer) from scrub body (ColResize).
    assert_eq!(
        resolve_number_input_cursor(&app.world, entity, true, true, Some((plus_x, mid_y))),
        Some(CursorIcon::Pointer)
    );
    assert_eq!(
        resolve_number_input_cursor(&app.world, entity, true, true, Some((center_x, mid_y))),
        Some(CursorIcon::ColResize)
    );

    // 1. Tap right '+' stepper (+2 -> 12).
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: plus_x,
        y: mid_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: plus_x,
        y: mid_y,
    });
    app.render().unwrap();
    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 12.0);

    // 2. Tap center value region -> enters edit mode -> cursor becomes Text -> Enter commits.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: center_x,
        y: mid_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: center_x,
        y: mid_y,
    });
    app.render().unwrap();
    assert!(
        app.world
            .get::<NumberInputState>(entity)
            .unwrap()
            .is_editing()
    );
    assert_eq!(
        resolve_number_input_cursor(&app.world, entity, true, true, Some((center_x, mid_y))),
        Some(CursorIcon::Text)
    );

    app.send_input(InputEvent::TextCommitted(TextCommitted::new("75")));
    app.send_input(InputEvent::from(Key {
        code: KEY_RETURN,
        physical: Some(PhysicalKey::Enter),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(
        !app.world
            .get::<NumberInputState>(entity)
            .unwrap()
            .is_editing()
    );
    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 75.0);

    // 3. Re-enter edit mode, backspace/type "999", press Escape -> cancels & preserves 75.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: center_x,
        y: mid_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: center_x,
        y: mid_y,
    });
    app.render().unwrap();
    app.send_input(InputEvent::from(Key {
        code: KEY_BACKSPACE,
        physical: Some(PhysicalKey::Backspace),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.send_input(InputEvent::TextCommitted(TextCommitted::new("999")));
    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();

    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 75.0);
    let log = app.world.resource::<NumberLog>().unwrap();
    assert_eq!(log.values, alloc::vec![12.0, 75.0]);
    assert_eq!(log.committed, alloc::vec![75.0]);
    assert_eq!(log.cancelled, 1);

    // Active drag cursor resolves to ColResize globally while scrubbing.
    app.world
        .get_mut::<NumberInputState>(entity)
        .unwrap()
        .dragging = true;
    assert_eq!(
        resolve_number_input_active_cursor(&app.world),
        Some(CursorIcon::ColResize)
    );
    app.world
        .get_mut::<NumberInputState>(entity)
        .unwrap()
        .dragging = false;
    assert_eq!(resolve_number_input_active_cursor(&app.world), None);
}

#[test]
fn number_input_render_performs_zero_heap_allocations() {
    let mut world = World::new();
    world.insert_resource(Theme::dark());
    let entity = world.spawn_empty();
    world.insert(
        entity,
        NumberInput::new(42.5, 0.0, 100.0)
            .with_precision(1)
            .with_suffix("px"),
    );
    world.insert(entity, NumberInputState::default());

    let render = view().render().unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 120, 28);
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
        crate::types::Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );
    assert_eq!(
        tracked_allocations(|| render(&world, entity, &mut paint)),
        0
    );
}

#[test]
fn clamp_handles_nan_and_infinite_bounds_without_panicking() {
    let mut nan_bounds = NumberInput::new(5.0, 0.0, 10.0).with_precision(1);
    nan_bounds.min = f32::NAN;
    assert_eq!(nan_bounds.clamp_value(3.0), 3.0);
    assert_eq!(nan_bounds.clamp_value(f32::NAN), 0.0);
    assert_eq!(nan_bounds.clamp_value(f32::INFINITY), 0.0);

    let mut inf_bounds = NumberInput::new(5.0, 0.0, 10.0).with_precision(1);
    inf_bounds.max = f32::INFINITY;
    assert_eq!(inf_bounds.clamp_value(42.5), 42.5);
    assert_eq!(inf_bounds.clamp_value(f32::NEG_INFINITY), 0.0);

    let huge = NumberInput::new(1e30, -1e35, 1e35);
    assert_eq!(huge.clamp_value(1e30), 1e30);
}

#[test]
fn number_input_text_filters_multibyte_utf8_without_panicking() {
    let mut app = App::headless(240, 100);
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root)
        .spawn(NumberInput::build(10.0, 0.0, 100.0).step(1.0).precision(0));
    app.render().unwrap();
    app.world
        .get_mut::<NumberInputState>(entity)
        .unwrap()
        .begin_edit(10.0, 0);
    app.world
        .resource_mut::<crate::input::event::focus::FocusState>()
        .unwrap()
        .focused = Some(entity);

    app.send_input(InputEvent::TextCommitted(TextCommitted::new(
        "测试中文字符1234567890汉字42",
    )));
    app.send_input(InputEvent::from(Key {
        code: KEY_RETURN,
        physical: Some(PhysicalKey::Enter),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 100.0);
}

#[test]
fn format_display_truncates_multibyte_utf8_at_char_boundary() {
    let ni = NumberInput::new(42.0, 0.0, 100.0)
        .with_precision(0)
        .with_prefix("宽度数值宽度数值宽度数值宽度数值宽度数值宽度") // 63 bytes (21 * 3)
        .with_suffix("像素");
    let mut buf = [0u8; 64];
    let formatted = ni.format_display(&mut buf);
    assert_ne!(formatted, "0");
    assert!(formatted.starts_with("宽度数值"));
    assert!(formatted.len() <= 64);

    let ni_mid = NumberInput::new(7.0, 0.0, 100.0)
        .with_precision(0)
        .with_prefix("A")
        .with_suffix("汉字汉字汉字汉字汉字汉字汉字汉字汉字汉字汉字汉字"); // 72 bytes > 64
    let mut buf2 = [0u8; 64];
    let formatted2 = ni_mid.format_display(&mut buf2);
    assert_ne!(formatted2, "0");
    assert!(formatted2.starts_with("A7汉字"));
    assert!(formatted2.len() <= 64);
}

#[test]
fn number_input_reactive_ui_dsl_clamps_and_updates_value() {
    use crate::app::App;
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let min = Signal::new(0.0_f32);
    let max = Signal::new(100.0_f32);
    let precision = Signal::new(1_u8);
    let value = Signal::new(150.0_f32);
    let prefix = Signal::new("$");

    let mut app = App::headless(220, 80);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let min_s = min.clone();
        let max_s = max.clone();
        let prec_s = precision.clone();
        let val_s = value.clone();
        let pref_s = prefix.clone();
        ui! {
            NumberInput (
                min: ${ min_s.get() },
                max: ${ max_s.get() },
                precision: ${ prec_s.get() },
                value: ${ val_s.get() },
                prefix: ${ pref_s.get() },
                width: 120,
                height: 28
            )
        }
    });
    app.render().unwrap();
    let ni = app.world.get::<NumberInput>(entity).unwrap();
    assert_eq!(
        ni.value, 100.0,
        "mount constraint must clamp out-of-range value"
    );
    assert_eq!(ni.prefix, "$");

    // Shrinking max re-clamps value automatically; precision quantizes fractional values.
    max.set(50.0);
    app.render().unwrap();
    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 50.0);

    value.set(12.34);
    prefix.set("€");
    app.render().unwrap();
    let ni = app.world.get::<NumberInput>(entity).unwrap();
    assert!((ni.value - 12.3).abs() < 1e-5);
    assert_eq!(ni.prefix, "€");

    // Non-finite reactive value clamps safely to `min` without poisoning state.
    min.set(5.0);
    value.set(f32::NAN);
    app.render().unwrap();
    assert_eq!(app.world.get::<NumberInput>(entity).unwrap().value, 5.0);
}
