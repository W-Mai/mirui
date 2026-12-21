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
