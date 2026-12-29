//! Pure-Rust client-side `.ttf` / `.otf` -> canonical `ChunkType::FONT` `.mirx` baker.
//!
//! Uses `ab_glyph` (pure Rust, zero C deps, works identically on host and `wasm32-unknown-unknown`)
//! to rasterize an anti-aliased A8 glyph atlas packed into a canonical `mirx::font::Font` container.

use std::collections::BTreeSet;

use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont as _, point};
use mirx::document::EncodeOptions;
use mirx::font::{
    CmapEntry, Font, FontAdvanceSource, FontAsset, FontFace, FontRepresentation, GlyphId, GlyphMap,
    GlyphSurfaceAsset, RasterMetrics, RawGlyphs, RepresentationAsset,
};
use mirx::image::{AtlasMap, Region, SampleLayout};
use mirx::reader::PayloadLimits;
use mirx::types::Fixed;

const MAX_TTF_BYTES: usize = 8 * 1024 * 1024;
const MAX_GLYPHS: usize = 1024;
const MAX_ATLAS_DIM: u32 = 1024;
const GLYPH_PAD: u32 = 1;

/// Default printable ASCII subset when no custom charset is supplied.
pub const DEFAULT_ASCII_CHARSET: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";

#[inline]
fn mirx_fixed(v: f32) -> Fixed {
    Fixed::from(mirui::types::Fixed::from_f32(v.clamp(-32_000.0, 32_000.0)))
}

struct RasterizedGlyph {
    width: u32,
    height: u32,
    offset_x: Fixed,
    offset_y: Fixed,
    pixels: Vec<u8>,
}

/// Bake a `.ttf` or `.otf` font file at `px_size` for `charset` into a canonical
/// `ChunkType::FONT` `.mirx` container.
pub fn encode_ttf_font_mirx(
    font_bytes: &[u8],
    px_size: u16,
    charset: &str,
) -> Result<Vec<u8>, String> {
    if font_bytes.is_empty() || font_bytes.len() > MAX_TTF_BYTES {
        return Err(format!(
            "font size {} B out of bounds (1..={} B)",
            font_bytes.len(),
            MAX_TTF_BYTES
        ));
    }
    if !(6..=96).contains(&px_size) {
        return Err(format!("font px_size {px_size} out of bounds (6..=96)"));
    }

    let font = FontRef::try_from_slice(font_bytes)
        .map_err(|err| format!("invalid TTF/OTF font: {err}"))?;
    let upem_f = font.units_per_em().unwrap_or(1000.0);
    let units_per_em = upem_f.round().clamp(16.0, 16_384.0) as u16;
    let scale_px = PxScale::from(f32::from(px_size));
    let scaled = font.as_scaled(scale_px);

    let ascent_u = scaled.ascent() * f32::from(units_per_em) / f32::from(px_size);
    let descent_u = scaled.descent() * f32::from(units_per_em) / f32::from(px_size);
    let line_gap_u = scaled.line_gap() * f32::from(units_per_em) / f32::from(px_size);

    let raw_chars = if charset.trim().is_empty() {
        DEFAULT_ASCII_CHARSET
    } else {
        charset
    };
    let mut unique_chars: BTreeSet<char> = BTreeSet::new();
    unique_chars.insert(' ');
    for ch in raw_chars.chars() {
        if !matches!(ch, '\r' | '\n' | '\0') {
            unique_chars.insert(ch);
            if unique_chars.len() >= MAX_GLYPHS - 1 {
                break;
            }
        }
    }

    let glyph_count = (unique_chars.len() + 1) as u16;
    let mut cmap = Vec::with_capacity(unique_chars.len());
    let mut advances = Vec::with_capacity(usize::from(glyph_count));
    let mut rasters: Vec<RasterizedGlyph> = Vec::with_capacity(usize::from(glyph_count));

    // Glyph 0 = `.notdef`
    let notdef_adv =
        scaled.h_advance(ab_glyph::GlyphId(0)) * f32::from(units_per_em) / f32::from(px_size);
    advances.push(mirx_fixed(notdef_adv.max(0.0)));
    rasters.push(RasterizedGlyph {
        width: 0,
        height: 0,
        offset_x: Fixed::ZERO,
        offset_y: Fixed::ZERO,
        pixels: Vec::new(),
    });

    for (idx, ch) in unique_chars.into_iter().enumerate() {
        let local_gid = GlyphId::new((idx + 1) as u16);
        cmap.push(CmapEntry::new(ch, local_gid));

        let src_gid = font.glyph_id(ch);
        let adv_units = scaled.h_advance(src_gid) * f32::from(units_per_em) / f32::from(px_size);
        advances.push(mirx_fixed(adv_units.max(0.0)));

        let positioned = src_gid.with_scale_and_position(scale_px, point(0.0, 0.0));
        if let Some(outlined) = font.outline_glyph(positioned) {
            let bounds = outlined.px_bounds();
            let w = bounds.width().ceil().max(0.0) as u32;
            let h = bounds.height().ceil().max(0.0) as u32;
            let max_glyph_dim = MAX_ATLAS_DIM.saturating_sub(2 * GLYPH_PAD).min(256);
            if w > 0 && h > 0 && w <= max_glyph_dim && h <= max_glyph_dim {
                let mut pixels = vec![0u8; (w * h) as usize];
                outlined.draw(|x, y, cov| {
                    if x < w && y < h {
                        pixels[(y * w + x) as usize] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                });
                rasters.push(RasterizedGlyph {
                    width: w,
                    height: h,
                    offset_x: mirx_fixed(bounds.min.x),
                    // mirui bearing_y is positive UP from baseline; ab_glyph y is DOWN from baseline.
                    offset_y: mirx_fixed(-bounds.min.y),
                    pixels,
                });
            } else {
                rasters.push(RasterizedGlyph {
                    width: 0,
                    height: 0,
                    offset_x: Fixed::ZERO,
                    offset_y: Fixed::ZERO,
                    pixels: Vec::new(),
                });
            }
        } else {
            rasters.push(RasterizedGlyph {
                width: 0,
                height: 0,
                offset_x: Fixed::ZERO,
                offset_y: Fixed::ZERO,
                pixels: Vec::new(),
            });
        }
    }

    // Shelf-pack glyphs into an A8 atlas guaranteed wide enough for every rasterized glyph + padding.
    let max_glyph_w = rasters.iter().map(|g| g.width).max().unwrap_or(0);
    let min_atlas_w = max_glyph_w
        .saturating_add(2 * GLYPH_PAD)
        .next_power_of_two()
        .clamp(256, MAX_ATLAS_DIM);
    let base_atlas_w: u32 = if glyph_count > 160 || px_size >= 36 {
        512
    } else {
        256
    };
    let atlas_w: u32 = base_atlas_w.max(min_atlas_w);
    let mut cur_x = GLYPH_PAD;
    let mut cur_y = GLYPH_PAD;
    let mut row_h = 0u32;
    let mut placements: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(rasters.len());

    for g in &rasters {
        if g.width == 0 || g.height == 0 {
            placements.push((0, 0, 0, 0));
            continue;
        }
        if cur_x + g.width + GLYPH_PAD > atlas_w {
            cur_x = GLYPH_PAD;
            cur_y = cur_y.saturating_add(row_h + GLYPH_PAD);
            row_h = 0;
        }
        let x = cur_x;
        let y = cur_y;
        cur_x = cur_x.saturating_add(g.width + GLYPH_PAD);
        row_h = row_h.max(g.height);
        placements.push((x, y, g.width, g.height));
    }

    let atlas_h = (cur_y.saturating_add(row_h + GLYPH_PAD)).max(4);
    let atlas_h = (atlas_h + 3) & !3;
    if atlas_h > MAX_ATLAS_DIM {
        return Err(format!(
            "baked font atlas {atlas_w}x{atlas_h} exceeds {MAX_ATLAS_DIM}px limit — reduce font size or charset"
        ));
    }

    let mut atlas_bytes = vec![0u8; (atlas_w * atlas_h) as usize];
    let mut regions = Vec::with_capacity(rasters.len());
    let mut raster_metrics = Vec::with_capacity(rasters.len());

    for (g, &(x, y, w, h)) in rasters.iter().zip(&placements) {
        let region = Region::new(x, y, w, h)
            .map_err(|err| format!("invalid glyph atlas region: {err:?}"))?;
        regions.push(region);
        raster_metrics.push(RasterMetrics::new(g.offset_x, g.offset_y));
        if w > 0 && h > 0 {
            for row in 0..h {
                let src_start = (row * w) as usize;
                let dst_start = ((y + row) * atlas_w + x) as usize;
                atlas_bytes[dst_start..dst_start + w as usize]
                    .copy_from_slice(&g.pixels[src_start..src_start + w as usize]);
            }
        }
    }

    let atlas = AtlasMap::new(atlas_w, atlas_h, &regions)
        .map_err(|err| format!("invalid font atlas map: {err:?}"))?;
    let map = GlyphMap::atlas(atlas);
    let raw_glyphs = RawGlyphs::builder(map, SampleLayout::A8)
        .build(&atlas_bytes)
        .map_err(|err| format!("build raw font glyphs failed: {err:?}"))?;

    let face = FontFace::new(
        units_per_em,
        GlyphId::NOTDEF,
        glyph_count,
        mirx_fixed(ascent_u.max(1.0)),
        mirx_fixed(descent_u.min(0.0)),
        mirx_fixed(line_gap_u.max(0.0)),
    )
    .map_err(|err| format!("invalid font face metrics: {err:?}"))?;

    let repr = RepresentationAsset::new(
        FontRepresentation::coverage(8, px_size, atlas_bytes.len() as u32)
            .map_err(|err| format!("invalid font representation: {err:?}"))?,
        0,
    )
    .with_atlas_map(0);

    let reprs = [repr];
    let surfaces = [GlyphSurfaceAsset::raw(raw_glyphs)];
    let atlas_maps = [atlas];
    let asset = FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
        .with_rasters(&reprs, &raster_metrics, &surfaces)
        .with_atlas_maps(&atlas_maps);

    let limits = PayloadLimits::HOST;
    let owned_font = Font::from_asset(asset, &limits)
        .map_err(|err| format!("build MIRX font failed: {err:?}"))?;

    let mut doc = mirx::Document::new_with_limits(&limits);
    let id = doc
        .push_font(&owned_font)
        .map_err(|err| format!("push FONT chunk failed: {err:?}"))?;
    doc.set_primary(id)
        .map_err(|err| format!("set primary FONT failed: {err:?}"))?;
    doc.encode(&EncodeOptions::default())
        .map_err(|err| format!("encode FONT .mirx failed: {err:?}"))
}
