use super::*;
use crate::ecs::World;
use crate::render::renderer::{RenderError, Renderer};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::Rect;
use crate::ui::Style;
use crate::ui::theme::WidgetState;
use crate::ui::view::PaintCtx;

struct FailingReadback;

impl Renderer for FailingReadback {
    type TargetState = ();

    fn route(
        &self,
        _: &::mirui::render::DrawRequest<'_, '_>,
    ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
        Ok(::mirui::render::RenderRoute::Native)
    }

    fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        panic!("readback preparation failure must stop the draw")
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }

    fn prepare_readback(&mut self, _: &Rect) -> Result<(), RenderError> {
        Err(RenderError::BackendFailure)
    }

    fn sample_target_region(
        &self,
        _: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        panic!("failed preparation must stop before target sampling")
    }
}

#[test]
fn readback_preparation_failure_stops_before_sampling() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, BackgroundBlur::new(4));
    let style = Style::default();
    let clip = Rect::new(0, 0, 32, 32);
    let rect = Rect::new(4, 4, 12, 12);
    let mut renderer = FailingReadback;
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &clip,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );

    view().render().unwrap()(&world, entity, &mut paint);

    assert_eq!(paint.error(), Some(RenderError::BackendFailure));
}

#[test]
fn typed_view_samples_transformed_bounds_and_blits_without_double_transform() {
    use crate::ui::view::ViewInvalidation;
    use core::cell::{Cell, RefCell};

    struct PreparedReadback {
        sample_bounds: Rect,
        output_bounds: Rect,
        texture: RefCell<Option<Texture<'static>>>,
        prepared: Cell<bool>,
        draws: usize,
    }

    impl Renderer for PreparedReadback {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn prepare_readback(&mut self, region: &Rect) -> Result<(), RenderError> {
            assert_eq!(*region, self.sample_bounds);
            assert!(!self.prepared.replace(true));
            Ok(())
        }

        fn sample_target_region(
            &self,
            region: &Rect,
        ) -> Result<Option<Texture<'static>>, RenderError> {
            assert!(self.prepared.get());
            assert_eq!(*region, self.sample_bounds);
            Ok(self.texture.borrow_mut().take())
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            let DrawCommand::Blit {
                pos,
                size,
                transform,
                texture,
                radius,
                ..
            } = request.command
            else {
                panic!("background blur submits one sampled texture");
            };
            assert_eq!(*pos, Point::new(self.output_bounds.x, self.output_bounds.y));
            assert_eq!(
                *size,
                Point::new(self.output_bounds.w, self.output_bounds.h)
            );
            assert_eq!(*transform, Transform::IDENTITY);
            assert_eq!(*radius, Fixed::from_int(6));
            assert_eq!(texture.width, 30);
            assert_eq!(texture.height, 30);
            assert_eq!(request.clip, Rect::new(0, 0, 100, 100));
            self.draws += 1;
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let descriptor = view();
    assert_eq!(
        descriptor.component_filter(),
        Some(crate::ecs::ComponentKey::of::<BackgroundBlur>())
    );
    assert_eq!(descriptor.priority(), Some(45));
    assert_eq!(descriptor.invalidation(), ViewInvalidation::Visual);
    assert!(descriptor.auto_attach().is_none());
    assert!(descriptor.inputs().is_none());
    let render = descriptor.render().unwrap();
    let mut world = World::new();
    let entity = world.spawn(BackgroundBlur::new(4).with_spread(3));
    let style = Style {
        border_radius: Fixed::from_int(6),
        ..Style::default()
    };
    let rect = Rect::new(4, 4, 12, 12);
    let clip = Rect::new(0, 0, 100, 100);
    let transform = Transform::translate(Fixed::from_int(10), Fixed::from_int(20))
        .compose(&Transform::scale(Fixed::from_int(2), Fixed::from_int(2)));

    for _ in 0..2 {
        let mut renderer = PreparedReadback {
            sample_bounds: Rect::new(11, 21, 38, 38),
            output_bounds: Rect::new(15, 25, 30, 30),
            texture: RefCell::new(Some(
                Texture::owned(38, 38, ColorFormat::RGBA8888).expect("valid pixel storage"),
            )),
            prepared: Cell::new(false),
            draws: 0,
        };
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &clip,
            transform,
            None,
            WidgetState::Enabled,
        );
        assert_eq!(
            crate::test_support::tracked_allocations(|| render(&world, entity, &mut paint)),
            0
        );
        assert_eq!(paint.error(), None);
        assert_eq!(renderer.draws, 1);
        assert!(renderer.texture.borrow().is_none());
    }
}

#[test]
fn partial_child_damage_expands_to_full_blur_sample_region() {
    use crate::app::{App, AppConfig};
    use crate::core::reactive::Signal;
    use crate::prelude::*;
    use crate::render::texture::Region;
    use crate::surface::{FramebufferAccess, framebuf::FramebufSurface};
    use crate::types::{Color, Dimension};
    use crate::ui::layout::Position;

    let (w, h) = (160u16, 120u16);
    let mut app = App::builder(FramebufSurface::headless(w, h))
        .config(AppConfig::default())
        .build();

    let child_x = Signal::new(10i32);
    let child_x_ui = child_x.clone();
    let root = app.spawn_root().bg_color(Color::rgb(20, 22, 28)).id();
    app.compose(root, |cx| {
        let _ = crate::ui! {
            View (frame: Dimension::FULL) {
                View (
                    position: Position::Absolute,
                    left: 50,
                    top: 20,
                    width: 60,
                    height: 80,
                    bg_color: Color::rgb(220, 90, 60)
                )
                View (
                    position: Position::Absolute,
                    left: 24,
                    top: 36,
                    width: 112,
                    height: 48,
                    border_radius: 8,
                    bg_color: Color::rgba(255, 255, 255, 180)
                ) [
                    BackgroundBlur::new(6),
                ] {
                    View (
                        position: Position::Absolute,
                        left: ${ child_x_ui.get() },
                        top: 12,
                        width: 24,
                        height: 24,
                        border_radius: 4,
                        bg_color: Color::rgb(40, 120, 255)
                    )
                }
            }
        };
    });
    app.step();

    // Move only the inner child, triggering a partial dirty clip inside the BackgroundBlur panel.
    child_x.set(68);
    app.step();

    let read_fb = |app: &mut App<FramebufSurface<fn(&[u8], crate::types::PhysicalRect)>>| {
        let fb = app.backend.framebuffer();
        let mut buf = alloc::vec![0u8; usize::from(w) * usize::from(h) * 4];
        let src = fb.read_pixels().unwrap();
        let mut dst = Texture::new(&mut buf, w, h, ColorFormat::RGBA8888).unwrap();
        dst.pixels_mut()
            .unwrap()
            .copy_region_from(
                &src,
                Region::new(0, 0, u32::from(w), u32::from(h)).unwrap(),
                [0, 0],
            )
            .unwrap();
        buf
    };
    let incremental = read_fb(&mut app);

    app.world.invalidate_rect(Rect::new(0, 0, w, h));
    app.step();
    let clean = read_fb(&mut app);

    assert_eq!(
        incremental, clean,
        "partial child damage inside BackgroundBlur must match a clean full redraw pixel-for-pixel"
    );
}

#[test]
fn partial_child_damage_expands_to_full_blur_sample_region_at_2x_hidpi() {
    use crate::app::{App, AppConfig};
    use crate::core::reactive::Signal;
    use crate::prelude::*;
    use crate::render::texture::Region;
    use crate::surface::{FramebufferAccess, framebuf::FramebufSurface};
    use crate::types::{Color, Dimension};
    use crate::ui::layout::Position;

    let (logical_w, logical_h) = (160u16, 120u16);
    let (phys_w, phys_h) = (logical_w * 2, logical_h * 2);
    let surface = FramebufSurface::builder(
        phys_w,
        phys_h,
        (|_, _| {}) as fn(&[u8], crate::types::PhysicalRect),
    )
    .scale(Fixed::from_int(2))
    .build();
    let mut app = App::builder(surface).config(AppConfig::default()).build();

    let child_x = Signal::new(10i32);
    let child_x_ui = child_x.clone();
    let root = app.spawn_root().bg_color(Color::rgb(20, 22, 28)).id();
    app.compose(root, |cx| {
        let _ = crate::ui! {
            View (frame: Dimension::FULL) {
                View (
                    position: Position::Absolute,
                    left: 50,
                    top: 20,
                    width: 60,
                    height: 80,
                    bg_color: Color::rgb(220, 90, 60)
                )
                View (
                    position: Position::Absolute,
                    left: 24,
                    top: 36,
                    width: 112,
                    height: 48,
                    border_radius: 8,
                    bg_color: Color::rgba(255, 255, 255, 180)
                ) [
                    BackgroundBlur::new(8),
                ] {
                    View (
                        position: Position::Absolute,
                        left: ${ child_x_ui.get() },
                        top: 12,
                        width: 24,
                        height: 24,
                        border_radius: 4,
                        bg_color: Color::rgb(40, 120, 255)
                    )
                }
            }
        };
    });
    app.step();

    // Warm up the first partial-damage reactive/dirty pass, then verify
    // steady-state 2x HiDPI BackgroundBlur performs zero heap allocations.
    child_x.set(40);
    app.step();

    child_x.set(68);
    let allocs = crate::test_support::tracked_allocations(|| {
        app.step();
    });
    assert_eq!(
        allocs, 0,
        "steady-state 2x HiDPI BackgroundBlur must perform zero heap allocations"
    );

    let read_fb = |app: &mut App<FramebufSurface<fn(&[u8], crate::types::PhysicalRect)>>| {
        let fb = app.backend.framebuffer();
        let mut buf = alloc::vec![0u8; usize::from(phys_w) * usize::from(phys_h) * 4];
        let src = fb.read_pixels().unwrap();
        let mut dst = Texture::new(&mut buf, phys_w, phys_h, ColorFormat::RGBA8888).unwrap();
        dst.pixels_mut()
            .unwrap()
            .copy_region_from(
                &src,
                Region::new(0, 0, u32::from(phys_w), u32::from(phys_h)).unwrap(),
                [0, 0],
            )
            .unwrap();
        buf
    };
    let incremental = read_fb(&mut app);

    app.world
        .invalidate_rect(Rect::new(0, 0, logical_w, logical_h));
    app.step();
    let clean = read_fb(&mut app);

    assert_eq!(
        incremental, clean,
        "partial child damage inside 2x HiDPI BackgroundBlur must match clean redraw pixel-for-pixel"
    );
}
