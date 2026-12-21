use super::*;
use crate::app::App;
use crate::input::event::input::PointerKind;
use crate::types::Color;

#[test]
fn from_buffer_zero_heap_with_input_and_fallible_flush() {
    let mut dma = [0u8; 16 * 12 * 2 + 8];
    let mut flushed_area = None;
    let mut sent = false;
    let mut surface =
        FramebufSurface::from_buffer(&mut dma[..], 16, 12, ColorFormat::RGB565, |_, _| {})
            .scale(Fixed::ONE)
            .redraw_strategy(RedrawStrategy::BoundingBox)
            .input(|| {
                if !sent {
                    sent = true;
                    Some(InputEvent::PointerDown {
                        x: Fixed::from_int(4),
                        y: Fixed::from_int(5),
                        button: crate::surface::PointerButton::Primary,
                        id: 0,
                        kind: PointerKind::Touch,
                    })
                } else {
                    None
                }
            })
            .try_flush(|bytes, area| {
                assert_eq!(bytes.len(), 16 * 12 * 2);
                flushed_area = Some(area);
                Ok(())
            })
            .build()
            .expect("borrowed buffer fits");

    assert_eq!(surface.display_info().format, ColorFormat::RGB565);
    assert_eq!(surface.redraw_strategy(), RedrawStrategy::BoundingBox);
    assert!(surface.poll_event().is_some());
    assert!(surface.poll_event().is_none());
    let area = PhysicalRect::from_size(16, 12);
    surface.flush(area).unwrap();
    assert_eq!(flushed_area, Some(area));
}

#[test]
fn from_buffer_rejects_undersized_slice() {
    let mut tiny = [0u8; 10];
    let err = FramebufSurface::from_buffer(&mut tiny[..], 8, 8, ColorFormat::RGB565, |_, _| {})
        .build()
        .err()
        .expect("undersized slice must fail");
    assert_eq!(
        err,
        FramebufError::BufferTooSmall {
            required: 128,
            actual: 10
        }
    );
}

#[test]
fn fallible_flush_propagates_render_error_through_app() {
    let mut buf = [0u8; 8 * 8 * 4];
    let surface =
        FramebufSurface::from_buffer(&mut buf[..], 8, 8, ColorFormat::RGBA8888, |_, _| {})
            .try_flush(|_, _| Err(RenderError::BackendFailure))
            .build()
            .unwrap();
    let mut app = App::builder(surface).manual_clock().build();
    app.spawn_root().bg_color(Color::rgb(10, 20, 30)).id();
    assert_eq!(app.render(), Err(RenderError::BackendFailure));
}

#[test]
fn from_buffer_performs_zero_heap_allocations() {
    let mut buf = [0u8; 32 * 24 * 2];
    let allocs = crate::test_support::tracked_allocations(|| {
        let mut surface =
            FramebufSurface::from_buffer(&mut buf[..], 32, 24, ColorFormat::RGB565, |_, _| {})
                .build()
                .unwrap();
        let _tex = surface.framebuffer();
        surface.flush(PhysicalRect::from_size(32, 24)).unwrap();
    });
    assert_eq!(allocs, 0);
}

#[test]
fn host_capabilities_tracks_headless_flag_and_live_input_modality_without_allocating() {
    use crate::core::reactive::Effect;
    use crate::input::event::input::PhysicalKey;
    use crate::surface::{HostCapabilities, InputDeviceKind, InputDeviceSignal, PointerButton};
    use alloc::rc::Rc;
    use core::cell::Cell;

    // App::headless injects headless = true, while a live framebuffer surface defaults to false.
    let mut headless_app = App::headless(32, 32);
    let caps = *headless_app.world.resource::<HostCapabilities>().unwrap();
    assert!(caps.headless);
    assert!(!caps.touch_capable);
    assert_eq!(caps.last_input, InputDeviceKind::Unknown);

    let signal = headless_app
        .world
        .resource::<InputDeviceSignal>()
        .unwrap()
        .clone();
    assert_eq!(signal.get_untracked(), InputDeviceKind::Unknown);
    let observed = Rc::new(Cell::new(InputDeviceKind::Unknown));
    let observed_eff = observed.clone();
    let signal_eff = signal.clone();
    let _effect = Effect::new(move || {
        observed_eff.set(signal_eff.get());
    });

    let live_surface = FramebufSurface::new(32, 32, |_, _| {});
    let live_app = App::builder(live_surface).manual_clock().build();
    let live_caps = *live_app.world.resource::<HostCapabilities>().unwrap();
    assert!(!live_caps.headless);

    // Warm up headless app and reactive flush buffers before measuring zero-alloc modality transitions.
    headless_app.spawn_root().id();
    let _ = headless_app.render();
    headless_app.send_input(InputEvent::Key {
        physical: Some(PhysicalKey::KeyA),
        code: 0,
        pressed: true,
        modifiers: None,
        repeat: Some(false),
    });
    crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
    assert_eq!(observed.get(), InputDeviceKind::Keyboard);

    let allocs = crate::test_support::tracked_allocations(|| {
        headless_app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        assert_eq!(
            headless_app
                .world
                .resource::<HostCapabilities>()
                .unwrap()
                .last_input,
            InputDeviceKind::Mouse
        );
        assert_eq!(signal.get_untracked(), InputDeviceKind::Mouse);
        assert_eq!(observed.get(), InputDeviceKind::Mouse);

        headless_app.send_input(InputEvent::Key {
            physical: Some(PhysicalKey::KeyW),
            code: 0,
            pressed: true,
            modifiers: None,
            repeat: Some(false),
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        assert_eq!(
            headless_app
                .world
                .resource::<HostCapabilities>()
                .unwrap()
                .last_input,
            InputDeviceKind::Keyboard
        );
        assert_eq!(observed.get(), InputDeviceKind::Keyboard);

        headless_app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(12),
            y: Fixed::from_int(12),
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        let after_touch = *headless_app.world.resource::<HostCapabilities>().unwrap();
        assert_eq!(after_touch.last_input, InputDeviceKind::Touch);
        assert!(after_touch.touch_capable);
        assert_eq!(signal.get_untracked(), InputDeviceKind::Touch);
        assert_eq!(observed.get(), InputDeviceKind::Touch);

        headless_app.send_input(InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: Fixed::from_int(4),
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        assert_eq!(signal.get_untracked(), InputDeviceKind::Mouse);
        assert_eq!(observed.get(), InputDeviceKind::Mouse);

        headless_app.send_input(InputEvent::PointerEnter {
            kind: PointerKind::Pen,
            id: 2,
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        assert_eq!(signal.get_untracked(), InputDeviceKind::Pen);
        assert_eq!(observed.get(), InputDeviceKind::Pen);

        headless_app.send_input(InputEvent::Magnify {
            delta: Fixed::from_ratio(1, 4),
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        });
        crate::core::reactive::flush_signal_dirty(&mut headless_app.world);
        assert_eq!(signal.get_untracked(), InputDeviceKind::Mouse);
        assert_eq!(observed.get(), InputDeviceKind::Mouse);
    });
    assert_eq!(
        allocs, 0,
        "HostCapabilities and InputDeviceSignal modality updates must not allocate"
    );
}
