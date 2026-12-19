use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::sw::blur::{alpha_for_radius, iir_blur_inplace};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, Point, Rect, Transform};

/// Downsample an `RGBA8888` pixel buffer `2×2` in place into its leading
/// `half_w × half_h` tightly-packed bytes (zero heap allocations).
///
/// Every output pixel `(dx, dy)` writes to `dy * half_w * 4 + dx * 4`, which
/// is strictly `<=` the source offset `(2 * dy) * src_stride + (2 * dx) * 4`
/// for all `(dx, dy) != (0, 0)` (and reads before writing at `(0, 0)`), so a
/// single ascending pass never clobbers unread source pixels.
fn downsample_2x2_rgba8888_inplace(
    buf: &mut [u8],
    src_w: usize,
    src_h: usize,
    src_stride: usize,
) -> (usize, usize) {
    let half_w = src_w.div_ceil(2);
    let half_h = src_h.div_ceil(2);
    let full_pairs_x = src_w / 2;
    let dst_stride = half_w * 4;
    for dy in 0..half_h {
        let sy0 = dy * 2;
        let sy1 = (sy0 + 1).min(src_h - 1);
        let r0 = sy0 * src_stride;
        let r1 = sy1 * src_stride;
        let drow = dy * dst_stride;
        for dx in 0..full_pairs_x {
            let s0 = r0 + dx * 8;
            let s1 = r1 + dx * 8;
            let p0 = u32::from_ne_bytes([buf[s0], buf[s0 + 1], buf[s0 + 2], buf[s0 + 3]]);
            let p1 = u32::from_ne_bytes([buf[s0 + 4], buf[s0 + 5], buf[s0 + 6], buf[s0 + 7]]);
            let p2 = u32::from_ne_bytes([buf[s1], buf[s1 + 1], buf[s1 + 2], buf[s1 + 3]]);
            let p3 = u32::from_ne_bytes([buf[s1 + 4], buf[s1 + 5], buf[s1 + 6], buf[s1 + 7]]);
            let rb = (((p0 & 0x00ff_00ff)
                + (p1 & 0x00ff_00ff)
                + (p2 & 0x00ff_00ff)
                + (p3 & 0x00ff_00ff)
                + 0x0002_0002)
                >> 2)
                & 0x00ff_00ff;
            let ga = ((((p0 >> 8) & 0x00ff_00ff)
                + ((p1 >> 8) & 0x00ff_00ff)
                + ((p2 >> 8) & 0x00ff_00ff)
                + ((p3 >> 8) & 0x00ff_00ff)
                + 0x0002_0002)
                >> 2)
                & 0x00ff_00ff;
            let d = drow + dx * 4;
            buf[d..d + 4].copy_from_slice(&(rb | (ga << 8)).to_ne_bytes());
        }
        if full_pairs_x < half_w {
            let sx = src_w - 1;
            let s0 = r0 + sx * 4;
            let s1 = r1 + sx * 4;
            let p0 = u32::from_ne_bytes([buf[s0], buf[s0 + 1], buf[s0 + 2], buf[s0 + 3]]);
            let p2 = u32::from_ne_bytes([buf[s1], buf[s1 + 1], buf[s1 + 2], buf[s1 + 3]]);
            let rb = (((p0 & 0x00ff_00ff) + (p2 & 0x00ff_00ff) + 0x0001_0001) >> 1) & 0x00ff_00ff;
            let ga = ((((p0 >> 8) & 0x00ff_00ff) + ((p2 >> 8) & 0x00ff_00ff) + 0x0001_0001) >> 1)
                & 0x00ff_00ff;
            let d = drow + full_pairs_x * 4;
            buf[d..d + 4].copy_from_slice(&(rb | (ga << 8)).to_ne_bytes());
        }
    }
    (half_w, half_h)
}

#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct BackgroundBlur {
    pub radius: Fixed,
    pub spread: Fixed,
}

#[mirui::native]
impl BackgroundBlur {
    pub fn new(radius: impl Into<Fixed>) -> Self {
        Self {
            radius: radius.into(),
            spread: Fixed::ZERO,
        }
    }

    pub fn with_spread(mut self, spread: impl Into<Fixed>) -> Self {
        self.spread = spread.into();
        self
    }
}

#[crate::view(component = BackgroundBlur, name = "BackgroundBlur", priority = 45)]
fn background_blur_render(bg: component!(), paint: paint!()) {
    if bg.radius <= Fixed::ZERO {
        return;
    }

    let base_rect = paint.transform().apply_rect_bbox(paint.rect());
    let alpha = alpha_for_radius(bg.radius);

    let radius = bg.radius.clamp(Fixed::ZERO, Fixed::from_int(256));
    let spread = bg.spread.clamp(Fixed::ZERO, Fixed::from_int(256));
    let output_rect = if spread > Fixed::ZERO {
        base_rect.inflate(spread)
    } else {
        base_rect
    };
    let sample_rect = output_rect.inflate(radius);

    let mut tmp = match paint.sample_target_region(sample_rect) {
        Some(texture) => texture,
        None => return,
    };
    let format = tmp.format;
    let bpp = format.bytes_per_pixel();
    let (crop_x, crop_y, crop_w, crop_h) = {
        match tmp.pixels_mut() {
            Ok(mut pixels) => {
                let src_w = usize::from(pixels.width());
                let src_h = usize::from(pixels.height());
                if src_w == 0
                    || src_h == 0
                    || sample_rect.w <= Fixed::ZERO
                    || sample_rect.h <= Fixed::ZERO
                {
                    return;
                }
                // On HiDPI targets (`scale >= 1.75×`) with `radius >= 4`, blur at
                // half physical resolution (`2×2` box downsample in-place, zero
                // heap allocations) with half the radius — matching physical blur
                // width at 4× fewer IIR pixels and letting the SW 2× blit fast path
                // reconstruct the smooth backdrop.
                let use_half_res = format == ColorFormat::RGBA8888
                    && radius >= Fixed::from_int(4)
                    && src_w >= 64
                    && src_h >= 32
                    && Fixed::from_int(src_w as i32) >= sample_rect.w * Fixed::from_ratio(7, 4)
                    && Fixed::from_int(src_h as i32) >= sample_rect.h * Fixed::from_ratio(7, 4);
                let (work_w, work_h, work_stride) = if use_half_res {
                    let src_stride = pixels.stride();
                    let buf = pixels.bytes_mut();
                    let (half_w, half_h) =
                        downsample_2x2_rgba8888_inplace(buf, src_w, src_h, src_stride);
                    let half_bytes = half_w * half_h * bpp;
                    let half_alpha = alpha_for_radius(radius / Fixed::from_int(2));
                    let half_r = Rect::new(
                        Fixed::ZERO,
                        Fixed::ZERO,
                        Fixed::from_int(half_w as i32),
                        Fixed::from_int(half_h as i32),
                    );
                    if let Ok(mut half_tex) =
                        Texture::new(&mut buf[..half_bytes], half_w as u16, half_h as u16, format)
                        && let Ok(mut half_pixels) = half_tex.pixels_mut()
                    {
                        iir_blur_inplace(&mut half_pixels, half_alpha, half_r);
                    }
                    (half_w, half_h, half_w * bpp)
                } else {
                    let r = Rect::new(
                        Fixed::ZERO,
                        Fixed::ZERO,
                        Fixed::from_int(src_w as i32),
                        Fixed::from_int(src_h as i32),
                    );
                    iir_blur_inplace(&mut pixels, alpha, r);
                    (src_w, src_h, pixels.stride())
                };

                let map_px = |delta: Fixed, total: Fixed, px: usize| -> usize {
                    let scaled = (delta * Fixed::from_int(px as i32)) / total;
                    scaled.round().to_int().clamp(0, px as i32) as usize
                };
                let cx = map_px(output_rect.x - sample_rect.x, sample_rect.w, work_w)
                    .min(work_w.saturating_sub(1));
                let cy = map_px(output_rect.y - sample_rect.y, sample_rect.h, work_h)
                    .min(work_h.saturating_sub(1));
                let cw = map_px(output_rect.w, sample_rect.w, work_w).clamp(1, work_w - cx);
                let ch = map_px(output_rect.h, sample_rect.h, work_h).clamp(1, work_h - cy);

                // Compact the inner output_rect rows in-place to the start of `tmp` (zero heap allocs).
                if cx != 0 || cy != 0 || cw != work_w || ch != work_h {
                    let dst_stride = cw * bpp;
                    let buf = pixels.bytes_mut();
                    for y in 0..ch {
                        let src_start = (cy + y) * work_stride + cx * bpp;
                        let dst_start = y * dst_stride;
                        if src_start != dst_start {
                            buf.copy_within(src_start..src_start + dst_stride, dst_start);
                        }
                    }
                }
                (cx, cy, cw as u16, ch as u16)
            }
            Err(error) => {
                paint.fail(error);
                return;
            }
        }
    };

    let corner_radius = paint.style().border_radius;
    // output_rect already has the paint transform baked in; applying it again would double-translate.
    if crop_x != 0 || crop_y != 0 || crop_w != tmp.width || crop_h != tmp.height {
        let Ok(Some(pixels)) = tmp.pixels() else {
            return;
        };
        let byte_len = usize::from(crop_w) * usize::from(crop_h) * bpp;
        let Ok(mut cropped) =
            Texture::from_ref(&pixels.bytes()[..byte_len], crop_w, crop_h, format)
        else {
            return;
        };
        cropped.alpha_mode = tmp.alpha_mode;
        cropped.transient = true;
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(output_rect.x, output_rect.y),
            size: Point::new(output_rect.w, output_rect.h),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &cropped,
            opa: 255,
            radius: corner_radius,
            composite: CompositeMode::SourceOver,
        });
    } else {
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(output_rect.x, output_rect.y),
            size: Point::new(output_rect.w, output_rect.h),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &tmp,
            opa: 255,
            radius: corner_radius,
            composite: CompositeMode::SourceOver,
        });
    }
    paint.recycle_sampled_target(tmp);
}

pub(crate) use background_blur_render::declaration as view_declaration;
pub use background_blur_render::view;

#[cfg(test)]
mod tests {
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

            fn submit(
                &mut self,
                draw: &::mirui::render::PreparedDraw<'_>,
            ) -> Result<(), RenderError> {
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
            .with_config(AppConfig::default())
            .build();
        app.with_default_systems();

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
        let surface = FramebufSurface::with_scale(
            phys_w,
            phys_h,
            Fixed::from_int(2),
            (|_, _| {}) as fn(&[u8], crate::types::PhysicalRect),
        );
        let mut app = App::builder(surface)
            .with_config(AppConfig::default())
            .build();
        app.with_default_systems();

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
}
