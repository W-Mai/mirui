use super::*;
use crate::core::cache::HasSize;
use crate::render::backends::sw::SwRenderer;
use crate::render::canvas::Canvas;
use crate::render::font::Font;
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Color, Point, Rect};

const fn make_ascii_table(entries: &[(u8, StaticBitmapGlyph)]) -> [StaticBitmapGlyph; 95] {
    let mut table = [StaticBitmapGlyph::MISSING; 95];
    let mut i = 0;
    while i < entries.len() {
        let (byte, glyph) = entries[i];
        table[(byte - StaticBitmapFont::ASCII_FIRST) as usize] = glyph;
        i += 1;
    }
    table
}

// 1-bit bitmap data:
// - 'I' (offset 0, 2x4, stride 1): 0xC0, 0x40, 0x40, 0xC0
// - '°' (offset 4, 2x2, stride 1): 0xC0, 0xC0
// - notdef (offset 6, 3x3, stride 1): 0xE0, 0xA0, 0xE0
static A1_BITMAP: [u8; 9] = [0xC0, 0x40, 0x40, 0xC0, 0xC0, 0xC0, 0xE0, 0xA0, 0xE0];

static A1_ASCII: [StaticBitmapGlyph; 95] = make_ascii_table(&[
    (b' ', StaticBitmapGlyph::blank(4)),
    (b'I', StaticBitmapGlyph::new(0, 2, 4, 1, 4, 5)),
]);

static A1_SPARSE: [StaticSparseGlyph; 2] = [
    StaticSparseGlyph::new('°', StaticBitmapGlyph::new(4, 2, 2, 0, 4, 3)),
    StaticSparseGlyph::new('µ', StaticBitmapGlyph::new(0, 2, 4, 0, 4, 6)),
];

static A1_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "mono-a1",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A1,
    &A1_BITMAP,
    &A1_ASCII,
)
.with_sparse(&A1_SPARSE)
.with_notdef(StaticBitmapGlyph::new(6, 3, 3, 0, 3, 4));

// 4-bit bitmap data:
// - 'A' (offset 0, 3x2, stride 2): row 0 = [0xF8, 0x10], row 1 = [0x04, 0xF0]
//   pixels: (0,0)=15->255, (1,0)=8->136, (2,0)=1->17; (0,1)=0->0, (1,1)=4->68, (2,1)=15->255
static A4_BITMAP: [u8; 4] = [0xF8, 0x10, 0x04, 0xF0];

static A4_ASCII: [StaticBitmapGlyph; 95] =
    make_ascii_table(&[(b'A', StaticBitmapGlyph::new(0, 3, 2, 0, 2, 4))]);

static A4_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "ui-a4",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A4,
    &A4_BITMAP,
    &A4_ASCII,
);

// Sparse-only font (empty ASCII slice, digits stored in sparse table).
static SPARSE_ONLY_BITMAP: [u8; 2] = [0x80, 0x80];
static SPARSE_ONLY_TABLE: [StaticSparseGlyph; 2] = [
    StaticSparseGlyph::new('0', StaticBitmapGlyph::new(0, 1, 2, 0, 2, 3)),
    StaticSparseGlyph::new('±', StaticBitmapGlyph::new(0, 1, 2, 0, 2, 4)),
];
static SPARSE_ONLY_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "sparse-only",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A1,
    &SPARSE_ONLY_BITMAP,
    &[],
)
.with_sparse(&SPARSE_ONLY_TABLE);

const CONST_STATIC_FONT: Font = Font::from_static_bitmap(&A1_FONT);

fn pixel_alpha(buf: &[u8], width: usize, x: usize, y: usize) -> u8 {
    buf[(y * width + x) * 4 + 3]
}

#[test]
fn static_bitmap_font_is_zero_heap_end_to_end() {
    let allocs = crate::test_support::tracked_allocations(|| {
        let font = Font::from_static_bitmap(&A1_FONT);
        assert_eq!(font.family.as_ref(), "mono-a1");
        assert_eq!(font.size, 8);
        assert_eq!(font.provider().memory_bytes(), 0);
        assert!(!font.provider().has_kerning());
        assert!(!font.supports_complex_shaping());
        assert_eq!(font.cache_size(), core::mem::size_of::<Font>());

        let cloned = font.clone();
        let doubled = font.with_size(16).unwrap();
        assert_eq!(font.storage_identity(), cloned.storage_identity());
        assert_eq!(font.storage_identity(), doubled.storage_identity());

        for ch in [' ', 'I', '°', 'µ'] {
            let gid = font.map_char(ch).unwrap();
            assert!(font.glyph_advance(gid, 8).is_some());
            assert!(font.raster(gid, 8).is_some());
            assert!(doubled.glyph(ch, 16).is_some());
        }
        assert!(font.map_char('Z').is_none());
        assert!(font.glyph('Z', 8).is_some());
        let _ = font.metrics(8);
    });
    assert_eq!(allocs, 0);
    assert_eq!(CONST_STATIC_FONT.family.as_ref(), "mono-a1");
    assert_eq!(CONST_STATIC_FONT.size, 8);
}

#[test]
fn a1_ascii_blank_sparse_and_sw_raster_match_expected_pixels() {
    let font = Font::from_static_bitmap(&A1_FONT);

    let space_id = font.map_char(' ').unwrap();
    let space_raster = font.raster(space_id, 8).unwrap();
    assert!(space_raster.region.is_none());
    assert_eq!(font.glyph_advance(space_id, 8), Some(Fixed::from_int(4)));

    let glyph_id = font.map_char('I').unwrap();
    let raster = font.raster(glyph_id, 8).unwrap();
    assert_eq!(
        raster.surface.sample_layout(),
        ::mirx::image::SampleLayout::A1
    );
    assert_eq!(raster.surface.stride(), 1);
    assert_eq!(raster.region.unwrap().width(), 2);
    assert_eq!(raster.region.unwrap().height(), 4);
    assert_eq!(raster.offset_x, Fixed::from_int(1));
    assert_eq!(raster.offset_y, Fixed::from_int(4));

    // Render 'I' at baseline y = 6 (ascender = 6, pos.y = 0 -> top = 6 - 4 = 2, left = 1).
    let (w, h) = (8usize, 8usize);
    let mut buf = alloc::vec![0u8; w * h * 4];
    let tex = Texture::new(&mut buf, w as u16, h as u16, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(tex);
    let run = [textflow::shaping::PositionedGlyph::new(
        glyph_id,
        textflow::shaping::FlowPoint::default(),
    )];
    renderer.draw_glyph_run(
        &Point::ZERO,
        &run,
        &font,
        &Rect::new(0, 0, w as i32, h as i32),
        &Color::rgba(255, 255, 255, 255),
        255,
    );

    // Row 0 of 'I' (0xC0 -> 1,1) at y=2, x=1..=2
    assert_eq!(pixel_alpha(&buf, w, 1, 2), 255);
    assert_eq!(pixel_alpha(&buf, w, 2, 2), 255);
    // Row 1 of 'I' (0x40 -> 0,1) at y=3, x=1..=2
    assert_eq!(pixel_alpha(&buf, w, 1, 3), 0);
    assert_eq!(pixel_alpha(&buf, w, 2, 3), 255);
    // Row 3 of 'I' (0xC0 -> 1,1) at y=5, x=1..=2
    assert_eq!(pixel_alpha(&buf, w, 1, 5), 255);
    assert_eq!(pixel_alpha(&buf, w, 2, 5), 255);
}

#[test]
fn a4_raster_unpacks_exact_nibble_gradations_in_sw_renderer() {
    let font = Font::from_static_bitmap(&A4_FONT);
    let gid = font.map_char('A').unwrap();
    let raster = font.raster(gid, 8).unwrap();
    assert_eq!(
        raster.surface.sample_layout(),
        ::mirx::image::SampleLayout::A4
    );
    assert_eq!(raster.surface.stride(), 2);

    let (w, h) = (8usize, 8usize);
    let mut buf = alloc::vec![0u8; w * h * 4];
    let mut tex = Texture::new(&mut buf, w as u16, h as u16, ColorFormat::RGBA8888).unwrap();
    tex.alpha_mode = crate::render::texture::AlphaMode::Blend;
    let mut renderer = SwRenderer::new(tex);
    let run = [textflow::shaping::PositionedGlyph::new(
        gid,
        textflow::shaping::FlowPoint::default(),
    )];
    renderer.draw_glyph_run(
        &Point::ZERO,
        &run,
        &font,
        &Rect::new(0, 0, w as i32, h as i32),
        &Color::rgba(255, 255, 255, 255),
        255,
    );

    // ascender = 6, bearing_y = 2 -> top = 4
    assert_eq!(pixel_alpha(&buf, w, 0, 4), 255);
    assert_eq!(pixel_alpha(&buf, w, 1, 4), 136);
    assert_eq!(pixel_alpha(&buf, w, 2, 4), 17);
    assert_eq!(pixel_alpha(&buf, w, 0, 5), 0);
    assert_eq!(pixel_alpha(&buf, w, 1, 5), 68);
    assert_eq!(pixel_alpha(&buf, w, 2, 5), 255);
}

#[test]
fn sparse_binary_search_and_missing_notdef_fallback() {
    let font = Font::from_static_bitmap(&A1_FONT);
    let deg = font.map_char('°').unwrap();
    let micro = font.map_char('µ').unwrap();
    assert_ne!(deg, micro);
    assert_eq!(font.glyph_advance(deg, 8), Some(Fixed::from_int(3)));
    assert_eq!(font.glyph_advance(micro, 8), Some(Fixed::from_int(6)));

    // Missing ASCII and missing non-ASCII fall back to notdef (GlyphId(0)) on Font::glyph.
    assert!(font.map_char('X').is_none());
    assert!(font.map_char('日').is_none());
    assert_eq!(font.provider().notdef_glyph(), Some(GlyphId::new(0)));
    let fallback = font.glyph('日', 8).unwrap();
    assert_eq!(fallback.advance, Fixed::from_int(4));

    // Font without notdef returns None for missing glyphs.
    let no_notdef = Font::from_static_bitmap(&A4_FONT);
    assert_eq!(no_notdef.provider().notdef_glyph(), None);
    assert!(no_notdef.glyph('日', 8).is_none());

    // Sparse-only font with empty ASCII slice maps both ASCII and non-ASCII via sparse table.
    let sparse_only = Font::from_static_bitmap(&SPARSE_ONLY_FONT);
    assert!(sparse_only.map_char('0').is_some());
    assert!(sparse_only.map_char('±').is_some());
    assert!(sparse_only.map_char('1').is_none());
}

#[test]
fn with_size_scales_metrics_advance_and_bearings() {
    let font = Font::from_static_bitmap(&A1_FONT);
    assert!(font.with_size(0).is_none());

    let doubled = font.with_size(16).unwrap();
    assert_eq!(doubled.size, 16);
    assert_eq!(doubled.storage_identity(), font.storage_identity());

    let m = doubled.metrics(16);
    assert_eq!(m.ascender, Fixed::from_int(12));
    assert_eq!(m.descender, Fixed::from_int(-4));
    assert_eq!(m.line_height, Fixed::from_int(16));

    let gid = doubled.map_char('I').unwrap();
    assert_eq!(doubled.glyph_advance(gid, 16), Some(Fixed::from_int(10)));
    let r = doubled.raster(gid, 16).unwrap();
    assert_eq!(r.offset_x, Fixed::from_int(2));
    assert_eq!(r.offset_y, Fixed::from_int(8));
    assert_eq!(r.representation.design_ppem(), 8);
}

#[test]
fn with_pixel_grid_wraps_static_bitmap_font_cleanly() {
    let base = Font::from_static_bitmap(&A1_FONT);
    let grid = base.clone().with_pixel_grid(8);

    assert_ne!(grid.storage_identity(), base.storage_identity());
    assert_eq!(grid.face_id(), base.face_id());
    assert_eq!(grid.provider().memory_bytes(), 0);
    assert!(!grid.provider().has_kerning());
    assert_eq!(grid.ppem_for(Some(10)), 8);
    assert_eq!(grid.ppem_for(Some(13)), 16);

    let gid = grid.map_char('I').unwrap();
    // 10 snaps down to 8, 13 snaps up to 16.
    assert_eq!(grid.glyph_advance(gid, 10), Some(Fixed::from_int(5)));
    assert_eq!(grid.glyph_advance(gid, 13), Some(Fixed::from_int(10)));
    assert_eq!(grid.metrics(13).line_height, Fixed::from_int(16));
    let raster = grid.raster(gid, 13).unwrap();
    assert_eq!(raster.offset_x, Fixed::from_int(2));
    assert_eq!(raster.offset_y, Fixed::from_int(8));
}

#[test]
fn storage_identity_and_static_provider_are_distinct_and_disjoint_from_mirx() {
    let a1 = Font::from_static_bitmap(&A1_FONT);
    let a4 = Font::from_static_bitmap(&A4_FONT);
    assert_eq!(
        a1.storage_identity(),
        (&A1_FONT as *const StaticBitmapFont) as usize
    );
    assert_ne!(a1.storage_identity(), a4.storage_identity());
    assert_ne!(a1.face_id(), a4.face_id());
    assert_eq!(a1.face_id().value() & (1 << 63), 0);
    assert_ne!(a1.face_id(), Font::default().face_id());

    let via_trait = Font::from_static_provider("custom-static", 12, &A1_FONT);
    assert_eq!(via_trait.size, 12);
    assert_eq!(via_trait.storage_identity(), a1.storage_identity());
}

#[test]
fn out_of_bounds_bitmap_offset_returns_none_without_panicking() {
    static BAD_TABLE: [StaticBitmapGlyph; 1] = [StaticBitmapGlyph::new(99, 4, 4, 0, 4, 4)];
    static BAD_FONT: StaticBitmapFont = StaticBitmapFont::new(
        "bad",
        8,
        6,
        -2,
        8,
        StaticBitmapFormat::A1,
        &[0xFF; 2],
        &BAD_TABLE,
    );
    let font = Font::from_static_bitmap(&BAD_FONT);
    let gid = font.map_char(' ').unwrap();
    assert!(font.raster(gid, 8).is_none());
}
