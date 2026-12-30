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

#[test]
fn from_buffer_and_dma_reject_zero_dimensions() {
    let mut buf = [0u8; 16];
    assert_eq!(
        FramebufSurface::from_buffer(&mut buf[..], 0, 8, ColorFormat::RGB565, |_, _| {})
            .build()
            .err(),
        Some(FramebufError::ZeroDimensions)
    );
    assert_eq!(
        FramebufSurface::from_buffer(&mut buf[..], 8, 0, ColorFormat::RGB565, |_, _| {})
            .build()
            .err(),
        Some(FramebufError::ZeroDimensions)
    );

    struct DummyTransport;
    impl crate::surface::transport::PixelTransport<alloc::vec::Vec<u8>> for DummyTransport {
        type Transfer = alloc::vec::Vec<u8>;
        fn buffer_slice(buf: &alloc::vec::Vec<u8>) -> &[u8] {
            buf
        }
        fn buffer_slice_mut(buf: &mut alloc::vec::Vec<u8>) -> &mut [u8] {
            buf
        }
        fn start(
            &mut self,
            buf: alloc::vec::Vec<u8>,
            _: crate::surface::transport::TransferFrame<'_>,
        ) -> Result<Self::Transfer, (alloc::vec::Vec<u8>, RenderError)> {
            Ok(buf)
        }
        fn wait(
            &mut self,
            tx: Self::Transfer,
        ) -> Result<alloc::vec::Vec<u8>, (alloc::vec::Vec<u8>, RenderError)> {
            Ok(tx)
        }
    }

    assert_eq!(
        FramebufSurface::with_transport(
            alloc::vec![0u8; 16],
            0,
            4,
            ColorFormat::RGB565,
            DummyTransport
        )
        .build()
        .err(),
        Some(FramebufError::ZeroDimensions)
    );
    assert_eq!(
        FramebufSurface::ping_pong(
            alloc::vec![0u8; 16],
            alloc::vec![0u8; 8],
            4,
            4,
            ColorFormat::RGB565,
            DummyTransport
        )
        .build()
        .err(),
        Some(FramebufError::BufferTooSmall {
            required: 32,
            actual: 8,
        })
    );
}

#[test]
fn dma_framebuf_surface_slots_overflow_fold_idle_poll_and_double_buffered_age2() {
    use crate::surface::transport::{PixelTransport, TransferFrame};
    use crate::ui::Style;
    use crate::ui::layout::{LayoutStyle, Position};
    use alloc::vec;
    use alloc::vec::Vec;

    struct FrameDma {
        frames: Vec<(Vec<PhysicalRect>, Vec<u8>)>,
        done: bool,
        waits: usize,
        fail_next_wait: Option<RenderError>,
    }

    impl FrameDma {
        fn new() -> Self {
            Self {
                frames: Vec::new(),
                done: false,
                waits: 0,
                fail_next_wait: None,
            }
        }
    }

    struct Tx {
        buf: Vec<u8>,
        fail_wait: Option<RenderError>,
    }

    impl PixelTransport<Vec<u8>> for FrameDma {
        type Transfer = Tx;

        fn buffer_slice(buf: &Vec<u8>) -> &[u8] {
            buf
        }

        fn buffer_slice_mut(buf: &mut Vec<u8>) -> &mut [u8] {
            buf
        }

        fn start(
            &mut self,
            buf: Vec<u8>,
            frame: TransferFrame<'_>,
        ) -> Result<Self::Transfer, (Vec<u8>, RenderError)> {
            self.frames.push((frame.regions.to_vec(), buf.clone()));
            Ok(Tx {
                buf,
                fail_wait: self.fail_next_wait.take(),
            })
        }

        fn wait(&mut self, tx: Self::Transfer) -> Result<Vec<u8>, (Vec<u8>, RenderError)> {
            self.waits += 1;
            if let Some(err) = tx.fail_wait {
                return Err((tx.buf, err));
            }
            Ok(tx.buf)
        }

        fn is_done(&self, _: &Self::Transfer) -> bool {
            self.done
        }
    }

    // 1. N=1 DMA unit state machine: clipping, 16-rect overflow fold, empty submit, frame_end poll_done, wait_idle.
    let mut s1 = FramebufSurface::with_transport(
        vec![0u8; 32 * 32 * 4],
        32,
        32,
        ColorFormat::RGBA8888,
        FrameDma::new(),
    )
    .persistence(BackbufferPersistence::Persistent)
    .build()
    .unwrap();
    assert_eq!(s1.persistence(), BackbufferPersistence::Persistent);
    assert_eq!(s1.buffer_count(), 1);
    assert!(!s1.needs_redraw());

    // Empty submit (no flush() or out-of-bounds flush) releases CheckedOut cleanly.
    s1.begin_flush().unwrap();
    assert_eq!(s1.begin_flush(), Err(RenderError::InvalidScope));
    s1.flush(PhysicalRect::new(40, 40, 4, 4).unwrap()).unwrap();
    s1.end_flush().unwrap();
    assert!(s1.transport().frames.is_empty());

    // Overflow >16 regions folds into 1 bounding rect.
    s1.begin_flush().unwrap();
    for i in 0..17u16 {
        s1.flush(PhysicalRect::new(i, 0, 1, 1).unwrap()).unwrap();
    }
    s1.end_flush().unwrap();
    assert_eq!(s1.transport().frames.len(), 1);
    assert_eq!(
        s1.transport().frames[0].0,
        vec![PhysicalRect::new(0, 0, 17, 1).unwrap()]
    );
    // all_buffers returns empty while transfer is active.
    assert!(s1.all_buffers().is_empty());
    // frame_end polls is_done (false -> stays active; true -> drains).
    s1.frame_end().unwrap();
    assert_eq!(s1.transport().waits, 0);
    s1.buf.ring.transport_mut().done = true;
    s1.frame_end().unwrap();
    assert_eq!(s1.transport().waits, 1);
    assert_eq!(s1.all_buffers().len(), 1);

    // frame_end error latches deferred_error + needs_redraw, wait_idle drains & reports it.
    s1.buf.ring.transport_mut().fail_next_wait = Some(RenderError::SurfaceUnavailable);
    s1.begin_flush().unwrap();
    s1.flush(PhysicalRect::from_size(4, 4)).unwrap();
    s1.end_flush().unwrap();
    assert_eq!(s1.frame_end(), Err(RenderError::SurfaceUnavailable));
    assert!(s1.needs_redraw());
    assert_eq!(s1.wait_idle(), Err(RenderError::SurfaceUnavailable));
    assert_eq!(s1.wait_idle(), Ok(()));

    // try_framebuffer vs framebuffer error latching distinction.
    s1.buf.ring.transport_mut().done = false;
    s1.buf.ring.transport_mut().fail_next_wait = Some(RenderError::BackendFailure);
    s1.begin_flush().unwrap();
    s1.flush(PhysicalRect::from_size(4, 4)).unwrap();
    s1.end_flush().unwrap();
    assert_eq!(
        s1.try_framebuffer().err(),
        Some(RenderError::BackendFailure)
    );
    assert!(s1.needs_redraw());
    // Deferred error was NOT latched by try_framebuffer, so next begin_flush succeeds.
    s1.begin_flush().unwrap();
    s1.abort_flush();

    s1.buf.ring.transport_mut().fail_next_wait = Some(RenderError::BackendFailure);
    s1.begin_flush().unwrap();
    s1.flush(PhysicalRect::from_size(4, 4)).unwrap();
    s1.end_flush().unwrap();
    let _tex = s1.framebuffer();
    assert!(s1.needs_redraw());
    // Infallible framebuffer() latched deferred_error for the next begin_flush().
    assert_eq!(s1.begin_flush(), Err(RenderError::BackendFailure));

    // 2. N=2 ping_pong DoubleBuffered Age-2 end-to-end 0-LSB match against Persistent reference.
    let w = 48u16;
    let h = 32u16;
    let pp_surface = FramebufSurface::ping_pong(
        vec![0u8; usize::from(w) * usize::from(h) * 4],
        vec![0u8; usize::from(w) * usize::from(h) * 4],
        w,
        h,
        ColorFormat::RGBA8888,
        FrameDma::new(),
    )
    .build()
    .unwrap();
    assert_eq!(
        pp_surface.persistence(),
        BackbufferPersistence::DoubleBuffered
    );

    let mut pp_app = App::builder(pp_surface).manual_clock().build();
    let mut ref_app = App::headless(w, h);

    fn spawn_scene<B: Surface, F: crate::render::RendererFactory<B>>(
        app: &mut App<B, F>,
    ) -> (crate::ecs::Entity, crate::ecs::Entity) {
        let root = app.spawn_root().bg_color(Color::rgb(10, 12, 16)).id();
        let box_entity = app.compose(root, |ui| {
            ui.spawn(Style {
                bg_color: Some(Color::rgb(220, 40, 40).into()),
                layout: LayoutStyle {
                    position: Position::Absolute,
                    left: crate::types::Dimension::px(2),
                    top: crate::types::Dimension::px(2),
                    width: crate::types::Dimension::px(8),
                    height: crate::types::Dimension::px(8),
                    ..Default::default()
                },
                ..Default::default()
            })
        });
        (root, box_entity)
    }
    let (_, pp_box) = spawn_scene(&mut pp_app);
    let (_, ref_box) = spawn_scene(&mut ref_app);

    // Frame 0: initial full draw into slot 0.
    pp_app.render_dirty().unwrap();
    ref_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().frames.len(), 1);
    assert_eq!(
        pp_app
            .backend
            .transport()
            .frames
            .last()
            .unwrap()
            .1
            .as_slice(),
        ref_app.backend.pixels()
    );

    // Idle frame: does not submit or flip slots.
    pp_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().frames.len(), 1);

    // Frame 1: move box -> catchup_full fills slot 1, does NOT loop full forever.
    crate::ui::set_position(&mut pp_app.world, pp_box, 14, 2);
    crate::ui::set_position(&mut ref_app.world, ref_box, 14, 2);
    pp_app.render_dirty().unwrap();
    ref_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().frames.len(), 2);
    assert_eq!(
        pp_app.backend.transport().frames[1].0,
        vec![PhysicalRect::from_size(w, h)]
    );
    assert_eq!(
        pp_app
            .backend
            .transport()
            .frames
            .last()
            .unwrap()
            .1
            .as_slice(),
        ref_app.backend.pixels()
    );

    // Frame 2: move box again -> incremental Age-2 union (NOT full screen!), 0-LSB identical!
    crate::ui::set_position(&mut pp_app.world, pp_box, 26, 2);
    crate::ui::set_position(&mut ref_app.world, ref_box, 26, 2);
    let queried = pp_app.dirty_regions().unwrap().rects.clone();
    assert!(
        queried != vec![crate::types::Rect::new(0, 0, w, h)],
        "Frame 2 must be incremental, not stuck in full-redraw loop"
    );
    pp_app.render_dirty().unwrap();
    ref_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().frames.len(), 3);
    assert_ne!(
        pp_app.backend.transport().frames[2].0,
        vec![PhysicalRect::from_size(w, h)],
        "Frame 2 DMA transfer must send incremental regions, not full screen"
    );
    assert_eq!(
        pp_app
            .backend
            .transport()
            .frames
            .last()
            .unwrap()
            .1
            .as_slice(),
        ref_app.backend.pixels()
    );

    // Frame 3: move box again -> still incremental and 0-LSB identical!
    crate::ui::set_position(&mut pp_app.world, pp_box, 36, 12);
    crate::ui::set_position(&mut ref_app.world, ref_box, 36, 12);
    pp_app.render_dirty().unwrap();
    ref_app.render_dirty().unwrap();
    assert_eq!(
        pp_app
            .backend
            .transport()
            .frames
            .last()
            .unwrap()
            .1
            .as_slice(),
        ref_app.backend.pixels()
    );

    // App::snapshot works on ping_pong and resets prev_frame_full for the next dirty frame.
    let snap = pp_app.snapshot().unwrap().unwrap();
    assert_eq!(
        snap.read_pixels().unwrap().bytes(),
        ref_app.backend.pixels()
    );
    crate::ui::set_position(&mut pp_app.world, pp_box, 4, 16);
    crate::ui::set_position(&mut ref_app.world, ref_box, 4, 16);
    pp_app.render_dirty().unwrap();
    ref_app.render_dirty().unwrap();
    assert_eq!(
        pp_app.backend.transport().frames.last().unwrap().0,
        vec![PhysicalRect::from_size(w, h)]
    );
    assert_eq!(
        pp_app
            .backend
            .transport()
            .frames
            .last()
            .unwrap()
            .1
            .as_slice(),
        ref_app.backend.pixels()
    );
    pp_app.backend.wait_idle().unwrap();
}

#[test]
fn screen_insets_auto_derive_safe_area_and_rotate_with_display() {
    let mut surface = FramebufSurface::builder(480, 480, |_, _| {})
        .scale(Fixed::from_int(2))
        .screen_radius(Fixed::from_int(34))
        .screen_insets(SafeAreaInsets {
            top: Fixed::from_int(1),
            right: Fixed::from_int(2),
            bottom: Fixed::from_int(3),
            left: Fixed::from_int(4),
        })
        .build();

    assert_eq!(
        surface.screen_insets(),
        SafeAreaInsets {
            top: Fixed::from_int(1),
            right: Fixed::from_int(2),
            bottom: Fixed::from_int(3),
            left: Fixed::from_int(4),
        }
    );
    let expected_corner = crate::surface::DisplayContour::new(
        Fixed::from_int(234),
        Fixed::from_int(236),
        Fixed::from_int(34),
    )
    .inscribed_safe_area();
    let derived = surface.safe_area_insets();
    assert_eq!(derived.top, Fixed::from_int(1) + expected_corner.top);
    assert_eq!(derived.right, Fixed::from_int(2) + expected_corner.right);
    assert_eq!(derived.bottom, Fixed::from_int(3) + expected_corner.bottom);
    assert_eq!(derived.left, Fixed::from_int(4) + expected_corner.left);

    surface.set_rotation(DisplayRotation::Deg90);
    assert_eq!(
        surface.screen_insets(),
        SafeAreaInsets {
            top: Fixed::from_int(2),
            right: Fixed::from_int(3),
            bottom: Fixed::from_int(4),
            left: Fixed::from_int(1),
        }
    );

    surface.set_rotation(DisplayRotation::Deg0);
    surface.set_screen_insets(SafeAreaInsets::uniform(Fixed::from_int(1)));
    let uniform_corner = crate::surface::DisplayContour::new(
        Fixed::from_int(238),
        Fixed::from_int(238),
        Fixed::from_int(34),
    )
    .inscribed_safe_area();
    assert_eq!(
        surface.safe_area_insets(),
        SafeAreaInsets::uniform(Fixed::from_int(1) + uniform_corner.top)
    );
}
