use super::super::SwRenderer;
use super::*;
use crate::render::texture::{AlphaMode, ColorFormat, Texture};
use crate::types::Color;
use alloc::vec;

impl SwRenderer<'_> {
    #[allow(clippy::too_many_arguments)]
    fn blit_sdf_glyph(
        &mut self,
        atlas: &[u8],
        source_size: u16,
        bit_depth: u8,
        spread: u16,
        cx: i32,
        cy: i32,
        target_size: u16,
        phys_bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) {
        let layout = match bit_depth {
            4 => mirx::image::SampleLayout::A4,
            8 => mirx::image::SampleLayout::A8,
            _ => return,
        };
        let surface = mirx::image::SurfaceDescriptor::new(
            u32::from(source_size),
            u32::from(source_size),
            layout,
            mirx::image::ColorDescription::NONE,
        )
        .expect("supported scalar layout");
        let region = surface
            .region(0, 0, u32::from(source_size), u32::from(source_size))
            .unwrap();
        let stride = (u32::from(source_size) * u32::from(bit_depth)).div_ceil(8);
        let field = SignedDistanceField::new(atlas, stride, region, bit_depth, spread).unwrap();
        self.blit_scaled_sdf_field(
            None,
            field,
            Point::new(cx, cy),
            Fixed::from_ratio(i32::from(target_size), i32::from(source_size)),
            phys_bounds,
            color,
            opa,
        );
    }
}

fn pixel_alpha(buf: &[u8], stride: usize, x: usize, y: usize) -> u8 {
    // RGBA8888: byte 3 of (y * stride + x) * 4.
    buf[(y * stride + x) * 4 + 3]
}

/// Build a 4×4 4-bit atlas where the inner 2×2 is "deep inside"
/// (q = 15) and the outer ring is "deep outside" (q = 0). Blitting
/// it should paint the centre opaque and leave the corners blank.
fn build_inside_outside_atlas() -> alloc::vec::Vec<u8> {
    let mut atlas = vec![0u8; 8];
    let set = |buf: &mut [u8], x: usize, y: usize, q: u8| {
        let idx = y * 4 + x;
        let byte_idx = idx >> 1;
        if idx & 1 == 0 {
            buf[byte_idx] = (buf[byte_idx] & 0x0F) | ((q & 0x0F) << 4);
        } else {
            buf[byte_idx] = (buf[byte_idx] & 0xF0) | (q & 0x0F);
        }
    };
    for y in 0..4 {
        for x in 0..4 {
            let inside = (1..=2).contains(&x) && (1..=2).contains(&y);
            set(&mut atlas, x, y, if inside { 15 } else { 0 });
        }
    }
    atlas
}

#[test]
fn blit_inside_pixel_opaque_outside_blank() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    let mut tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    let mut backend = SwRenderer::new(tex);

    let atlas = build_inside_outside_atlas();
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_sdf_glyph(&atlas, 4, 4, 1, 0, 0, 4, (0, 0, 8, 8), &color, 255);

    // Centre of the inside region (source x=1.5..2.5) → opaque.
    assert!(
        pixel_alpha(&buf, 8, 1, 1) >= 200,
        "expected high alpha inside, got {}",
        pixel_alpha(&buf, 8, 1, 1)
    );
    // Corner pixel: source 0..1 is in the deep-outside region →
    // blank.
    assert_eq!(
        pixel_alpha(&buf, 8, 0, 0),
        0,
        "expected blank corner, got {}",
        pixel_alpha(&buf, 8, 0, 0)
    );
}

/// Build an 8×8 4-bit atlas with a 1px-wide vertical stem at
/// column 4. Inside the stem distance is +; one px either side is
/// the edge; beyond is outside. This is the thin-stroke case that
/// a fixed-width coverage ramp renders at ~50% (the faded-stem
/// bug); the gradient-normalized ramp must resolve it to solid.
fn build_thin_stem_atlas(spread: u16) -> alloc::vec::Vec<u8> {
    let n = 8usize;
    let mut atlas = vec![0u8; n * n / 2];
    let set = |buf: &mut [u8], x: usize, y: usize, q: u8| {
        let idx = y * n + x;
        let bi = idx >> 1;
        if idx & 1 == 0 {
            buf[bi] = (buf[bi] & 0x0F) | ((q & 0x0F) << 4);
        } else {
            buf[bi] = (buf[bi] & 0xF0) | (q & 0x0F);
        }
    };
    // Signed distance to the stem at column 4 (stem occupies x∈[4,5)).
    // Encode like the host quantizer: q = round(d/spread*7.5 + 7.5).
    for y in 0..n {
        for x in 0..n {
            let cx = x as f32 + 0.5;
            let d = 0.5 - (cx - 4.5).abs();
            let dc = d.clamp(-(spread as f32), spread as f32);
            let q = (dc / spread as f32 * 7.5 + 7.5).round().clamp(0.0, 15.0) as u8;
            set(&mut atlas, x, y, q);
        }
    }
    atlas
}

#[test]
fn thin_stem_renders_solid_not_half_coverage() {
    let spread = 2u16;
    let atlas = build_thin_stem_atlas(spread);
    let mut buf = vec![0u8; 8 * 8 * 4];
    let mut tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_sdf_glyph(&atlas, 8, 4, spread, 0, 0, 8, (0, 0, 8, 8), &color, 255);

    // The stem column (x=4) must read as solid, not the ~137/255
    // (≈54%) the fixed-ramp produced. Gradient normalization should
    // push the stem-center coverage high.
    let stem = pixel_alpha(&buf, 8, 4, 3);
    assert!(
        stem >= 200,
        "thin stem should render near-solid, got alpha {stem}",
    );
}

#[test]
fn blit_respects_clip_bounds() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    let mut tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    let mut backend = SwRenderer::new(tex);

    let atlas = build_inside_outside_atlas();
    let color = Color::rgba(255, 255, 255, 255);
    // Tight clip: only y < 2 allowed.
    backend.blit_sdf_glyph(&atlas, 4, 4, 1, 0, 0, 4, (0, 0, 8, 2), &color, 255);

    // Pixel below clip stays blank even though the atlas would
    // otherwise paint it opaque.
    assert_eq!(pixel_alpha(&buf, 8, 1, 2), 0);
    assert_eq!(pixel_alpha(&buf, 8, 1, 3), 0);
}

#[test]
fn blit_upscales_to_non_integer_target() {
    // 4px source atlas rendered to a 10px target (2.5×, not an
    // integer multiple) — the path the zoom animation relies on.
    // The inside region (source 1..3) maps to roughly target
    // 2.5..7.5, so the centre is solid and it paints a 10px box.
    let mut buf = vec![0u8; 16 * 16 * 4];
    let mut tex =
        Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    let mut backend = SwRenderer::new(tex);
    let atlas = build_inside_outside_atlas();
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_sdf_glyph(&atlas, 4, 4, 1, 0, 0, 10, (0, 0, 16, 16), &color, 255);

    // Centre of the 10px render is deep inside → opaque.
    assert!(
        pixel_alpha(&buf, 16, 5, 5) >= 200,
        "expected solid centre at 2.5x, got {}",
        pixel_alpha(&buf, 16, 5, 5)
    );
    // Far corner is outside → blank.
    assert_eq!(pixel_alpha(&buf, 16, 0, 0), 0);
    // Coverage reaches into the lower rows, proving it scaled past
    // the source's 4px extent.
    assert!(
        pixel_alpha(&buf, 16, 5, 7) > 0,
        "render did not reach 10px tall"
    );
}

fn reference(field: &SignedDistanceField<'_>, x: Fixed, y: Fixed, step: Fixed) -> Fixed {
    let (d, dx, dy) = field.sample_with_gradient(x, y);
    let dx = dx * step;
    let dy = dy * step;
    let edge = ((dx * dx + dy * dy).sqrt() / 2).max(Fixed::from_bits(1));
    ((d + edge) / (edge * 2)).clamp(Fixed::ZERO, Fixed::ONE)
}

#[test]
fn byte_ramp_matches_fixed_samples_including_signed_gradients_and_endpoints() {
    let region = mirx::image::Region::new(0, 0, 2, 2).unwrap();
    let mut sequence = 1u32;
    let patterns = [
        [0; 4],
        [255; 4],
        [128; 4],
        [127; 4],
        [0, 255, 255, 0],
        [255, 0, 0, 255],
        [255, 1, 255, 1],
        [127, 128, 129, 127],
    ];
    let random = (0..100).map(|_| {
        sequence = sequence.wrapping_mul(1664525).wrapping_add(1013904223);
        sequence.to_le_bytes()
    });
    for samples in patterns.into_iter().chain(random) {
        for spread in [1, 4, 8] {
            let field = SignedDistanceField::new(&samples, 2, region, 8, spread).unwrap();
            for step in [2, 39, 102, 205, 256, 383, 512].map(Fixed::from_bits) {
                let sampler = ByteSdf::new(&field, step).unwrap();
                for fx in [0, 1, 73, 127, 128, 254, 255] {
                    for fy in [0, 1, 109, 127, 128, 191, 255] {
                        let expected =
                            reference(&field, Fixed::from_bits(fx), Fixed::from_bits(fy), step);
                        assert_eq!(
                            sampler.coverage(samples, fx, fy),
                            expected.to_bits(),
                            "{samples:?} at ({fx}, {fy}), spread {spread}, step {step:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn byte_sampler_respects_atlas_borders_clipping_and_mask_without_allocating() {
    let samples = [
        255, 255, 255, 255, 255, 255, 255, 0, 127, 255, 0, 0, 255, 135, 255, 0, 255, 255,
    ];
    let mask: [u8; 144] = core::array::from_fn(|i| (i * 71) as u8);
    let origin = Point::new(Fixed::from_ratio(-1, 4), Fixed::HALF);
    let size = Fixed::from_ratio(7, 2);
    let step = Fixed::ONE / size;
    for (width, height) in [(3, 2), (1, 2), (3, 1)] {
        let region = mirx::image::Region::new(1, 1, width, height).unwrap();
        let field = SignedDistanceField::new(&samples, 6, region, 8, 4).unwrap();
        for opacity in [0, 1, 127, 231, 255] {
            let mut pixels = [0; 144 * 4];
            let mut texture = Texture::new(&mut pixels, 12, 12, ColorFormat::RGBA8888).unwrap();
            texture.alpha_mode = AlphaMode::Blend;
            let mut renderer = SwRenderer::new(texture);
            renderer
                .scratch
                .clip_mut()
                .clip_stack
                .push(crate::render::backends::sw::ClipMask {
                    alpha: mask.to_vec(),
                });
            let allocations = crate::test_support::tracked_allocations(|| {
                renderer.blit_scaled_sdf_field(
                    None,
                    field,
                    origin,
                    size,
                    (1, 2, 11, 10),
                    &Color::rgb(255, 255, 255),
                    opacity,
                );
            });
            assert_eq!(allocations, 0);
            drop(renderer);
            let end_x = (origin.x + size * width as i32).ceil().to_int();
            let end_y = (origin.y + size * height as i32).ceil().to_int();
            for (i, pixel) in pixels.chunks_exact(4).enumerate() {
                let (x, y) = ((i % 12) as i32, (i / 12) as i32);
                let expected = if (1..end_x.min(11)).contains(&x) && (2..end_y.min(10)).contains(&y)
                {
                    let sx = (Fixed::from_int(x) + Fixed::HALF - origin.x) * step - Fixed::HALF;
                    let sy = (Fixed::from_int(y) + Fixed::HALF - origin.y) * step - Fixed::HALF;
                    let alpha = (reference(&field, sx, sy, step) * i32::from(opacity)).to_int();
                    ((alpha * i32::from(mask[i]) + 127) / 255) as u8
                } else {
                    0
                };
                assert_eq!(pixel[3], expected, "at ({x},{y}) with opacity {opacity}");
            }
        }
    }
}

#[test]
fn packed_and_wide_range_distances_use_the_general_sampler() {
    let region = mirx::image::Region::new(0, 0, 2, 2).unwrap();
    for (bits, spread, step) in [(4, 1, 256), (8, 9, 128), (8, 2, 513), (8, 2, 1)] {
        let field = SignedDistanceField::new(&[0, 128, 0, 255], 2, region, bits, spread).unwrap();
        assert!(ByteSdf::new(&field, Fixed::from_bits(step)).is_none());
    }
}

#[test]
fn fast_bounds_are_exact_and_sdf_cache_matches_uncached_rgb565() {
    let region = mirx::image::Region::new(0, 0, 2, 2).unwrap();
    for spread in [1u16, 2, 4, 8] {
        for step in [2, 39, 102, 133, 205, 256, 383, 512].map(Fixed::from_bits) {
            let dummy = [0u8; 4];
            let field = SignedDistanceField::new(&dummy, 2, region, 8, spread).unwrap();
            let sampler = ByteSdf::new(&field, step).unwrap();
            // Worst-case gradient within [0..=low_bound] is [0, low, low, 0] / [0, low, 0, low].
            let lo = sampler.low_bound;
            for pat in [[lo; 4], [0, lo, lo, 0], [lo, 0, 0, lo], [lo, lo, 0, 0]] {
                for fx in [0, 1, 127, 128, 255] {
                    for fy in [0, 1, 127, 128, 255] {
                        assert_eq!(
                            sampler.coverage(pat, fx, fy),
                            0,
                            "low_bound={lo} failed on {pat:?} spread={spread} step={step:?}"
                        );
                    }
                }
            }
            let hi = sampler.high_bound;
            for pat in [
                [hi; 4],
                [255, hi, hi, 255],
                [hi, 255, 255, hi],
                [hi, hi, 255, 255],
            ] {
                for fx in [0, 1, 127, 128, 255] {
                    for fy in [0, 1, 127, 128, 255] {
                        assert_eq!(
                            sampler.coverage(pat, fx, fy),
                            256,
                            "high_bound={hi} failed on {pat:?} spread={spread} step={step:?}"
                        );
                    }
                }
            }
        }
    }

    // Verify SdfGlyphCache produces identical RGB565 output under fast_blend_565 + clipping
    // with zero allocations after cache creation.
    let samples = [
        0, 20, 80, 128, 200, 255, 190, 40, 10, 60, 140, 220, 255, 255, 160, 20, 0, 90, 210, 255,
        255, 230, 110, 0, 0, 40, 130, 190, 220, 170, 50, 0,
    ];
    let reg = mirx::image::Region::new(0, 0, 8, 4).unwrap();
    let sid = crate::render::font::FontSurfaceId::new(42);
    let origin = Point::new(Fixed::from_ratio(9, 4), Fixed::from_ratio(11, 4));
    let texel = Fixed::from_ratio(5, 2);
    let clip = (3, 3, 21, 13);
    let color = Color::rgb(52, 82, 255);
    for opacity in [64u8, 172, 255] {
        let mut ref_buf = vec![0x77u8; 24 * 16 * 2];
        let mut cache_buf = ref_buf.clone();
        {
            let tex = Texture::new(&mut ref_buf, 24, 16, ColorFormat::RGB565).unwrap();
            let mut r = crate::render::sw::SwRasterizer::AFFINE
                .with_quality(crate::render::SwQuality::CRISP)
                .renderer(tex);
            r.blit_scaled_sdf(
                sid, &samples, 8, reg, 8, 4, origin, texel, clip, &color, opacity,
            );
        }
        {
            let mut scratch = crate::render::backends::sw::SwScratch::new();
            scratch.configure_sdf_cache(4096);
            let tex = Texture::new(&mut cache_buf, 24, 16, ColorFormat::RGB565).unwrap();
            let mut r = crate::render::sw::SwRasterizer::AFFINE
                .with_quality(crate::render::SwQuality::CRISP)
                .with_scratch(tex, &mut scratch);
            let allocs = crate::test_support::tracked_allocations(|| {
                // Miss + rasterize
                r.blit_scaled_sdf(
                    sid, &samples, 8, reg, 8, 4, origin, texel, clip, &color, opacity,
                );
                // Re-seed buffer and hit cache
                r.target.pixels_mut().unwrap().bytes_mut().fill(0x77);
                r.blit_scaled_sdf(
                    sid, &samples, 8, reg, 8, 4, origin, texel, clip, &color, opacity,
                );
            });
            assert_eq!(allocs, 0);
        }
        assert_eq!(
            cache_buf, ref_buf,
            "cached RGB565 mismatch for opacity={opacity}"
        );
    }
}
