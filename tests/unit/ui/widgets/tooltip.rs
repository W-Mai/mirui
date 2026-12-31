use super::*;
use crate::app::App;
use crate::ecs::MonoClock;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::test_support::tracked_allocations;
use crate::types::Rect;
use crate::ui::ComputedRect;
use crate::ui::widgets::builtin::View;

#[test]
fn tooltip_state_delay_leave_and_pointer_press_invariants() {
    let mut world = World::new();
    let e1 = world.spawn_empty();
    let mut state = TooltipState::default();

    state.notify_hover(e1, true, 1000);
    assert_eq!(state.hovered_target(), Some(e1));
    assert!(!state.delay_elapsed(1449, DEFAULT_TOOLTIP_DELAY_MS));
    assert!(state.delay_elapsed(1450, DEFAULT_TOOLTIP_DELAY_MS));

    // Pointer press cancels immediately.
    state.notify_pointer_press();
    assert_eq!(state.hovered_target(), None);
    assert!(!state.is_visible());

    // Hover leave cancels immediately.
    state.notify_hover(e1, true, 2000);
    state.notify_hover(e1, false, 2100);
    assert_eq!(state.hovered_target(), None);
}

#[test]
fn tooltip_shared_overlay_plain_view_long_text_and_zero_steady_state_allocs() {
    let mut app = App::headless(640, 160);
    app.world.insert_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let long_tip = "Long tooltip description exceeding sixty-four characters to prove chunked zero-allocation rendering works cleanly";
    // Plain non-Button View with NO explicit HitTarget: hit_test.rs must recognize Tooltip automatically.
    let plain_view = crate::ui::UiScope::new(&mut app.world, root).spawn((
        View::build().style(Style::absolute_at(Rect::new(10, 10, 80, 28))),
        Tooltip::const_new(long_tip).with_delay_ms(400),
    ));
    let btn_b = crate::ui::UiScope::new(&mut app.world, root).spawn((
        crate::ui::widgets::Button::build().style(Style::absolute_at(Rect::new(120, 10, 80, 28))),
        Tooltip::const_new("Export Asset").with_delay_ms(400),
    ));
    app.step();

    // Hover plain_view at t = 100ms -> should NOT show yet before 500ms.
    app.advance_ms(100);
    let ra = app.world.get::<ComputedRect>(plain_view).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    app.step();
    {
        let st = app.world.resource::<TooltipState>().unwrap();
        assert_eq!(st.hovered_target(), Some(plain_view));
        assert!(!st.is_visible());
    }

    // Advance 350ms (t = 450ms < 500ms): still hidden.
    app.advance_ms(350);
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());

    // Advance another 60ms (t = 510ms >= 500ms): tooltip opens on single shared overlay!
    app.advance_ms(60);
    app.step();
    let overlay_a = {
        let st = app.world.resource::<TooltipState>().unwrap();
        assert_eq!(st.showing_for(), Some(plain_view));
        assert!(st.is_visible());
        st.overlay_entity().expect("shared overlay created")
    };
    assert!(!app.world.has::<Hidden>(overlay_a));
    assert!(app.world.has::<IgnoreHitTest>(overlay_a));
    assert_eq!(
        app.world.get::<Parent>(overlay_a).map(|p| p.0),
        Some(top_root)
    );

    // Measure full > 64-char intrinsic width without truncation.
    let overlay_rect = app.world.get::<ComputedRect>(overlay_a).unwrap().0;
    assert!(
        overlay_rect.w > Fixed::from_int(420),
        "expected full untruncated intrinsic width for >100-char tooltip, got {:?}",
        overlay_rect.w
    );

    // Pointer press immediately hides tooltip!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());
    assert!(app.world.has::<Hidden>(overlay_a));

    // Release and hover btn_b: after delay, reuses the EXACT SAME overlay entity with 0 allocs!
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    let rb = app.world.get::<ComputedRect>(btn_b).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: rb.x + Fixed::from_int(10),
        y: rb.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(
        app.world
            .resource::<TooltipState>()
            .unwrap()
            .hovered_target(),
        Some(btn_b)
    );
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());

    app.advance_clock_ns(450_000_000);
    // Steady-state transition onto btn_b reuses the single shared overlay with ZERO allocations!
    let allocs = tracked_allocations(|| step_tooltips(&mut app.world));
    assert_eq!(
        allocs, 0,
        "steady-state tooltip switch must perform 0 heap allocations"
    );

    let st = app.world.resource::<TooltipState>().unwrap();
    assert_eq!(st.showing_for(), Some(btn_b));
    assert_eq!(st.overlay_entity(), Some(overlay_a));
    assert!(!app.world.has::<Hidden>(overlay_a));

    // Moving pointer to empty space hides immediately with 0 allocations.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(600),
        y: Fixed::from_int(140),
    });
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());
    assert!(app.world.has::<Hidden>(overlay_a));
}
