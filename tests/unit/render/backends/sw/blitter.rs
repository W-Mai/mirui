use alloc::vec;
use alloc::vec::Vec;

use super::{NoopBlitter, PixelBlitter};
use crate::render::canvas::Canvas;
use crate::render::command::CompositeMode;
use crate::render::factory::{
    BandRendererMaker, FullFrameFactory, RendererFactory, SwBandRendererFactory, SwRendererFactory,
};
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::render::renderer::Renderer;
use crate::render::sw::SwRenderer;
use crate::render::texture::{AlphaMode, ColorFormat, Texture, TexturePixels, TexturePixelsMut};
use crate::surface::framebuf::FramebufSurface;
use crate::surface::{BackbufferPersistence, DisplayInfo, FramebufferAccess, Surface};
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Viewport};
use crate::ui::dirty::DirtyRegions;

fn prect(x: u16, y: u16, w: u16, h: u16) -> PhysicalRect {
    PhysicalRect::new(x, y, w, h).expect("valid non-empty physical rect")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Op {
    Fill {
        rect: PhysicalRect,
        color: Color,
    },
    Copy {
        dst_origin: (u16, u16),
        src_rect: PhysicalRect,
    },
    Blend {
        dst_origin: (u16, u16),
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    },
    Scale {
        dst_rect: PhysicalRect,
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    },
    Sync,
}

struct RecordingBlitter {
    ops: Vec<Op>,
    accept_fill: bool,
    accept_copy: bool,
    accept_blend: bool,
    accept_scale: bool,
    perform_fill: bool,
}

impl RecordingBlitter {
    fn accept_all() -> Self {
        Self {
            ops: Vec::new(),
            accept_fill: true,
            accept_copy: true,
            accept_blend: true,
            accept_scale: true,
            perform_fill: false,
        }
    }

    fn reject_all() -> Self {
        Self {
            ops: Vec::new(),
            accept_fill: false,
            accept_copy: false,
            accept_blend: false,
            accept_scale: false,
            perform_fill: false,
        }
    }

    fn sync_count(&self) -> usize {
        self.ops.iter().filter(|op| matches!(op, Op::Sync)).count()
    }
}

impl PixelBlitter for RecordingBlitter {
    fn fill_rect(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        rect: PhysicalRect,
        color: Color,
    ) -> bool {
        self.ops.push(Op::Fill { rect, color });
        if !self.accept_fill {
            return false;
        }
        if self.perform_fill {
            let x0 = i32::from(rect.x());
            let y0 = i32::from(rect.y());
            let x1 = i32::from(rect.right());
            let y1 = i32::from(rect.bottom());
            for y in y0..y1 {
                for x in x0..x1 {
                    dst.blend_pixel_int(x, y, &color, color.a);
                }
            }
        }
        true
    }

    fn copy_rect(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        dst_origin: (u16, u16),
        src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
    ) -> bool {
        self.ops.push(Op::Copy {
            dst_origin,
            src_rect,
        });
        if !self.accept_copy {
            return false;
        }
        for dy in 0..i32::from(src_rect.height()) {
            for dx in 0..i32::from(src_rect.width()) {
                let px = src.get_pixel(i32::from(src_rect.x()) + dx, i32::from(src_rect.y()) + dy);
                dst.set_pixel(
                    i32::from(dst_origin.0) + dx,
                    i32::from(dst_origin.1) + dy,
                    &px,
                );
            }
        }
        true
    }

    fn blend_blit(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        dst_origin: (u16, u16),
        _src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    ) -> bool {
        self.ops.push(Op::Blend {
            dst_origin,
            src_rect,
            opa,
            alpha_mode,
        });
        self.accept_blend
    }

    fn scale_blit(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        dst_rect: PhysicalRect,
        _src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    ) -> bool {
        self.ops.push(Op::Scale {
            dst_rect,
            src_rect,
            opa,
            alpha_mode,
        });
        self.accept_scale
    }

    fn sync(&mut self) {
        self.ops.push(Op::Sync);
    }
}

struct TwoBufSurface<'a> {
    active: &'a mut [u8],
    inactive: &'a mut [u8],
    w: u16,
    h: u16,
}

impl Surface for TwoBufSurface<'_> {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(self.w, self.h, Fixed::ONE, ColorFormat::RGBA8888)
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    fn poll_event(&mut self) -> Option<crate::surface::InputEvent> {
        None
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn buffer_count(&self) -> usize {
        2
    }
}

impl FramebufferAccess for TwoBufSurface<'_> {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(self.active, self.w, self.h, ColorFormat::RGBA8888).unwrap()
    }

    fn all_buffers(&mut self) -> Vec<Texture<'_>> {
        vec![
            Texture::new(self.active, self.w, self.h, ColorFormat::RGBA8888).unwrap(),
            Texture::new(self.inactive, self.w, self.h, ColorFormat::RGBA8888).unwrap(),
        ]
    }
}

#[test]
fn noop_blitter_is_zero_sized() {
    assert_eq!(core::mem::size_of::<NoopBlitter>(), 0);
    assert!(NoopBlitter.is_noop());
    assert_eq!(
        core::mem::size_of::<SwRendererFactory<NoopBlitter>>(),
        core::mem::size_of::<crate::render::backends::sw::SwScratch>()
            + core::mem::size_of::<crate::render::SwRasterizer>()
    );
}

#[test]
fn clear_and_fill_rect_route_to_blitter_and_dedup_contained_solid_fills() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).unwrap();
    let mut blitter = RecordingBlitter::accept_all();
    let bg = Color::rgb(12, 34, 56);
    let accent = Color::rgb(200, 100, 50);
    {
        let mut r = SwRenderer::affine(tex).with_blitter(&mut blitter);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);

        // Full-screen clear -> forwarded.
        r.clear(&PhysicalRect::from_size(32, 32), &bg);
        // Contained identical solid fill -> deduplicated!
        r.fill_rect(
            &Rect::new(4, 4, 24, 24),
            &Rect::new(0, 0, 32, 32),
            &bg,
            Fixed::ZERO,
            255,
        );
        // Different color -> forwarded.
        r.fill_rect(
            &Rect::new(4, 4, 10, 10),
            &Rect::new(0, 0, 32, 32),
            &accent,
            Fixed::ZERO,
            255,
        );
        // Same bg again after accent -> NOT deduplicated!
        r.fill_rect(
            &Rect::new(0, 0, 32, 32),
            &Rect::new(0, 0, 32, 32),
            &bg,
            Fixed::ZERO,
            255,
        );
        // Semi-transparent fill -> forwarded with effective alpha and clears dedup state.
        r.fill_rect(
            &Rect::new(2, 2, 8, 8),
            &Rect::new(0, 0, 32, 32),
            &accent,
            Fixed::ZERO,
            128,
        );
        // Same bg after translucent draw -> NOT deduplicated!
        r.fill_rect(
            &Rect::new(2, 2, 8, 8),
            &Rect::new(0, 0, 32, 32),
            &bg,
            Fixed::ZERO,
            255,
        );
        Canvas::flush(&mut r).unwrap();
    }

    assert_eq!(
        blitter.ops,
        vec![
            Op::Fill {
                rect: prect(0, 0, 32, 32),
                color: bg,
            },
            Op::Fill {
                rect: prect(4, 4, 10, 10),
                color: accent,
            },
            Op::Fill {
                rect: prect(0, 0, 32, 32),
                color: bg,
            },
            Op::Fill {
                rect: prect(2, 2, 8, 8),
                color: Color::rgba(200, 100, 50, 128),
            },
            Op::Fill {
                rect: prect(2, 2, 8, 8),
                color: bg,
            },
            Op::Sync,
        ]
    );
}

#[test]
fn rounded_rect_accelerates_center_band_and_matches_cpu_bit_exact() {
    for radius in [6, 20] {
        let mut cpu_buf = vec![0x22u8; 64 * 64 * 4];
        let mut hw_buf = vec![0x22u8; 64 * 64 * 4];
        let color = Color::rgba(40, 180, 90, 200);
        let area = Rect::new(4, 4, 56, 56);
        let clip = Rect::new(0, 0, 64, 64);

        {
            let tex = Texture::new(&mut cpu_buf, 64, 64, ColorFormat::RGBA8888).unwrap();
            let mut r = SwRenderer::affine(tex);
            r.fill_rect(&area, &clip, &color, Fixed::from_int(radius), 255);
            Canvas::flush(&mut r).unwrap();
        }

        let mut blitter = RecordingBlitter::accept_all();
        blitter.perform_fill = true;
        {
            let tex = Texture::new(&mut hw_buf, 64, 64, ColorFormat::RGBA8888).unwrap();
            let mut r = SwRenderer::affine(tex).with_blitter(&mut blitter);
            r.fill_rect(&area, &clip, &color, Fixed::from_int(radius), 255);
            Canvas::flush(&mut r).unwrap();
        }

        assert!(
            blitter.ops.iter().any(|op| matches!(op, Op::Fill { .. })),
            "rounded rect r={radius} should accelerate interior fill band"
        );
        assert!(
            blitter.sync_count() >= 1,
            "sync must run before corner AA CPU fallback"
        );
        assert_eq!(
            hw_buf, cpu_buf,
            "rounded rect r={radius} must match CPU output bit-for-bit"
        );
    }
}

#[test]
fn blit_dispatch_selects_copy_blend_and_scale_correctly() {
    let mut dst_buf = vec![0u8; 64 * 64 * 4];
    let mut src_buf = vec![0xAAu8; 16 * 16 * 4];
    let mut opaque_src = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGB565).unwrap();
    opaque_src.alpha_mode = AlphaMode::Opaque;

    let mut alpha_buf = vec![0x80u8; 16 * 16 * 4];
    let mut blend_src = Texture::new(&mut alpha_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    blend_src.alpha_mode = AlphaMode::Blend;

    let mut blitter = RecordingBlitter::accept_all();
    {
        let dst_tex = Texture::new(&mut dst_buf, 64, 64, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::affine(dst_tex).with_blitter(&mut blitter);
        let clip = Rect::new(0, 0, 64, 64);
        let src_rect = Rect::new(0, 0, 16, 16);

        // 1:1 opaque -> copy_rect
        r.blit(
            &opaque_src,
            &src_rect,
            Point::new(4, 6),
            Point::new(16, 16),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 1:1 with opa < 255 -> blend_blit
        r.blit(
            &opaque_src,
            &src_rect,
            Point::new(4, 6),
            Point::new(16, 16),
            &clip,
            180,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 1:1 with Blend source -> blend_blit
        r.blit(
            &blend_src,
            &src_rect,
            Point::new(8, 8),
            Point::new(16, 16),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 2x unclipped scale -> scale_blit
        r.blit(
            &opaque_src,
            &src_rect,
            Point::new(10, 10),
            Point::new(32, 32),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 2x clipped on even boundary (exact integer sub-crop) -> scale_blit
        r.blit(
            &opaque_src,
            &src_rect,
            Point::new(10, 10),
            Point::new(32, 32),
            &Rect::new(14, 12, 20, 24),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 2x clipped on odd boundary (non-exact sub-crop) -> CPU fallback, no scale_blit
        r.blit(
            &opaque_src,
            &src_rect,
            Point::new(10, 10),
            Point::new(32, 32),
            &Rect::new(11, 10, 20, 20),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        Canvas::flush(&mut r).unwrap();
    }

    assert_eq!(
        blitter.ops,
        vec![
            Op::Copy {
                dst_origin: (4, 6),
                src_rect: prect(0, 0, 16, 16),
            },
            Op::Blend {
                dst_origin: (4, 6),
                src_rect: prect(0, 0, 16, 16),
                opa: 180,
                alpha_mode: AlphaMode::Opaque,
            },
            Op::Blend {
                dst_origin: (8, 8),
                src_rect: prect(0, 0, 16, 16),
                opa: 255,
                alpha_mode: AlphaMode::Blend,
            },
            Op::Scale {
                dst_rect: prect(10, 10, 32, 32),
                src_rect: prect(0, 0, 16, 16),
                opa: 255,
                alpha_mode: AlphaMode::Opaque,
            },
            Op::Scale {
                dst_rect: prect(14, 12, 20, 24),
                src_rect: prect(2, 1, 10, 12),
                opa: 255,
                alpha_mode: AlphaMode::Opaque,
            },
            // Sync triggered before CPU fallback on odd-clipped scale blit.
            Op::Sync,
        ]
    );
}

#[test]
fn opaque_copy_falls_back_to_blend_blit_when_copy_returns_false() {
    let mut dst_buf = vec![0u8; 32 * 32 * 4];
    let mut src_buf = vec![0xFFu8; 8 * 8 * 4];
    let mut src = Texture::new(&mut src_buf, 8, 8, ColorFormat::RGBA8888).unwrap();
    src.alpha_mode = AlphaMode::Opaque;

    let mut blitter = RecordingBlitter::accept_all();
    blitter.accept_copy = false;
    {
        let dst = Texture::new(&mut dst_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::affine(dst).with_blitter(&mut blitter);
        r.blit(
            &src,
            &Rect::new(0, 0, 8, 8),
            Point::new(2, 3),
            Point::new(8, 8),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        Canvas::flush(&mut r).unwrap();
    }

    assert_eq!(
        blitter.ops,
        vec![
            Op::Copy {
                dst_origin: (2, 3),
                src_rect: prect(0, 0, 8, 8),
            },
            Op::Blend {
                dst_origin: (2, 3),
                src_rect: prect(0, 0, 8, 8),
                opa: 255,
                alpha_mode: AlphaMode::Opaque,
            },
            Op::Sync,
        ]
    );
}

#[test]
fn rgba_with_transparent_pixels_routes_to_blend_not_copy_even_with_default_opaque_mode() {
    let mut dst_buf = vec![0u8; 32 * 32 * 4];
    let mut src_buf = vec![0xFFu8; 8 * 8 * 4];
    // Corner pixel is transparent while center 4x4 subrect is completely opaque.
    src_buf[3] = 0;
    // Default Texture::new sets `alpha_mode = AlphaMode::Opaque`.
    let src = Texture::new(&mut src_buf, 8, 8, ColorFormat::RGBA8888).unwrap();
    assert_eq!(src.alpha_mode, AlphaMode::Opaque);

    let mut blitter = RecordingBlitter::accept_all();
    {
        let dst = Texture::new(&mut dst_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::affine(dst).with_blitter(&mut blitter);
        // Full 8x8 includes transparent corner -> must NOT call copy_rect; routes to blend_blit(Blend)
        r.blit(
            &src,
            &Rect::new(0, 0, 8, 8),
            Point::new(2, 2),
            Point::new(8, 8),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // Scaled full 8x8 -> scale_blit receives AlphaMode::Blend
        r.blit(
            &src,
            &Rect::new(0, 0, 8, 8),
            Point::new(2, 2),
            Point::new(16, 16),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // Opaque interior 4x4 subrect (like a 9-slice center patch) -> safe for copy_rect + Opaque scale_blit!
        r.blit(
            &src,
            &Rect::new(2, 2, 4, 4),
            Point::new(4, 4),
            Point::new(4, 4),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        r.blit(
            &src,
            &Rect::new(2, 2, 4, 4),
            Point::new(4, 4),
            Point::new(12, 12),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        Canvas::flush(&mut r).unwrap();
    }

    assert_eq!(
        blitter.ops,
        vec![
            Op::Blend {
                dst_origin: (2, 2),
                src_rect: prect(0, 0, 8, 8),
                opa: 255,
                alpha_mode: AlphaMode::Blend,
            },
            Op::Scale {
                dst_rect: prect(2, 2, 16, 16),
                src_rect: prect(0, 0, 8, 8),
                opa: 255,
                alpha_mode: AlphaMode::Blend,
            },
            Op::Copy {
                dst_origin: (4, 4),
                src_rect: prect(2, 2, 4, 4),
            },
            Op::Scale {
                dst_rect: prect(4, 4, 12, 12),
                src_rect: prect(2, 2, 4, 4),
                opa: 255,
                alpha_mode: AlphaMode::Opaque,
            },
            Op::Sync,
        ]
    );
}

#[test]
fn active_clip_mask_bypasses_blitter_completely() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let mut blitter = RecordingBlitter::accept_all();
    {
        let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::affine(tex).with_blitter(&mut blitter);
        let clip_path = Path::rect(4.into(), 4.into(), 24.into(), 24.into());
        r.push_clip(&clip_path, &Transform::IDENTITY, FillRule::NonZero);
        r.fill_rect(
            &Rect::new(0, 0, 32, 32),
            &Rect::new(0, 0, 32, 32),
            &Color::rgb(255, 0, 0),
            Fixed::ZERO,
            255,
        );
        r.pop_clip();
        Canvas::flush(&mut r).unwrap();
    }
    assert!(
        blitter.ops.is_empty(),
        "blitter must not be called while clip_mask is active: {:?}",
        blitter.ops
    );
}

#[test]
fn reject_all_blitter_matches_noop_bit_exact_and_never_syncs_when_idle() {
    let mut noop_buf = vec![0u8; 32 * 32 * 2];
    let mut reject_buf = vec![0u8; 32 * 32 * 2];
    let mut src_buf = vec![0x55u8; 8 * 8 * 2];
    let src = Texture::new(&mut src_buf, 8, 8, ColorFormat::RGB565).unwrap();

    let run = |buf: &mut [u8], blitter: Option<&mut dyn PixelBlitter>| {
        let tex = Texture::new(buf, 32, 32, ColorFormat::RGB565).unwrap();
        let mut r = SwRenderer::affine(tex);
        if let Some(b) = blitter {
            r = r.with_blitter(b);
        }
        r.clear(&PhysicalRect::from_size(32, 32), &Color::rgb(10, 20, 30));
        r.fill_rect(
            &Rect::new(4, 4, 20, 18),
            &Rect::new(0, 0, 32, 32),
            &Color::rgb(220, 80, 40),
            Fixed::from_int(4),
            200,
        );
        r.blit(
            &src,
            &Rect::new(0, 0, 8, 8),
            Point::new(6, 6),
            Point::new(16, 16),
            &Rect::new(0, 0, 32, 32),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        Canvas::flush(&mut r).unwrap();
    };

    run(&mut noop_buf, None);
    let mut blitter = RecordingBlitter::reject_all();
    run(&mut reject_buf, Some(&mut blitter));

    assert_eq!(reject_buf, noop_buf);
    assert_eq!(
        blitter.sync_count(),
        0,
        "sync must not be called when blitter never accepted work"
    );
}

#[test]
fn prepare_readback_and_flush_sync_dirty_blitter_only_when_needed() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let mut blitter = RecordingBlitter::accept_all();
    {
        let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::affine(tex).with_blitter(&mut blitter);
        r.clear(&PhysicalRect::from_size(16, 16), &Color::rgb(1, 2, 3));
        Renderer::prepare_readback(&mut r, &Rect::new(0, 0, 16, 16)).unwrap();
        // Second prepare_readback without new blitter work is a no-op.
        Renderer::prepare_readback(&mut r, &Rect::new(0, 0, 16, 16)).unwrap();
        // New blitter work followed by explicit flush triggers exactly one more sync.
        r.fill_rect(
            &Rect::new(0, 0, 8, 8),
            &Rect::new(0, 0, 16, 16),
            &Color::rgb(9, 8, 7),
            Fixed::ZERO,
            255,
        );
        Renderer::flush(&mut r).unwrap();
        // Repeated flush while clean is a no-op.
        Renderer::flush(&mut r).unwrap();
    }
    assert_eq!(blitter.sync_count(), 2);
}

#[test]
fn factories_attach_blitter_and_accelerate_mirror_buffers_and_bands() {
    // 1. SwRendererFactory::with_blitter + mirror_buffers
    let mut surface = FramebufSurface::headless(16, 16);
    let mut factory = SwRendererFactory::affine().with_blitter(RecordingBlitter::accept_all());
    let viewport = Viewport::new(16, 16, Fixed::ONE);
    {
        let mut r = factory.make(&mut surface, &viewport);
        r.clear(&PhysicalRect::from_size(16, 16), &Color::rgb(7, 8, 9));
        Canvas::flush(&mut r).unwrap();
    }
    assert!(
        factory
            .blitter()
            .ops
            .iter()
            .any(|op| matches!(op, Op::Fill { .. }))
    );

    factory.blitter_mut().ops.clear();
    let plan = DirtyRegions::new();
    let redraw = [prect(2, 3, 6, 5)];
    let mut buf0 = vec![0x11u8; 16 * 16 * 4];
    let mut buf1 = vec![0x00u8; 16 * 16 * 4];
    let mut surface2 = TwoBufSurface {
        active: buf0.as_mut_slice(),
        inactive: buf1.as_mut_slice(),
        w: 16,
        h: 16,
    };
    factory
        .mirror_buffers(&mut surface2, &plan, &redraw, &viewport)
        .unwrap();
    assert_eq!(
        factory.blitter().ops,
        vec![
            Op::Copy {
                dst_origin: (2, 3),
                src_rect: prect(2, 3, 6, 5),
            },
            Op::Sync,
        ]
    );
    drop(surface2);
    assert_eq!(buf1[3 * 16 * 4 + 2 * 4], 0x11);

    // 2. SwBandRendererFactory::with_blitter translates global coords to band-local coords
    let mut band_factory =
        SwBandRendererFactory::affine().with_blitter(RecordingBlitter::accept_all());
    let mut strip_buf = vec![0u8; 16 * 8 * 4];
    let band_area = prect(0, 8, 16, 8);
    {
        let mut band = band_factory
            .make_band(&mut strip_buf, band_area, ColorFormat::RGBA8888, &viewport)
            .unwrap();
        band.clear(&band_area, &Color::rgb(1, 2, 3));
        Renderer::flush(&mut band).unwrap();
    }
    assert_eq!(
        band_factory.blitter().ops,
        vec![
            Op::Fill {
                rect: prect(0, 0, 16, 8),
                color: Color::rgb(1, 2, 3),
            },
            Op::Sync,
        ]
    );
}
