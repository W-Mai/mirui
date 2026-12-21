use super::*;
use crate::app::App;
use crate::input::event::input::{KEY_UNKNOWN, KeyModifiers, PhysicalKey};
use crate::surface::InputEvent;

#[derive(Default)]
struct ObservedKeyboard {
    w_down: bool,
    w_just_pressed: bool,
    w_just_released: bool,
    axis_x: i8,
    shift: bool,
}

#[crate::system]
fn sample_keyboard(keys: res!(KeyboardState), out: res!(mut ObservedKeyboard)) {
    out.w_down = keys.is_down(PhysicalKey::KeyW);
    out.w_just_pressed = keys.just_pressed(PhysicalKey::KeyW);
    out.w_just_released = keys.just_released(PhysicalKey::KeyW);
    out.axis_x = keys.axis(PhysicalKey::KeyA, PhysicalKey::KeyD);
    out.shift = keys.modifiers().shift;
}

fn key_event(physical: PhysicalKey, pressed: bool, repeat: bool) -> InputEvent {
    InputEvent::Key {
        physical: Some(physical),
        code: KEY_UNKNOWN,
        pressed,
        modifiers: None,
        repeat: Some(repeat),
    }
}

#[test]
fn keyboard_state_is_compact_and_tracks_edges_axes_and_repeats_without_allocs() {
    assert!(core::mem::size_of::<KeyboardState>() <= 128);

    let mut kb = KeyboardState::new();
    let allocs = crate::test_support::tracked_allocations(|| {
        assert!(!kb.is_any_key_down());
        assert_eq!(kb.axis(PhysicalKey::KeyA, PhysicalKey::KeyD), 0);

        // Initial press sets down + just_pressed.
        kb.record_key(Some(PhysicalKey::KeyD), true, None, Some(false));
        assert!(kb.is_down(PhysicalKey::KeyD));
        assert!(kb.just_pressed(PhysicalKey::KeyD));
        assert!(!kb.just_released(PhysicalKey::KeyD));
        assert_eq!(kb.axis(PhysicalKey::KeyA, PhysicalKey::KeyD), 1);

        // Next frame clears edges; OS repeat does not re-trigger just_pressed.
        kb.clear_frame_edges();
        assert!(kb.is_down(PhysicalKey::KeyD));
        assert!(!kb.just_pressed(PhysicalKey::KeyD));
        kb.record_key(Some(PhysicalKey::KeyD), true, None, Some(true));
        assert!(!kb.just_pressed(PhysicalKey::KeyD));

        // Opposing keys cancel to 0; high-index keys (e.g. BrowserBack) map cleanly.
        kb.record_key(Some(PhysicalKey::KeyA), true, None, Some(false));
        assert_eq!(kb.axis(PhysicalKey::KeyA, PhysicalKey::KeyD), 0);
        kb.record_key(Some(PhysicalKey::KeyD), false, None, Some(false));
        assert_eq!(kb.axis(PhysicalKey::KeyA, PhysicalKey::KeyD), -1);
        assert!(kb.just_released(PhysicalKey::KeyD));

        kb.record_key(Some(PhysicalKey::BrowserBack), true, None, Some(false));
        assert!(kb.is_down(PhysicalKey::BrowserBack));
        assert!(kb.any_down(&[PhysicalKey::Escape, PhysicalKey::BrowserBack]));
        assert!(kb.any_just_pressed(&[PhysicalKey::BrowserBack]));

        // Fast press+release within one frame preserves both edges.
        kb.clear_frame_edges();
        kb.record_key(Some(PhysicalKey::Space), true, None, Some(false));
        kb.record_key(Some(PhysicalKey::Space), false, None, Some(false));
        assert!(!kb.is_down(PhysicalKey::Space));
        assert!(kb.just_pressed(PhysicalKey::Space));
        assert!(kb.just_released(PhysicalKey::Space));

        // Modifier fallback inference when backend omits modifiers.
        kb.record_key(Some(PhysicalKey::ShiftLeft), true, None, Some(false));
        assert!(kb.modifiers().shift);
        kb.record_key(Some(PhysicalKey::ShiftLeft), false, None, Some(false));
        assert!(!kb.modifiers().shift);

        // Explicit modifiers take precedence.
        let mods = KeyModifiers {
            shift: false,
            control: true,
            alt: true,
            meta: false,
        };
        kb.record_key(Some(PhysicalKey::KeyK), true, Some(mods), Some(false));
        assert_eq!(kb.modifiers(), mods);

        kb.clear();
        assert!(!kb.is_any_key_down());
        assert_eq!(kb.modifiers(), KeyModifiers::default());
    });
    assert_eq!(allocs, 0);
}

#[test]
fn app_updates_clears_edges_per_tick_and_resets_keys_on_focus_visibility_or_suspend() {
    let mut app = App::headless(64, 64);
    app.spawn_root().id();
    app.add_resource(ObservedKeyboard::default());
    app.add_system(sample_keyboard::system());

    // Frame 1: press W + D + ShiftLeft before step.
    app.send_input(key_event(PhysicalKey::KeyW, true, false));
    app.send_input(key_event(PhysicalKey::KeyD, true, false));
    app.send_input(key_event(PhysicalKey::ShiftLeft, true, false));
    app.step();
    {
        let obs = app.world.resource::<ObservedKeyboard>().unwrap();
        assert!(obs.w_down);
        assert!(obs.w_just_pressed);
        assert!(!obs.w_just_released);
        assert_eq!(obs.axis_x, 1);
        assert!(obs.shift);
    }

    // Frame 2: repeat W -> still down, just_pressed must be false.
    app.send_input(key_event(PhysicalKey::KeyW, true, true));
    app.step();
    {
        let obs = app.world.resource::<ObservedKeyboard>().unwrap();
        assert!(obs.w_down);
        assert!(!obs.w_just_pressed);
        assert!(!obs.w_just_released);
    }

    // Frame 3: release W -> down=false, just_released=true.
    app.send_input(key_event(PhysicalKey::KeyW, false, false));
    app.step();
    {
        let obs = app.world.resource::<ObservedKeyboard>().unwrap();
        assert!(!obs.w_down);
        assert!(!obs.w_just_pressed);
        assert!(obs.w_just_released);
    }

    // Frame 4: just_released clears automatically on next tick.
    app.step();
    {
        let obs = app.world.resource::<ObservedKeyboard>().unwrap();
        assert!(!obs.w_just_released);
    }

    // Losing host focus clears all held keys (D + Shift) to prevent stuck input.
    app.send_input(InputEvent::HostFocus { focused: false });
    app.step();
    {
        let kb = app.world.resource::<KeyboardState>().unwrap();
        assert!(!kb.is_any_key_down());
        assert_eq!(kb.axis(PhysicalKey::KeyA, PhysicalKey::KeyD), 0);
        assert!(!kb.modifiers().shift);
    }

    // Losing host visibility clears held keys too.
    app.send_input(key_event(PhysicalKey::KeyA, true, false));
    assert!(
        app.world
            .resource::<KeyboardState>()
            .unwrap()
            .is_down(PhysicalKey::KeyA)
    );
    app.send_input(InputEvent::HostVisibility { visible: false });
    assert!(
        !app.world
            .resource::<KeyboardState>()
            .unwrap()
            .is_any_key_down()
    );

    // Suspending clears held keys too.
    app.send_input(key_event(PhysicalKey::KeyD, true, false));
    app.suspend();
    assert!(
        !app.world
            .resource::<KeyboardState>()
            .unwrap()
            .is_any_key_down()
    );
}
