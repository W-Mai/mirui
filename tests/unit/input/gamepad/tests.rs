use alloc::rc::Rc;
use core::cell::RefCell;

use super::*;
use crate::app::App;
use crate::app::plugins::GamepadPlugin;
use crate::surface::{HostCapabilities, InputDeviceKind, InputDeviceSignal};

#[test]
fn radial_deadzone_zeros_interior_rescales_edge_and_clamps_diagonal() {
    let dz = Fixed::from_ratio(51, 256); // ~0.20
    assert_eq!(
        Stick::radial_deadzone(Fixed::from_ratio(25, 256), Fixed::from_ratio(25, 256), dz),
        Stick::ZERO
    );

    // 0.6 along +X with 0.2 deadzone -> (0.6 - 0.2) / 0.8 = 0.5.
    let mid = Stick::radial_deadzone(Fixed::from_ratio(154, 256), Fixed::ZERO, dz);
    assert!(
        (mid.x.to_bits() - 128).abs() <= 2,
        "expected ~0.5 (128), got {:?}",
        mid
    );
    assert_eq!(mid.y, Fixed::ZERO);

    // Full corner (1.0, 1.0) clamps radially onto unit circle (~0.707, ~0.707).
    let diag = Stick::radial_deadzone(Fixed::ONE, Fixed::ONE, dz);
    assert!((diag.x.to_bits() - 181).abs() <= 2, "diag={diag:?}");
    assert!((diag.y.to_bits() - 181).abs() <= 2, "diag={diag:?}");
}

#[test]
fn button_edges_active_slot_and_move_vector_track_cleanly() {
    let mut pads = Gamepads::new();
    let mut s0 = GamepadSnapshot {
        connected: true,
        ..Default::default()
    };
    s0.set_button(GamepadButton::DPadRight, true);
    s0.set_button(GamepadButton::South, true);
    pads.update_slot(0, s0);

    let active = pads.active().expect("slot 0 connected");
    assert!(active.is_down(GamepadButton::South));
    assert!(active.just_pressed(GamepadButton::South));
    assert!(!active.just_released(GamepadButton::South));
    assert!(active.is_any_button_down());
    assert!(active.any_down(&[GamepadButton::East, GamepadButton::South]));
    assert!(!active.any_down(&[GamepadButton::East, GamepadButton::North]));
    assert!(active.any_just_pressed(&[GamepadButton::Start, GamepadButton::South]));
    assert_eq!(active.dpad_axis(), (1, 0));
    assert_eq!(
        active.move_vector(),
        Stick {
            x: Fixed::ONE,
            y: Fixed::ZERO
        }
    );
    assert!(pads.is_down(GamepadButton::South));
    assert!(pads.just_pressed(GamepadButton::South));
    assert!(pads.any_down(&[GamepadButton::North, GamepadButton::South]));
    assert!(pads.any_just_pressed(&[GamepadButton::North, GamepadButton::South]));
    assert!(pads.is_any_button_down());

    // Second tick holding South clears just_pressed.
    pads.update_slot(0, s0);
    assert!(!pads.slot(0).unwrap().just_pressed(GamepadButton::South));
    assert!(pads.slot(0).unwrap().is_down(GamepadButton::South));

    // Releasing South fires just_released.
    s0.set_button(GamepadButton::South, false);
    pads.update_slot(0, s0);
    assert!(!pads.slot(0).unwrap().is_down(GamepadButton::South));
    assert!(pads.slot(0).unwrap().just_released(GamepadButton::South));

    // Input on slot 1 switches active() to slot 1.
    let mut s1 = GamepadSnapshot {
        connected: true,
        left_x: Fixed::ONE,
        ..Default::default()
    };
    s1.set_button(GamepadButton::Start, true);
    pads.update_slot(1, s1);
    assert_eq!(pads.connected_count(), 2);
    let connected_slots: alloc::vec::Vec<usize> = pads.connected().map(|(idx, _)| idx).collect();
    assert_eq!(connected_slots, [0, 1]);
    assert!(pads.active().unwrap().just_pressed(GamepadButton::Start));
    assert_eq!(pads.active().unwrap().move_vector().x, Fixed::ONE);

    // Disconnecting slot 1 falls back active() to slot 0 and keeps connected() accurate.
    pads.update_slot(1, GamepadSnapshot::default());
    assert_eq!(pads.connected_count(), 1);
    let remaining_slots: alloc::vec::Vec<usize> = pads.connected().map(|(idx, _)| idx).collect();
    assert_eq!(remaining_slots, [0]);
    assert!(pads.active().is_some());
    assert!(pads.slot(1).unwrap().just_released(GamepadButton::Start));
    assert!(pads.just_released(GamepadButton::Start));

    // Deadzone setter accepts `impl Into<Fixed>`.
    pads.set_deadzone(0);
    assert_eq!(pads.deadzone(), Fixed::ZERO);
}

struct MockBackend(Rc<RefCell<[GamepadSnapshot; MAX_GAMEPADS]>>);

impl GamepadBackend for MockBackend {
    fn poll(&mut self, out: &mut [GamepadSnapshot; MAX_GAMEPADS]) {
        *out = *self.0.borrow();
    }
}

#[test]
fn gamepad_plugin_polls_without_allocating_updates_modality_and_clears_on_suspend() {
    use crate::core::reactive::Effect;
    use core::cell::Cell;

    let state = Rc::new(RefCell::new([GamepadSnapshot::default(); MAX_GAMEPADS]));
    let mut app = App::headless(16, 16);
    app.add_plugin(GamepadPlugin::new(MockBackend(state.clone())).with_deadzone(DEFAULT_DEADZONE));
    app.spawn_root().id();

    let signal = app.world.resource::<InputDeviceSignal>().unwrap().clone();
    let observed_device = Rc::new(Cell::new(InputDeviceKind::Unknown));
    let observed_eff = observed_device.clone();
    let signal_eff = signal.clone();
    let _effect = Effect::new(move || {
        observed_eff.set(signal_eff.get());
    });

    // Warm up initial startup, layout, and system buffers before steady-state tracking.
    app.step();
    app.step();

    let mut pad0 = GamepadSnapshot {
        connected: true,
        left_x: Fixed::ONE,
        ..Default::default()
    };
    pad0.set_button(GamepadButton::South, true);
    state.borrow_mut()[0] = pad0;

    let allocs = crate::test_support::tracked_allocations(|| {
        app.step();
    });
    assert_eq!(allocs, 0, "steady-state gamepad polling must not allocate");
    assert!(
        app.world
            .resource::<Gamepads>()
            .unwrap()
            .just_pressed(GamepadButton::South)
    );
    assert!(
        app.world
            .resource::<Gamepads>()
            .unwrap()
            .any_just_pressed(&[GamepadButton::East, GamepadButton::South])
    );
    assert_eq!(
        app.world.resource::<HostCapabilities>().unwrap().last_input,
        InputDeviceKind::Gamepad
    );
    assert_eq!(signal.get_untracked(), InputDeviceKind::Gamepad);
    assert_eq!(observed_device.get(), InputDeviceKind::Gamepad);

    // App suspend clears held buttons so resuming never sees stuck inputs.
    app.suspend();
    assert!(
        !app.world
            .resource::<Gamepads>()
            .unwrap()
            .is_down(GamepadButton::South)
    );

    // Explicit headless constructor works without a platform backend.
    let mut headless = App::headless(16, 16);
    headless.add_plugin(GamepadPlugin::headless().with_deadzone(0));
    assert_eq!(
        headless.world.resource::<Gamepads>().unwrap().deadzone(),
        Fixed::ZERO
    );
}
