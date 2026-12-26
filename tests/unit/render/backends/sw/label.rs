use super::*;
use crate::render::backends::sw::SwRenderer;
use crate::render::font::{
    FontFaceId, FontMetrics, FontProvider, FontSurfaceId, GlyphId, GlyphSurface, RasterGlyph,
};
use crate::render::texture::{AlphaMode, ColorFormat, Texture};
use crate::types::Viewport;
use alloc::rc::Rc;
use alloc::vec;
use core::cell::Cell;

fn pixel_alpha(buf: &[u8], stride: usize, x: usize, y: usize) -> u8 {
    buf[(y * stride + x) * 4 + 3]
}

#[test]
fn raster_inverse_keeps_precision_after_large_translation() {
    let transform = Transform {
        m00: Fixed::from_ratio(4, 5),
        m01: Fixed::from_ratio(-3, 5),
        tx: Fixed::from_ratio(2_801, 4),
        m10: Fixed::from_ratio(3, 5),
        m11: Fixed::from_ratio(4, 5),
        ty: Fixed::from_ratio(2_003, 4),
    };
    let local = Point {
        x: Fixed::from_ratio(35, 2),
        y: Fixed::from_ratio(37, 4),
    };
    let screen = transform.apply_point(local);
    let inverse = RasterInverse::new(&transform).unwrap();
    let (actual_x, actual_y) = inverse.apply(Fixed64::from(screen.x), Fixed64::from(screen.y));
    let tolerance = Fixed64::from_ratio(1, 32);

    assert!((actual_x - Fixed64::from(local.x)).abs() <= tolerance);
    assert!((actual_y - Fixed64::from(local.y)).abs() <= tolerance);
}

#[test]
fn glyph_run_uses_layout_origins_instead_of_remeasuring_text() {
    use textflow::bidi::BaseDirection;
    use textflow::shaping::Typeface;

    use crate::render::font::FontTypeface;
    use crate::text::layout::{TextLayoutCache, TextLayoutRequest};

    let font = Font::default();
    let face = FontTypeface::new(&font, font.size);
    let faces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame_with_owner_filter(|_| true);
    let handle = cache
        .layout(
            TextLayoutRequest {
                text: "AB",
                max_width: i32::MAX,
                width: None,
                max_lines: usize::MAX,
                line_height: 8 * 256,
                baseline: 7 * 256,
                direction: BaseDirection::LeftToRight,
                wrap: textflow::layout::WrapMode::NoWrap,
                alignment: textflow::layout::Alignment::Start,
                overflow: textflow::layout::Overflow::Clip,
                spacing: textflow::layout::TextSpacing::default(),
                tab_stops: textflow::TabStops::None,
                features: &[],
                line_widths: None,
                shaping: crate::ui::widgets::ShapingPolicy::Auto,
                language: None,
                needs_carets: false,
            },
            &faces,
        )
        .unwrap();
    let mut glyphs = cache.get(handle).unwrap().glyphs().to_vec();
    glyphs[1].origin.x += 5 * 256;
    let clip = Rect::new(0, 0, 24, 8);
    let color = Color::rgba(255, 255, 255, 255);

    let mut actual = vec![0u8; 24 * 8 * 4];
    let texture =
        Texture::new(&mut actual, 24, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    SwRenderer::new(texture).draw_glyph_run_inner(&Point::ZERO, &glyphs, &font, &clip, &color, 255);

    let mut expected = vec![0u8; 24 * 8 * 4];
    let texture =
        Texture::new(&mut expected, 24, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(texture);
    let a = [textflow::shaping::PositionedGlyph::new(
        font.map_char('A').unwrap(),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    renderer.draw_glyph_run_inner(&Point::ZERO, &a, &font, &clip, &color, 255);
    let b = [textflow::shaping::PositionedGlyph::new(
        font.map_char('B').unwrap(),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    renderer.draw_glyph_run_inner(
        &Point {
            x: Fixed::from_int(13),
            y: Fixed::ZERO,
        },
        &b,
        &font,
        &clip,
        &color,
        255,
    );

    assert_eq!(actual, expected);
}

#[test]
fn scaled_glyphs_keep_their_fractional_layout_spacing() {
    // The builtin face has an 8 px strike; drawing it at 12 px scales
    // every texel by 1.5, and the second copy sits 10.5 px along.
    let font = Font::default().with_size(12).unwrap();
    let glyph = font.map_char('I').unwrap();
    let glyphs = [
        textflow::shaping::PositionedGlyph::new(glyph, textflow::shaping::FlowPoint { x: 0, y: 0 }),
        textflow::shaping::PositionedGlyph::new(
            glyph,
            textflow::shaping::FlowPoint {
                x: 10 * 256 + 128,
                y: 0,
            },
        ),
    ];
    let (width, height) = (32usize, 16usize);
    for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
        let mut pixels = vec![0u8; width * height * 4];
        let mut texture = Texture::new(
            &mut pixels,
            width as u16,
            height as u16,
            ColorFormat::RGBA8888,
        )
        .expect("valid pixel storage");
        texture.alpha_mode = mode;
        SwRenderer::new(texture).draw_glyph_run_inner(
            &Point::ZERO,
            &glyphs,
            &font,
            &Rect::new(0, 0, width as i32, height as i32),
            &Color::rgba(255, 255, 255, 255),
            255,
        );
        let centroid = |from: usize, to: usize| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for y in 0..height {
                for x in from..to {
                    // Opaque targets store alpha 255 for every touched pixel, even at
                    // a fractional edge. White on black records coverage in red.
                    let alpha = f64::from(match mode {
                        AlphaMode::Blend => pixel_alpha(&pixels, width, x, y),
                        AlphaMode::Opaque => pixels[(y * width + x) * 4],
                    });
                    sum += (x as f64 + 0.5) * alpha;
                    weight += alpha;
                }
            }
            assert!(weight > 0.0, "glyph painted");
            sum / weight
        };
        // The first I spans columns 1..=10 and the next starts at 12.
        // Split at the blank column so neither glyph loses its serifs.
        let split = 11;
        assert!((0..height).all(|y| pixels[(y * width + split) * 4] == 0));
        let spacing = centroid(split, width) - centroid(0, split);
        assert!(
            (spacing - 10.5).abs() < 0.15,
            "copies {spacing} px apart, laid out 10.5 px apart"
        );
    }
}

#[test]
fn affine_glyph_run_renders_inside_its_transformed_quad() {
    let font = Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        font.map_char('A').unwrap(),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    let transform = Transform::translate(Fixed::from_int(12), Fixed::from_int(1))
        .compose(&Transform::rotate_deg(Fixed::from_int(90)));
    let mut buf = vec![0u8; 16 * 16 * 4];
    let texture =
        Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(texture);

    renderer.draw_glyph_run_transformed_inner(TransformedRun {
        pos: &Point::ZERO,
        glyphs: &glyphs,
        font: &font,
        transform: &transform,
        clip: Rect::new(0, 0, 16, 16),
        color: &Color::rgba(255, 255, 255, 255),
        opacity: 255,
    });

    let painted: alloc::vec::Vec<_> = buf
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(index, pixel)| (pixel[0] != 0).then_some((index % 16, index / 16)))
        .collect();
    assert!(!painted.is_empty());
    assert!(
        painted
            .iter()
            .all(|&(x, y)| (4..12).contains(&x) && (1..9).contains(&y))
    );
}

#[test]
fn posed_glyph_run_uses_each_glyph_tangent() {
    let font = Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        font.map_char('A').unwrap(),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    let frames = [textflow::placement::GlyphFrame {
        local_origin: textflow::shaping::FlowPoint {
            x: 12 << 8,
            y: 1 << 8,
        },
        unit_tangent: textflow::shaping::FlowPoint { x: 0, y: 1 << 8 },
    }];
    let mut buf = vec![0u8; 16 * 16 * 4];
    let texture =
        Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(texture);

    renderer.draw_posed_glyph_run_inner(PosedRun {
        pos: &Point::ZERO,
        glyphs: &glyphs,
        frames: &frames,
        font: &font,
        transform: &Transform::IDENTITY,
        clip: Rect::new(0, 0, 16, 16),
        color: &Color::rgba(255, 255, 255, 255),
        opacity: 255,
    });

    let painted: alloc::vec::Vec<_> = buf
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(index, pixel)| (pixel[0] != 0).then_some((index % 16, index / 16)))
        .collect();
    assert!(!painted.is_empty());
    assert!(
        painted
            .iter()
            .all(|&(x, y)| (11..16).contains(&x) && (1..9).contains(&y))
    );
}

#[test]
fn posed_native_atlas_bitmap_uses_the_coverage_path() {
    let font = Font::from_provider("atlas-bitmap", 8, Rc::new(AtlasBitmapProvider));
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        GlyphId::new(1),
        textflow::shaping::FlowPoint { x: 0, y: 0 },
    )];
    let frames = [textflow::placement::GlyphFrame {
        local_origin: textflow::shaping::FlowPoint {
            x: 2 << 8,
            y: 2 << 8,
        },
        unit_tangent: textflow::shaping::FlowPoint { x: 1 << 8, y: 0 },
    }];
    let mut buf = vec![0u8; 8 * 8 * 4];
    let texture = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(texture);

    renderer.draw_posed_glyph_run_inner(PosedRun {
        pos: &Point::ZERO,
        glyphs: &glyphs,
        frames: &frames,
        font: &font,
        transform: &Transform::IDENTITY,
        clip: Rect::new(0, 0, 8, 8),
        color: &Color::rgba(255, 255, 255, 255),
        opacity: 255,
    });

    assert_eq!(pixel_alpha(&buf, 8, 2, 2), 255);
    assert_eq!(pixel_alpha(&buf, 8, 1, 2), 0);
}

#[test]
fn coverage_full_value_is_opaque_and_zero_is_blank() {
    let coverage = [0xF0_u8];
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_coverage_glyph(&coverage, 4, 2, 1, 0, 0, (0, 0, 4, 4), &color, 255);

    assert_eq!(pixel_alpha(&buf, 4, 0, 0), 255, "0xF -> opaque");
    assert_eq!(pixel_alpha(&buf, 4, 1, 0), 0, "0x0 -> blank");
}

#[test]
fn coverage_mid_value_scales_to_alpha() {
    let coverage = [0x80_u8];
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_coverage_glyph(&coverage, 4, 1, 1, 0, 0, (0, 0, 4, 4), &color, 255);

    let r = buf[0];
    assert!((130..=140).contains(&r), "0x8/0xF * 255 ≈ 136, got {r}");
}

#[test]
fn coverage_respects_clip_bounds() {
    let coverage = [0xFF_u8, 0xFF];
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_coverage_glyph(&coverage, 4, 4, 1, 0, 0, (0, 0, 2, 4), &color, 255);

    assert_eq!(pixel_alpha(&buf, 4, 0, 0), 255);
    assert_eq!(pixel_alpha(&buf, 4, 1, 0), 255);
    assert_eq!(pixel_alpha(&buf, 4, 2, 0), 0, "clipped at x=2");
}

#[test]
fn coverage_rows_use_minimum_byte_stride() {
    let coverage = [0xF0_u8, 0xF0, 0x0F, 0x00];
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_coverage_glyph(&coverage, 4, 3, 2, 0, 0, (0, 0, 4, 4), &color, 255);

    assert_eq!(pixel_alpha(&buf, 4, 0, 0), 255);
    assert_eq!(pixel_alpha(&buf, 4, 1, 0), 0);
    assert_eq!(pixel_alpha(&buf, 4, 2, 0), 255);
    assert_eq!(pixel_alpha(&buf, 4, 0, 1), 0);
    assert_eq!(pixel_alpha(&buf, 4, 1, 1), 255);
    assert_eq!(pixel_alpha(&buf, 4, 2, 1), 0);
}

#[test]
fn exact_binary_coverage_matches_scalar_sampling_with_atlas_clipping_and_masks() {
    let packed = [0xff, 0xff, 0x16, 0xa0, 0x09, 0x60, 0xff, 0xff];
    let region = mirx::image::Region::new(3, 1, 9, 2).unwrap();
    let field = ScalarField::new(&packed, 2, region, 1).unwrap();
    let mut expanded = [0u8; 18];
    for y in 0..2 {
        for x in 0..9 {
            expanded[(y * 9 + x) as usize] = field.alpha(x, y);
        }
    }
    for opacity in [0, 1, 127, 254, 255] {
        for offset in [-3, 0, 2] {
            for masked in [false, true] {
                let render = |samples: &[u8], stride, region, bits| {
                    let mut pixels = vec![37; 8 * 4 * 4];
                    let texture = Texture::new(&mut pixels, 8, 4, ColorFormat::RGBA8888).unwrap();
                    let mut renderer = SwRenderer::new(texture);
                    if masked {
                        renderer
                            .scratch
                            .clip_mut()
                            .clip_stack
                            .push(super::super::ClipMask {
                                alpha: (0..32).map(|index| (index * 7) as u8).collect(),
                            });
                    }
                    renderer.blit_coverage_region(
                        samples,
                        stride,
                        region,
                        bits,
                        offset,
                        1,
                        9,
                        2,
                        (1, 0, 7, 4),
                        &Color::rgba(21, 154, 239, 255),
                        opacity,
                    );
                    drop(renderer);
                    pixels
                };
                assert_eq!(
                    render(&packed, 2, region, 1),
                    render(
                        &expanded,
                        9,
                        mirx::image::Region::new(0, 0, 9, 2).unwrap(),
                        8
                    ),
                    "opacity={opacity}, offset={offset}, masked={masked}",
                );
            }
        }
    }
}

#[test]
fn coverage_resamples_to_the_physical_extent() {
    let coverage = [0x80_u8];
    let region = mirx::image::Region::new(0, 0, 1, 1).unwrap();
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let color = Color::rgba(255, 255, 255, 255);

    backend.blit_coverage_region(
        &coverage,
        1,
        region,
        1,
        0,
        0,
        2,
        3,
        (0, 0, 4, 4),
        &color,
        255,
    );

    for y in 0..3 {
        for x in 0..2 {
            assert_eq!(pixel_alpha(&buf, 4, x, y), 255);
        }
    }
    assert_eq!(pixel_alpha(&buf, 4, 2, 0), 0);
    assert_eq!(pixel_alpha(&buf, 4, 0, 3), 0);
}

#[test]
fn coverage_scaling_interpolates_between_texels() {
    let coverage = [0_u8, 255];
    let region = mirx::image::Region::new(0, 0, 2, 1).unwrap();
    let mut buf = vec![0u8; 4 * 4];
    let tex = Texture::new(&mut buf, 4, 1, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    backend.blit_coverage_region(
        &coverage,
        2,
        region,
        8,
        0,
        0,
        4,
        1,
        (0, 0, 4, 1),
        &Color::rgba(255, 255, 255, 255),
        255,
    );

    assert_eq!(buf[0], 0);
    assert!((60..=65).contains(&buf[4]));
    assert!((190..=192).contains(&buf[8]));
    assert_eq!(buf[12], 255);
}

struct AtlasBitmapProvider;

impl FontProvider for AtlasBitmapProvider {
    fn face_id(&self) -> FontFaceId {
        FontFaceId::new(4)
    }

    fn map_char(&self, _ch: char) -> Option<GlyphId> {
        Some(GlyphId::new(1))
    }

    fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        Some(Fixed::ONE)
    }

    fn raster(
        &self,
        _glyph: GlyphId,
        _layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        Some(RasterGlyph {
            surface: GlyphSurface::new(
                &[0x0f],
                2,
                1,
                1,
                mirx::image::SampleLayout::A4,
                mirx::types::ByteAlignment::ONE,
                FontSurfaceId::new(4),
            )
            .unwrap(),
            region: Some(mirx::image::Region::new(1, 0, 1, 1).unwrap()),
            representation: mirx::font::FontRepresentation::coverage(4, 8, 1).unwrap(),
            offset_x: Fixed::ZERO,
            offset_y: Fixed::ZERO,
        })
    }

    fn metrics(&self, _ppem: u16) -> FontMetrics {
        FontMetrics {
            ascender: Fixed::ZERO,
            descender: Fixed::ZERO,
            line_height: Fixed::from_int(8),
        }
    }
}

struct RecordingProvider {
    glyph_size: Rc<Cell<u16>>,
    metric_size: Rc<Cell<u16>>,
}

impl FontProvider for RecordingProvider {
    fn face_id(&self) -> FontFaceId {
        FontFaceId::new(2)
    }

    fn map_char(&self, _ch: char) -> Option<GlyphId> {
        Some(GlyphId::new(1))
    }

    fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        Some(Fixed::from_int(4))
    }

    fn raster(
        &self,
        _glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        self.glyph_size.set(output_ppem);
        assert_eq!(layout_ppem, 16);
        Some(RasterGlyph {
            surface: GlyphSurface::new(
                &[],
                0,
                0,
                0,
                mirx::image::SampleLayout::A1,
                mirx::types::ByteAlignment::ONE,
                FontSurfaceId::new(2),
            )
            .unwrap(),
            region: None,
            representation: mirx::font::FontRepresentation::coverage(1, 16, 0).unwrap(),
            offset_x: Fixed::from_ratio(-1, 2),
            offset_y: Fixed::from_ratio(1, 4),
        })
    }

    fn metrics(&self, requested_size: u16) -> FontMetrics {
        self.metric_size.set(requested_size);
        FontMetrics {
            ascender: Fixed::from_int(12),
            descender: Fixed::from_int(-4),
            line_height: Fixed::from_int(16),
        }
    }
}

#[test]
fn viewport_scale_changes_only_output_representation_selection() {
    let glyph_size = Rc::new(Cell::new(0));
    let metric_size = Rc::new(Cell::new(0));
    let provider = RecordingProvider {
        glyph_size: glyph_size.clone(),
        metric_size: metric_size.clone(),
    };
    let font = Font::from_provider("recording", 16, Rc::new(provider));
    let mut buf = vec![0u8; 64 * 64 * 4];
    let tex = Texture::new(&mut buf, 64, 64, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    backend.viewport = Viewport::new(64, 64, Fixed::from_int(2));

    let glyphs = [textflow::shaping::PositionedGlyph::new(
        GlyphId::new(1),
        textflow::shaping::FlowPoint { x: 0, y: 9 << 8 },
    )];
    backend.draw_glyph_run_inner(
        &Point::ZERO,
        &glyphs,
        &font,
        &Rect::new(0, 0, 32, 32),
        &Color::rgba(255, 255, 255, 255),
        255,
    );

    assert_eq!(metric_size.get(), 16);
    assert_eq!(glyph_size.get(), 32);
    assert!(buf.iter().all(|byte| *byte == 0));
}

struct SizedRasterProvider;

impl FontProvider for SizedRasterProvider {
    fn face_id(&self) -> FontFaceId {
        FontFaceId::new(3)
    }

    fn map_char(&self, _ch: char) -> Option<GlyphId> {
        Some(GlyphId::new(1))
    }

    fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        Some(Fixed::from_int(4))
    }

    fn raster(
        &self,
        _glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        assert_eq!(layout_ppem, 8);
        assert_eq!(output_ppem, 8);
        Some(RasterGlyph {
            surface: GlyphSurface::new(
                &[0x80],
                1,
                1,
                1,
                mirx::image::SampleLayout::A1,
                mirx::types::ByteAlignment::ONE,
                FontSurfaceId::new(3),
            )
            .unwrap(),
            region: Some(mirx::image::Region::new(0, 0, 1, 1).unwrap()),
            representation: mirx::font::FontRepresentation::coverage(1, 16, 0).unwrap(),
            offset_x: Fixed::ZERO,
            offset_y: Fixed::ZERO,
        })
    }

    fn metrics(&self, requested_size: u16) -> FontMetrics {
        assert_eq!(requested_size, 8);
        FontMetrics {
            ascender: Fixed::ZERO,
            descender: Fixed::ZERO,
            line_height: Fixed::from_int(8),
        }
    }
}

#[test]
fn target_size_advance_is_not_scaled_by_the_raster_representation() {
    let font = Font::from_provider("sized-raster", 8, Rc::new(SizedRasterProvider));
    let mut buf = vec![0u8; 12 * 2 * 4];
    let tex = Texture::new(&mut buf, 12, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let glyphs = [
        textflow::shaping::PositionedGlyph::new(
            GlyphId::new(1),
            textflow::shaping::FlowPoint { x: 0, y: 0 },
        ),
        textflow::shaping::PositionedGlyph::new(
            GlyphId::new(1),
            textflow::shaping::FlowPoint { x: 4 << 8, y: 0 },
        ),
    ];
    backend.draw_glyph_run_inner(
        &Point::ZERO,
        &glyphs,
        &font,
        &Rect::new(0, 0, 12, 2),
        &Color::rgba(255, 255, 255, 255),
        255,
    );

    assert_eq!(pixel_alpha(&buf, 12, 0, 0), 255);
    assert_eq!(pixel_alpha(&buf, 12, 4, 0), 255);
    assert_eq!(pixel_alpha(&buf, 12, 2, 0), 0);
}

const ROW: usize = 96;
const ROWS: usize = 12;

fn magnify(
    field: ScalarField<'_>,
    origin: Point,
    size: Fixed,
    bounds: (i32, i32, i32, i32),
    opacity: u8,
    masked: bool,
) -> [u8; ROW * ROWS] {
    let mut pixels = [0; ROW * ROWS * 4];
    for p in pixels.chunks_exact_mut(4) {
        p[3] = 255;
    }
    let target = Texture::new(&mut pixels, ROW as u16, ROWS as u16, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(target);
    if masked {
        renderer
            .scratch
            .clip_mut()
            .clip_stack
            .push(super::super::ClipMask {
                alpha: (0..ROW * ROWS).map(|index| (index * 7) as u8).collect(),
            });
    }
    let allocations = crate::test_support::tracked_allocations(|| {
        renderer.blit_scaled_coverage(
            field,
            origin,
            size,
            bounds,
            &Color::rgb(255, 255, 255),
            opacity,
        )
    });
    assert_eq!(allocations, 0);
    drop(renderer);
    core::array::from_fn(|i| pixels[i * 4])
}

#[test]
fn enlarged_binary_dot_keeps_square_corners_and_fractional_coverage() {
    let dot =
        ScalarField::new(&[0x80], 1, mirx::image::Region::new(0, 0, 1, 1).unwrap(), 1).unwrap();
    let full = (0, 0, ROW as i32, ROWS as i32);
    let p = Point {
        x: Fixed::from_ratio(5, 2),
        y: Fixed::from_ratio(3, 2),
    };
    let a = magnify(dot, p, Fixed::from_int(4), full, 255, false);
    assert_eq!(&a[ROW + 1..ROW + 8], &[0, 64, 128, 128, 128, 64, 0]);
    assert_eq!(
        &a[2 * ROW + 1..2 * ROW + 8],
        &[0, 128, 255, 255, 255, 128, 0]
    );
    assert_eq!(&a[5 * ROW..6 * ROW], &a[ROW..2 * ROW]);
    assert!(a[..ROW].iter().chain(&a[6 * ROW..]).all(|&v| v == 0));
    let p = Point {
        x: Fixed::from_ratio(7, 4),
        y: Fixed::from_ratio(7, 4),
    };
    let a = magnify(dot, p, Fixed::from_ratio(5, 4), full, 255, false);
    assert_eq!(a[ROW + 1], 64);
    assert_eq!(a[2 * ROW + 2], 255);
}

#[test]
fn enlarged_binary_diagonal_stays_connected_and_moves_continuously() {
    let data = [0x80, 0x40];
    let field =
        ScalarField::new(&data, 1, mirx::image::Region::new(0, 0, 2, 2).unwrap(), 1).unwrap();
    let mut last = None::<[u8; ROW * ROWS]>;
    for dx in 0..=256 {
        let p = Point {
            x: Fixed::from_bits(dx),
            y: Fixed::ZERO,
        };
        let a = magnify(field, p, Fixed::from_int(4), (0, 0, 10, 10), 255, false);
        assert_eq!(a[4 * ROW + 4], 255);
        assert_eq!(a[7], 0);
        assert_eq!(a[7 * ROW], 0);
        if let Some(previous) = last {
            assert!(
                a.iter()
                    .zip(previous)
                    .all(|(now, old)| now.abs_diff(old) <= 2),
                "offset {dx}"
            );
        }
        last = Some(a);
    }
}

#[test]
fn enlarged_binary_atlas_keeps_its_neighbors_outside_the_clip() {
    // This glyph shares both edge bytes with solid neighbors. A crop starts
    // inside a scan block and also skips the first few source rows.
    let mut packed = [0xff; 8 * 7];
    let mut separate = [0; 6 * 5];
    for y in 0..5 {
        for x in 0..47 {
            if (x + 2 * y) % 7 < 3 {
                separate[y * 6 + x / 8] |= 0x80 >> (x % 8);
            } else {
                packed[(y + 1) * 8 + (x + 5) / 8] &= !(0x80 >> ((x + 5) % 8));
            }
        }
    }
    let field = ScalarField::new(
        &packed,
        8,
        mirx::image::Region::new(5, 1, 47, 5).unwrap(),
        1,
    )
    .unwrap();
    let reference = ScalarField::new(
        &separate,
        6,
        mirx::image::Region::new(0, 0, 47, 5).unwrap(),
        1,
    )
    .unwrap();
    for raw_size in [275, 383, 384, 385, 512, 701] {
        let size = Fixed::from_bits(raw_size);
        let origin = Point {
            x: Fixed::from_ratio(-5, 4),
            y: Fixed::from_ratio(-1, 2),
        };
        let full = (0, 0, ROW as i32, ROWS as i32);
        let clip = (17, 4, 88, 11);
        for (opacity, mask) in [(0, false), (173, true), (255, false)] {
            let expected = magnify(reference, origin, size, full, opacity, mask);
            assert_eq!(magnify(field, origin, size, full, opacity, mask), expected);
            let cropped = magnify(field, origin, size, clip, opacity, mask);
            for (i, &value) in cropped.iter().enumerate() {
                let visible = (17..88).contains(&(i % ROW)) && (4..11).contains(&(i / ROW));
                assert_eq!(
                    value,
                    if visible { expected[i] } else { 0 },
                    "sample={i} scale={raw_size}"
                );
            }
        }
    }
}

#[test]
fn enlarged_gray_stem_filters_both_outer_rows_and_keeps_faint_ink() {
    let region = mirx::image::Region::new(1, 1, 3, 1).unwrap();
    let stem = |value, bounds| {
        let mut data = [255; 15];
        data[6..9].fill(value);
        let field = ScalarField::new(&data, 5, region, 8).unwrap();
        magnify(
            field,
            Point::new(2, 2),
            Fixed::from_int(4),
            bounds,
            255,
            false,
        )
    };
    let full = (0, 0, 16, 8);
    let column = |a: &[u8; ROW * ROWS]| core::array::from_fn::<_, 8, _>(|i| a[i * ROW + 8]);
    assert_eq!(column(&stem(255, full)), [0, 22, 154, 255, 255, 154, 22, 0]);
    assert_eq!(
        column(&stem(255, (4, 2, 12, 6))),
        [0, 0, 154, 255, 255, 154, 0, 0]
    );
    // Linear coverage for the faint stroke. The outermost pixels are
    // one eighth of the source value, including the half-texel apron.
    assert_eq!(column(&stem(32, full)), [4, 12, 20, 28, 28, 20, 12, 4]);
    assert!(stem(0, full).iter().all(|&v| v == 0));
}

#[test]
fn enlarged_gray_atlas_uses_the_same_contrast_for_partial_redraws() {
    let pixels = [255, 0, 32, 0, 197, 31, 40, 0, 0, 255, 27, 0, 131, 84, 0];
    let field =
        ScalarField::new(&pixels, 5, mirx::image::Region::new(0, 0, 5, 3).unwrap(), 8).unwrap();
    let full = (0, 0, ROW as i32, ROWS as i32);
    let origin = Point {
        x: Fixed::from_ratio(-1, 2),
        y: Fixed::from_ratio(3, 4),
    };
    for size in [257, 355, 512, 757, 1024].map(Fixed::from_bits) {
        let all = magnify(field, origin, size, full, 197, true);
        for x in 0..19 {
            let column = magnify(field, origin, size, (x, 0, x + 1, ROWS as i32), 197, true);
            for i in 0..all.len() {
                assert_eq!(
                    column[i],
                    if i % ROW == x as usize { all[i] } else { 0 },
                    "scale {size:?}, x={x}, sample={i}"
                );
            }
        }
    }
}

#[test]
fn binary_glyph_fast_paths_match_scalar_across_formats_edges_and_opacities() {
    use crate::render::texture::{ColorFormat, Texture};

    // Exercises Square (horiz/vert/corner-unturned), Corner (solid & hollow),
    // and Diagonal (ascending & descending) cells in one compact 1-bit bitmap.
    let bitmap: [u8; 8] = [
        0b1110_0100,
        0b1010_1010,
        0b1111_0100,
        0b0101_1010,
        0b1010_1110,
        0b1100_0010,
        0b0011_1100,
        0b1001_0010,
    ];
    let field =
        ScalarField::new(&bitmap, 1, mirx::image::Region::new(0, 0, 8, 8).unwrap(), 1).unwrap();
    let w = 48u16;
    let h = 48u16;
    let clip = (0, 0, i32::from(w), i32::from(h));
    let bg = Color::rgb(25, 31, 43);
    // Deliberately use `color.a < 255` to verify `RGBA8888` solid spans match
    // scalar `blend_pixel_int` (writing alpha = 255) instead of leaking `color.a`.
    let fg = Color::rgba(220, 145, 73, 173);

    for format in [
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
        ColorFormat::RGBA8888,
    ] {
        let bpp = format.bytes_per_pixel();
        for texel_bits in [288, 320, 384, 512, 768, 1280] {
            let texel = Fixed::from_bits(texel_bits);
            for (ox, oy) in [(0, 0), (64, 128), (128, 64), (192, 192)] {
                let origin = Point {
                    x: Fixed::from_bits((2 << 8) + ox),
                    y: Fixed::from_bits((2 << 8) + oy),
                };
                for opacity in [173u8, 255] {
                    let mut fast_buf = alloc::vec![0u8; usize::from(w) * usize::from(h) * bpp];
                    let mut ref_buf = alloc::vec![0u8; usize::from(w) * usize::from(h) * bpp];
                    let fill_bg = |buf: &mut [u8]| {
                        let mut tex = Texture::new(buf, w, h, format).unwrap();
                        let mut pixels = tex.pixels_mut().unwrap();
                        for y in 0..i32::from(h) {
                            for x in 0..i32::from(w) {
                                pixels.set_pixel(x, y, &bg);
                            }
                        }
                    };
                    fill_bg(&mut fast_buf);
                    fill_bg(&mut ref_buf);

                    {
                        let target = Texture::new(&mut fast_buf, w, h, format).unwrap();
                        let mut renderer = SwRenderer::new(target);
                        let allocs = crate::test_support::tracked_allocations(|| {
                            renderer.magnify_bitmap(&field, origin, texel, clip, &fg, opacity);
                        });
                        assert_eq!(allocs, 0);
                    }
                    {
                        // Pushing an all-255 clip mask routes every pixel through the
                        // scalar `blend_pixel_int` fallback path for exact comparison.
                        let target = Texture::new(&mut ref_buf, w, h, format).unwrap();
                        let mut renderer = SwRenderer::new(target);
                        renderer
                            .scratch
                            .clip_mut()
                            .clip_stack
                            .push(super::super::ClipMask {
                                alpha: alloc::vec![255u8; usize::from(w) * usize::from(h)],
                            });
                        renderer.magnify_bitmap(&field, origin, texel, clip, &fg, opacity);
                    }

                    assert_eq!(
                        fast_buf, ref_buf,
                        "mismatch format={format:?} texel_bits={texel_bits} origin=({ox},{oy}) opa={opacity}"
                    );
                }
            }
        }
    }
}

#[test]
fn blit_coverage_region_clamps_out_of_bounds_clip_without_panic() {
    let packed_1 = [0xaa_u8, 0x55, 0xcc, 0x33, 0xf0, 0x0f, 0x99, 0x66];
    let packed_4 = [
        0x1f_u8, 0xe2, 0x80, 0x4c, 0xf7, 0x3a, 0x5d, 0x91, 0x0e, 0xb6, 0x72, 0xc4, 0xaf, 0x61,
        0xd8, 0x25,
    ];
    let packed_8: [u8; 32] = core::array::from_fn(|i| ((i * 37 + 19) & 0xff) as u8);
    let color = Color::rgba(210, 95, 45, 255);

    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        let bpp_bytes = format.bytes_per_pixel();
        for (samples, stride, bits) in [
            (&packed_1[..], 2u32, 1u8),
            (&packed_4[..], 4u32, 4u8),
            (&packed_8[..], 8u32, 8u8),
        ] {
            let region = mirx::image::Region::new(0, 0, 8, 4).unwrap();
            let mut full = vec![0x24u8; 16 * 12 * bpp_bytes];
            {
                let tex = Texture::new(&mut full, 16, 12, format).unwrap();
                let mut renderer = SwRenderer::new(tex);
                renderer.blit_coverage_region(
                    samples,
                    stride,
                    region,
                    bits,
                    4,
                    3,
                    8,
                    4,
                    (0, 0, 16, 12),
                    &color,
                    221,
                );
            }

            // Simulate a band at global origin (6, 4) of size 5x4 receiving raw
            // translated clip bounds (-6, -4, 10, 8) that extend outside 0..5 x 0..4.
            let (ox, oy, bw, bh) = (6i32, 4i32, 5u16, 4u16);
            let mut band = vec![0x24u8; usize::from(bw) * usize::from(bh) * bpp_bytes];
            {
                let tex = Texture::new(&mut band, bw, bh, format).unwrap();
                let mut renderer = SwRenderer::new(tex);
                renderer.blit_coverage_region(
                    samples,
                    stride,
                    region,
                    bits,
                    4 - ox,
                    3 - oy,
                    8,
                    4,
                    (-ox, -oy, 16 - ox, 12 - oy),
                    &color,
                    221,
                );
            }

            for ly in 0..usize::from(bh) {
                let full_row = ((oy as usize + ly) * 16 + ox as usize) * bpp_bytes;
                let band_row = ly * usize::from(bw) * bpp_bytes;
                let row_len = usize::from(bw) * bpp_bytes;
                assert_eq!(
                    &band[band_row..band_row + row_len],
                    &full[full_row..full_row + row_len],
                    "format={format:?} bits={bits} ly={ly}"
                );
            }
        }
    }
}

#[test]
fn transformed_glyph_matches_full_frame_across_horizontal_and_vertical_band_splits() {
    let coverage_data: [u8; 64] = core::array::from_fn(|i| ((i * 53 + 17) & 0xff) as u8);
    let sdf_data: [u8; 64] = core::array::from_fn(|i| {
        let x = (i % 8) as i32 - 3;
        let y = (i / 8) as i32 - 3;
        let d2 = x * x + y * y;
        (220 - d2 * 14).clamp(0, 255) as u8
    });
    let region = mirx::image::Region::new(0, 0, 8, 8).unwrap();
    let coverage_field = ScalarField::new(&coverage_data, 8, region, 8).unwrap();
    let sdf_field = SignedDistanceField::new(&sdf_data, 8, region, 8, 2).unwrap();

    let (fw, fh) = (28u16, 24u16);
    let logical_rect = Rect::new(0, 0, 8, 8);
    let transform = Transform::translate(Fixed::from_ratio(29, 2), Fixed::from_ratio(11, 2))
        .compose(&Transform::rotate_deg(Fixed::from_int(37)))
        .compose(&Transform::scale(
            Fixed::from_ratio(5, 3),
            Fixed::from_ratio(7, 5),
        ));
    let inverse = RasterInverse::new(&transform).unwrap();
    let clip = Rect::new(0, 0, i32::from(fw), i32::from(fh));
    let color = Color::rgba(235, 180, 60, 255);

    for (kind, use_sdf) in [("coverage", false), ("sdf", true)] {
        let mut full = vec![0x18u8; usize::from(fw) * usize::from(fh) * 4];
        {
            let tex = Texture::new(&mut full, fw, fh, ColorFormat::RGBA8888).unwrap();
            let mut renderer = SwRenderer::new(tex);
            if use_sdf {
                renderer.blit_transformed_sdf_field(
                    sdf_field,
                    logical_rect,
                    &transform,
                    &inverse,
                    clip,
                    &color,
                    213,
                );
            } else {
                renderer.blit_transformed_coverage(
                    coverage_field,
                    logical_rect,
                    &transform,
                    &inverse,
                    clip,
                    &color,
                    213,
                );
            }
        }

        // Partition into narrow horizontal & vertical chunks (ox > 0, oy > 0).
        let mut stitched = vec![0x18u8; usize::from(fw) * usize::from(fh) * 4];
        let mut y = 0u16;
        while y < fh {
            let bh = 5u16.min(fh - y);
            let mut x = 0u16;
            while x < fw {
                let bw = 3u16.min(fw - x);
                let mut band = vec![0x18u8; usize::from(bw) * usize::from(bh) * 4];
                {
                    let tex = Texture::new(&mut band, bw, bh, ColorFormat::RGBA8888).unwrap();
                    let mut renderer = SwRenderer::new(tex).with_target_origin((x, y));
                    renderer.viewport = Viewport::new(fw, fh, Fixed::ONE);
                    if use_sdf {
                        renderer.blit_transformed_sdf_field(
                            sdf_field,
                            logical_rect,
                            &transform,
                            &inverse,
                            clip,
                            &color,
                            213,
                        );
                    } else {
                        renderer.blit_transformed_coverage(
                            coverage_field,
                            logical_rect,
                            &transform,
                            &inverse,
                            clip,
                            &color,
                            213,
                        );
                    }
                }
                for ly in 0..usize::from(bh) {
                    let dst_off = ((usize::from(y) + ly) * usize::from(fw) + usize::from(x)) * 4;
                    let src_off = ly * usize::from(bw) * 4;
                    stitched[dst_off..dst_off + usize::from(bw) * 4]
                        .copy_from_slice(&band[src_off..src_off + usize::from(bw) * 4]);
                }
                x += bw;
            }
            y += bh;
        }
        assert_eq!(stitched, full, "transformed glyph band mismatch: {kind}");
    }
}

#[test]
fn sw_renderer_draws_post_glyph_underline_undercurl_strikethrough_and_dim() {
    use crate::render::font::FontTypeface;
    use crate::render::{DrawCommand, DrawRequest, GlyphStyle, Renderer, UnderlineStyle};
    use crate::text::layout::{TextLayoutCache, TextLayoutRequest};
    use textflow::bidi::BaseDirection;
    use textflow::shaping::Typeface;

    let font = Font::default();
    let face = FontTypeface::new(&font, font.size);
    let faces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame_with_owner_filter(|_| true);
    let handle = cache
        .layout(
            TextLayoutRequest {
                text: "ABCD",
                max_width: i32::MAX,
                width: None,
                max_lines: usize::MAX,
                line_height: 12 * 256,
                baseline: 9 * 256,
                direction: BaseDirection::LeftToRight,
                wrap: textflow::layout::WrapMode::NoWrap,
                alignment: textflow::layout::Alignment::Start,
                overflow: textflow::layout::Overflow::Clip,
                spacing: textflow::layout::TextSpacing::default(),
                tab_stops: textflow::TabStops::None,
                shaping: crate::ui::widgets::ShapingPolicy::Auto,
                language: None,
                features: &[],
                line_widths: None,
                needs_carets: false,
            },
            &faces,
        )
        .unwrap();
    let glyphs = cache.get(handle).unwrap().glyphs().to_vec();
    let clip = Rect::new(0, 0, 40, 16);
    let render_with = |style: GlyphStyle| {
        let mut buf = alloc::vec![0u8; 40 * 16 * 4];
        let tex = Texture::new(&mut buf, 40, 16, ColorFormat::RGBA8888).unwrap();
        let mut sw = SwRenderer::new(tex);
        let cmd = DrawCommand::GlyphRun {
            pos: Point::new(2, 2),
            transform: Transform::IDENTITY,
            glyphs: &glyphs,
            font: &font,
            color: Color::rgb(255, 255, 255),
            style,
            opa: 255,
        };
        sw.draw_request(&DrawRequest::new(&cmd, clip)).unwrap();
        sw.flush().unwrap();
        buf
    };

    let plain = render_with(GlyphStyle::PLAIN);
    let underlined = render_with(GlyphStyle::PLAIN.underline(UnderlineStyle::Single));
    let curled = render_with(GlyphStyle::PLAIN.undercurl(Color::rgb(255, 0, 0)));
    let struck = render_with(GlyphStyle::STRIKETHROUGH);
    let dimmed = render_with(GlyphStyle::DIM);

    assert_ne!(plain, underlined);
    assert_ne!(plain, curled);
    assert_ne!(plain, struck);
    assert_ne!(plain, dimmed);
    // Red undercurl emitted red-tinted pixels (r > g and r > b with non-zero alpha).
    let has_red = curled
        .chunks_exact(4)
        .any(|px| px[0] > px[1] && px[0] > px[2] && px[3] > 0);
    assert!(has_red, "expected red undercurl pixels");
}
