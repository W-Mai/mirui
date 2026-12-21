use super::*;

#[test]
fn simulation_input_filter_does_not_include_host_lifecycle_requests() {
    for event in [
        InputEvent::PointerDown {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::PointerUp {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::PointerCancel {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::Rotary { id: 0, delta: 1 },
        InputEvent::Wheel {
            dx: Fixed::ONE,
            dy: Fixed::ONE,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::Magnify {
            delta: Fixed::ONE,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        InputEvent::Key {
            physical: None,
            code: KEY_RETURN,
            pressed: true,
            modifiers: Some(Default::default()),
            repeat: Some(false),
        },
        InputEvent::TextCommitted(crate::input::event::input::TextCommitted::new("a")),
    ] {
        assert!(event.is_user_input());
    }
    for event in [
        InputEvent::AppSuspend,
        InputEvent::AppResume,
        InputEvent::HostFocus { focused: false },
        InputEvent::HostVisibility { visible: false },
        InputEvent::Quit,
    ] {
        assert!(!event.is_user_input());
    }
}

#[test]
fn conversion_preserves_keyboard_metadata() {
    let key = Key {
        physical: Some(PhysicalKey::Backspace),
        code: KEY_BACKSPACE,
        pressed: true,
        modifiers: Some(KeyModifiers {
            shift: true,
            control: true,
            alt: true,
            meta: true,
        }),
        repeat: Some(true),
    };
    let InputEvent::Key {
        physical,
        code,
        pressed,
        modifiers,
        repeat,
    } = key.into()
    else {
        panic!("key input")
    };
    assert_eq!(
        Key {
            physical,
            code,
            pressed,
            modifiers,
            repeat
        },
        key
    );
}

#[test]
fn text_keeps_owned_and_static_storage_without_copying() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<InputEvent>();
    let owned = alloc::string::String::from("A中🙂");
    let pointer = owned.as_ptr();
    let event: InputEvent = TextCommitted::new(owned).into();
    let InputEvent::TextCommitted(text) = event else {
        panic!("text input")
    };
    assert_eq!(text.text(), "A中🙂");
    assert_eq!(text.text().as_ptr(), pointer);
    let allocations = crate::test_support::tracked_allocations(|| {
        let text = TextCommitted::new("静态🙂");
        assert_eq!(text.text(), "静态🙂");
    });
    assert_eq!(allocations, 0);
}
