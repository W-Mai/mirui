use super::*;
use crate::input::event::input::*;
use sdl2::keyboard::{Keycode, Mod};

#[test]
fn registered_user_event_ids_preserve_window_and_payload_without_enum_conversion() {
    for kind in [0x8000, 0x8001, 0xfffe] {
        let raw = sdl2::sys::SDL_Event {
            user: sdl2::sys::SDL_UserEvent {
                type_: kind,
                timestamp: 17,
                windowID: 42,
                code: -7,
                data1: core::ptr::dangling_mut(),
                data2: core::ptr::null_mut(),
            },
        };
        assert!(matches!(decode_event(raw), Some(Event::User {
            type_, timestamp: 17, window_id: 42, code: -7, data1, data2,
        }) if type_ == kind && data1 == core::ptr::dangling_mut() && data2.is_null()));
    }
}

fn key_event(keycode: Keycode, pressed: bool) -> Event {
    if pressed {
        Event::KeyDown {
            timestamp: 0,
            window_id: 0,
            keycode: Some(keycode),
            scancode: None,
            keymod: Mod::NOMOD,
            repeat: false,
        }
    } else {
        Event::KeyUp {
            timestamp: 0,
            window_id: 0,
            keycode: Some(keycode),
            scancode: None,
            keymod: Mod::NOMOD,
            repeat: false,
        }
    }
}

#[test]
fn selection_shortcuts_keep_key_metadata_without_turning_plain_letters_into_keys() {
    for (keycode, expected) in [
        (Keycode::A, KEY_A),
        (Keycode::C, KEY_C),
        (Keycode::V, KEY_V),
        (Keycode::X, KEY_X),
    ] {
        for keymod in [Mod::LCTRLMOD, Mod::RGUIMOD] {
            for pressed in [false, true] {
                let mut event = key_event(keycode, pressed);
                match &mut event {
                    Event::KeyDown {
                        keymod: mods,
                        repeat,
                        ..
                    }
                    | Event::KeyUp {
                        keymod: mods,
                        repeat,
                        ..
                    } => {
                        *mods = keymod;
                        *repeat = true;
                    }
                    _ => unreachable!(),
                }
                assert!(
                    matches!(keyboard_input(&event), Some(InputEvent::Key { code, pressed: actual, repeat: Some(true), .. }) if code == expected && actual == pressed)
                );
            }
        }
        for keymod in [
            Mod::NOMOD,
            Mod::LCTRLMOD | Mod::RALTMOD,
            Mod::LGUIMOD | Mod::LSHIFTMOD,
        ] {
            let event = Event::KeyDown {
                timestamp: 0,
                window_id: 0,
                keycode: Some(keycode),
                scancode: None,
                keymod,
                repeat: false,
            };
            assert!(keyboard_input(&event).is_none());
        }
    }
}

#[test]
fn keyboard_translation_preserves_pressed_and_released_states() {
    for (key, expected) in [
        (Keycode::Backspace, KEY_BACKSPACE),
        (Keycode::Delete, KEY_DELETE),
        (Keycode::Left, KEY_LEFT),
        (Keycode::Right, KEY_RIGHT),
        (Keycode::Home, KEY_HOME),
        (Keycode::End, KEY_END),
        (Keycode::Return, KEY_RETURN),
    ] {
        for pressed in [true, false] {
            assert!(matches!(keyboard_input(&key_event(key, pressed)),
                Some(InputEvent::Key { code, pressed: actual, .. })
                if code == expected && actual == pressed));
        }
    }
}

#[test]
fn window_boundaries_do_not_synthesize_motion_or_release() {
    use sdl2::event::WindowEvent;
    assert!(matches!(
        pointer_window_input(WindowEvent::Enter),
        Some(InputEvent::PointerEnter {
            kind: PointerKind::Mouse,
            id: 0
        })
    ));
    assert!(matches!(
        pointer_window_input(WindowEvent::Leave),
        Some(InputEvent::PointerLeave {
            kind: PointerKind::Mouse,
            id: 0
        })
    ));
    assert!(pointer_window_input(WindowEvent::FocusLost).is_none());
}

#[test]
fn keyboard_translation_keeps_escape_as_input_without_fabricating_text() {
    for pressed in [true, false] {
        assert!(
            matches!(keyboard_input(&key_event(Keycode::Escape, pressed)),
            Some(InputEvent::Key { code: crate::input::event::input::KEY_ESCAPE, pressed: actual, .. }) if actual == pressed)
        );
        assert!(keyboard_input(&key_event(Keycode::A, pressed)).is_none());
    }
}

#[test]
fn physical_positions_survive_logical_layout_and_missing_keycodes() {
    use crate::input::event::input::{KEY_UNKNOWN, PhysicalKey};
    for keycode in [None, Some(Keycode::Z), Some(Keycode::W)] {
        for pressed in [true, false] {
            let mut event = key_event(Keycode::W, pressed);
            match &mut event {
                Event::KeyDown {
                    keycode: logical,
                    scancode,
                    repeat,
                    ..
                }
                | Event::KeyUp {
                    keycode: logical,
                    scancode,
                    repeat,
                    ..
                } => {
                    *logical = keycode;
                    *scancode = Some(sdl2::keyboard::Scancode::W);
                    *repeat = true;
                }
                _ => unreachable!(),
            }
            assert!(matches!(keyboard_input(&event), Some(InputEvent::Key {
                code: KEY_UNKNOWN, physical: Some(PhysicalKey::KeyW), pressed: actual,
                repeat: Some(true), ..
            }) if actual == pressed));
        }
    }
}

#[derive(Default)]
struct Keys {
    last: Option<crate::input::event::input::Key>,
    count: u32,
}

#[crate::event]
fn capture_key(input: event!(crate::input::event::input::Key), keys: res!(mut Keys)) {
    keys.last = Some(*input);
    keys.count += 1;
}

#[test]
fn sdl_positions_reach_author_callbacks_without_text_input() {
    use crate::input::event::{
        contract::Event as _,
        input::{Key, PhysicalKey},
    };
    let mut app = crate::app::App::headless(16, 16);
    app.add_resource(Keys::default());
    app.on_event(Key::EVENT, capture_key::callback());
    let event = Event::KeyDown {
        timestamp: 0,
        window_id: 0,
        keycode: Some(Keycode::Z),
        scancode: Some(sdl2::keyboard::Scancode::W),
        keymod: Mod::NOMOD,
        repeat: false,
    };
    let input = keyboard_input(&event).unwrap();
    crate::input::event::deliver_input(&mut app.world, None, &input, 0, 16, 16);
    let allocations = crate::test_support::tracked_allocations(|| {
        crate::input::event::deliver_input(&mut app.world, None, &input, 1, 16, 16);
    });
    assert_eq!(allocations, 0);
    let keys = app.world.resource::<Keys>().unwrap();
    assert_eq!(keys.count, 2);
    assert_eq!(keys.last.unwrap().physical, Some(PhysicalKey::KeyW));
}

#[test]
fn keyboard_metadata_preserves_each_modifier_and_repeat() {
    for (mods, expected) in [
        (
            Mod::LSHIFTMOD,
            KeyModifiers {
                shift: true,
                ..Default::default()
            },
        ),
        (
            Mod::RSHIFTMOD,
            KeyModifiers {
                shift: true,
                ..Default::default()
            },
        ),
        (
            Mod::LCTRLMOD | Mod::RCTRLMOD,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        ),
        (
            Mod::LALTMOD | Mod::RALTMOD,
            KeyModifiers {
                alt: true,
                ..Default::default()
            },
        ),
        (
            Mod::LGUIMOD | Mod::RGUIMOD,
            KeyModifiers {
                meta: true,
                ..Default::default()
            },
        ),
        (Mod::NOMOD, KeyModifiers::default()),
    ] {
        for pressed in [true, false] {
            let mut event = key_event(Keycode::Left, pressed);
            match &mut event {
                Event::KeyDown { keymod, repeat, .. } | Event::KeyUp { keymod, repeat, .. } => {
                    *keymod = mods;
                    *repeat = pressed;
                }
                _ => unreachable!(),
            }
            let Some(InputEvent::Key {
                modifiers, repeat, ..
            }) = keyboard_input(&event)
            else {
                panic!("key")
            };
            assert_eq!(modifiers, Some(expected));
            assert_eq!(repeat, Some(pressed));
        }
    }
}

#[test]
fn focus_and_visibility_are_not_suspend_requests() {
    use crate::surface::InputEvent;
    use sdl2::event::WindowEvent;
    assert!(matches!(
        host_window_input(WindowEvent::FocusLost),
        Some(InputEvent::HostFocus { focused: false })
    ));
    assert!(matches!(
        host_window_input(WindowEvent::FocusGained),
        Some(InputEvent::HostFocus { focused: true })
    ));
    for event in [WindowEvent::Hidden, WindowEvent::Minimized] {
        assert!(matches!(
            host_window_input(event),
            Some(InputEvent::HostVisibility { visible: false })
        ));
    }
    for event in [WindowEvent::Shown, WindowEvent::Restored] {
        assert!(matches!(
            host_window_input(event),
            Some(InputEvent::HostVisibility { visible: true })
        ));
    }
    assert!(host_window_input(WindowEvent::Leave).is_none());
}

#[test]
fn wheel_preserves_fractional_motion_and_logical_anchor() {
    use crate::input::event::input::InputEvent;
    use crate::types::Fixed;
    let InputEvent::Wheel { dx, dy, x, y } = wheel_input(0.125, -0.375, 42, 71) else {
        panic!("wheel")
    };
    assert_eq!(dx, Fixed::from_ratio(5, 2));
    assert_eq!(dy, Fixed::from_ratio(-15, 2));
    assert_eq!(x, Fixed::from_int(42));
    assert_eq!(y, Fixed::from_int(71));
    let InputEvent::Wheel { dy, .. } = wheel_input(0.0, 0.001, 42, 71) else {
        panic!("wheel")
    };
    assert_eq!(dy, Fixed::from_f32(0.02));
}

#[test]
fn unknown_window_subtypes_do_not_reach_the_sdl2_enum() {
    assert!(supported_event_type(0x200));
    assert!(supported_event_type(0x201));
    assert!(!supported_event_type(0x202));
    assert!(!supported_event_type(0x207));
    assert!(!supported_event_type(0x2ff));
    assert!(supported_event_type(0x300));
}
