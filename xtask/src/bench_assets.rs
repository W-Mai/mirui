use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use mirui::render::font::FontProvider;
use mirui::render::font::mirx::MirxFontProvider;
use mirx::Document;
use mirx::document::EncodeOptions;
use mirx::font::{
    CmapEntry, Font, FontAdvanceSource, FontAsset, FontFace, FontRepresentation,
    FontRepresentationKind, GlyphId, GlyphMap, GlyphSurfaceAsset, RasterMetrics, RawGlyphs,
    RepresentationAsset,
};
use mirx::image::{
    AtlasMap, ColorDescription, RawImageAsset, Region, SampleLayout, SurfaceDescriptor,
};
use mirx::reader::PayloadLimits;
use mirx::types::Fixed as MirxFixed;

use super::Result;

const CHARSET_REL: &str = "benchmarks/mirui-bench/assets/charset.txt";
const OUT_DIR_REL: &str = "benchmarks/mirui-bench/assets";

struct Charsets {
    ui: Vec<char>,
    sdf: Vec<char>,
    cjk: Vec<char>,
}

fn parse_charsets(text: &str) -> Result<Charsets> {
    let mut section = "";
    let mut ui = BTreeSet::new();
    let mut sdf = BTreeSet::new();
    let mut cjk = BTreeSet::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.trim() {
            "[ui]" => {
                section = "ui";
                continue;
            }
            "[sdf]" => {
                section = "sdf";
                continue;
            }
            "[cjk]" => {
                section = "cjk";
                continue;
            }
            _ => {}
        }
        let target = match section {
            "ui" => &mut ui,
            "sdf" => &mut sdf,
            "cjk" => &mut cjk,
            other => return Err(format!("charset.txt line outside section: `{other}`").into()),
        };
        for ch in line.chars() {
            target.insert(ch);
        }
    }

    ui.insert(' ');
    ui.insert('?');
    sdf.insert(' ');
    sdf.insert('0');
    cjk.insert(' ');

    Ok(Charsets {
        ui: ui.into_iter().collect(),
        sdf: sdf.into_iter().collect(),
        cjk: cjk.into_iter().collect(),
    })
}

fn sample_a8_from_glyph(
    samples: &[u8],
    stride: usize,
    rx: usize,
    ry: usize,
    x: usize,
    y: usize,
    kind: FontRepresentationKind,
) -> u8 {
    let gx = rx + x;
    let gy = ry + y;
    match kind {
        FontRepresentationKind::Coverage { bits: 8 }
        | FontRepresentationKind::SignedDistance { bits: 8, .. } => {
            samples.get(gy * stride + gx).copied().unwrap_or(0)
        }
        FontRepresentationKind::Coverage { bits: 4 } => {
            let byte = samples.get(gy * stride + (gx / 2)).copied().unwrap_or(0);
            let nib = if gx.is_multiple_of(2) {
                byte >> 4
            } else {
                byte & 0x0F
            };
            nib * 17
        }
        FontRepresentationKind::Coverage { bits: 2 } => {
            let byte = samples.get(gy * stride + (gx / 4)).copied().unwrap_or(0);
            let shift = 6 - (gx % 4) * 2;
            ((byte >> shift) & 0x03) * 85
        }
        FontRepresentationKind::Coverage { bits: 1 } => {
            let byte = samples.get(gy * stride + (gx / 8)).copied().unwrap_or(0);
            let bit = 7 - (gx % 8);
            if (byte >> bit) & 1 != 0 { 255 } else { 0 }
        }
        _ => 0,
    }
}

struct SdfRegion<'a> {
    samples: &'a [u8],
    stride: usize,
    rx: usize,
    ry: usize,
    src_w: usize,
    src_h: usize,
    design_ppem: u16,
    spread: u16,
}

fn rasterize_sdf_to_coverage(src: SdfRegion<'_>, target_ppem: u16) -> (Vec<u8>, u32, u32) {
    let SdfRegion {
        samples,
        stride,
        rx,
        ry,
        src_w,
        src_h,
        design_ppem,
        spread,
    } = src;
    let scale = f32::from(target_ppem) / f32::from(design_ppem.max(1));
    let dst_w = ((src_w as f32) * scale).ceil().max(1.0) as usize;
    let dst_h = ((src_h as f32) * scale).ceil().max(1.0) as usize;
    let spread_f = f32::from(spread.max(1));
    let edge_half = (0.55 / (spread_f * scale)).clamp(0.04, 0.35);

    let mut out = vec![0u8; dst_w * dst_h];
    for dy in 0..dst_h {
        let sy = ((dy as f32) + 0.5) / scale - 0.5;
        let y0 = (sy.floor() as isize).clamp(0, src_h.saturating_sub(1) as isize) as usize;
        let y1 = (y0 + 1).min(src_h.saturating_sub(1));
        let fy = (sy - y0 as f32).clamp(0.0, 1.0);
        for dx in 0..dst_w {
            let sx = ((dx as f32) + 0.5) / scale - 0.5;
            let x0 = (sx.floor() as isize).clamp(0, src_w.saturating_sub(1) as isize) as usize;
            let x1 = (x0 + 1).min(src_w.saturating_sub(1));
            let fx = (sx - x0 as f32).clamp(0.0, 1.0);

            let p00 = f32::from(samples[(ry + y0) * stride + (rx + x0)]);
            let p10 = f32::from(samples[(ry + y0) * stride + (rx + x1)]);
            let p01 = f32::from(samples[(ry + y1) * stride + (rx + x0)]);
            let p11 = f32::from(samples[(ry + y1) * stride + (rx + x1)]);
            let top = p00 + (p10 - p00) * fx;
            let bot = p01 + (p11 - p01) * fx;
            let sdf = (top + (bot - top) * fy) / 255.0;
            let t = ((sdf - (0.5 - edge_half)) / (2.0 * edge_half)).clamp(0.0, 1.0);
            let smooth = t * t * (3.0 - 2.0 * t);
            out[dy * dst_w + dx] = (smooth * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    (out, dst_w as u32, dst_h as u32)
}

fn resample_coverage(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    design_ppem: u16,
    target_ppem: u16,
) -> (Vec<u8>, u32, u32) {
    if design_ppem == target_ppem {
        return (src.to_vec(), src_w as u32, src_h as u32);
    }
    let scale = f32::from(target_ppem) / f32::from(design_ppem.max(1));
    let dst_w = ((src_w as f32) * scale).ceil().max(1.0) as usize;
    let dst_h = ((src_h as f32) * scale).ceil().max(1.0) as usize;
    let mut out = vec![0u8; dst_w * dst_h];
    for dy in 0..dst_h {
        let sy = ((dy as f32) + 0.5) / scale - 0.5;
        let y0 = (sy.floor() as isize).clamp(0, src_h.saturating_sub(1) as isize) as usize;
        let y1 = (y0 + 1).min(src_h.saturating_sub(1));
        let fy = (sy - y0 as f32).clamp(0.0, 1.0);
        for dx in 0..dst_w {
            let sx = ((dx as f32) + 0.5) / scale - 0.5;
            let x0 = (sx.floor() as isize).clamp(0, src_w.saturating_sub(1) as isize) as usize;
            let x1 = (x0 + 1).min(src_w.saturating_sub(1));
            let fx = (sx - x0 as f32).clamp(0.0, 1.0);

            let p00 = f32::from(src[y0 * src_w + x0]);
            let p10 = f32::from(src[y0 * src_w + x1]);
            let p01 = f32::from(src[y1 * src_w + x0]);
            let p11 = f32::from(src[y1 * src_w + x1]);
            let top = p00 + (p10 - p00) * fx;
            let bot = p01 + (p11 - p01) * fx;
            out[dy * dst_w + dx] = (top + (bot - top) * fy + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    (out, dst_w as u32, dst_h as u32)
}

fn pack_a4_atlas(
    glyphs: &[(u32, u32, Vec<u8>)],
    max_atlas_w: u32,
) -> (u32, u32, Vec<Region>, Vec<u8>) {
    let atlas_w = ((max_atlas_w + 1) & !1).max(16);
    let mut cursor_x: u32 = 0;
    let mut cursor_y: u32 = 0;
    let mut row_h: u32 = 0;
    let mut placements: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(glyphs.len());

    for &(gw, gh, _) in glyphs {
        if gw == 0 || gh == 0 {
            placements.push((0, 0, 0, 0));
            continue;
        }
        let aligned_w = (gw + 1) & !1;
        if cursor_x + aligned_w > atlas_w {
            cursor_x = 0;
            cursor_y = cursor_y.saturating_add(row_h);
            row_h = 0;
        }
        placements.push((cursor_x, cursor_y, gw, gh));
        cursor_x = cursor_x.saturating_add(aligned_w);
        row_h = row_h.max(gh);
    }
    let atlas_h = cursor_y.saturating_add(row_h).max(1);
    let stride = (atlas_w as usize) / 2;
    let mut bytes = vec![0u8; stride * (atlas_h as usize)];
    let mut regions = Vec::with_capacity(glyphs.len());

    for (index, &(gw, gh, ref alpha)) in glyphs.iter().enumerate() {
        let (px, py, rw, rh) = placements[index];
        if rw == 0 || rh == 0 {
            regions.push(Region::new(0, 0, 0, 0).expect("empty region"));
            continue;
        }
        regions.push(Region::new(px, py, rw, rh).expect("valid glyph region"));
        for y in 0..(gh as usize) {
            for x in 0..(gw as usize) {
                let a = alpha[y * (gw as usize) + x];
                let nib = (u16::from(a) * 15 + 127) / 255;
                let ax = (px as usize) + x;
                let ay = (py as usize) + y;
                let dst = &mut bytes[ay * stride + (ax / 2)];
                if ax.is_multiple_of(2) {
                    *dst = (*dst & 0x0F) | ((nib as u8) << 4);
                } else {
                    *dst = (*dst & 0xF0) | (nib as u8);
                }
            }
        }
    }

    (atlas_w, atlas_h, regions, bytes)
}

fn pack_a8_atlas(
    glyphs: &[(u32, u32, Vec<u8>)],
    max_atlas_w: u32,
) -> (u32, u32, Vec<Region>, Vec<u8>) {
    let atlas_w = max_atlas_w.max(32);
    let mut cursor_x: u32 = 0;
    let mut cursor_y: u32 = 0;
    let mut row_h: u32 = 0;
    let mut placements: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(glyphs.len());

    for &(gw, gh, _) in glyphs {
        if gw == 0 || gh == 0 {
            placements.push((0, 0, 0, 0));
            continue;
        }
        if cursor_x + gw > atlas_w {
            cursor_x = 0;
            cursor_y = cursor_y.saturating_add(row_h);
            row_h = 0;
        }
        placements.push((cursor_x, cursor_y, gw, gh));
        cursor_x = cursor_x.saturating_add(gw);
        row_h = row_h.max(gh);
    }
    let atlas_h = cursor_y.saturating_add(row_h).max(1);
    let stride = atlas_w as usize;
    let mut bytes = vec![0u8; stride * (atlas_h as usize)];
    let mut regions = Vec::with_capacity(glyphs.len());

    for (index, &(gw, gh, ref alpha)) in glyphs.iter().enumerate() {
        let (px, py, rw, rh) = placements[index];
        if rw == 0 || rh == 0 {
            regions.push(Region::new(0, 0, 0, 0).expect("empty sdf region"));
            continue;
        }
        regions.push(Region::new(px, py, rw, rh).expect("valid sdf glyph region"));
        for y in 0..(gh as usize) {
            let src_row = &alpha[y * (gw as usize)..(y + 1) * (gw as usize)];
            let dst_off = ((py as usize) + y) * stride + (px as usize);
            bytes[dst_off..dst_off + (gw as usize)].copy_from_slice(src_row);
        }
    }

    (atlas_w, atlas_h, regions, bytes)
}

fn to_mirx_fixed(v: mirui::types::Fixed) -> MirxFixed {
    let scaled = (v.to_f32() * 256.0).round() as i32;
    MirxFixed::from_ratio(scaled, 256)
}

fn open_provider(path: &Path) -> Result<MirxFontProvider> {
    let bytes: &'static [u8] = Box::leak(fs::read(path)?.into_boxed_slice());
    MirxFontProvider::from_mirx(bytes, &PayloadLimits::HOST)
        .map_err(|e| format!("open font {}: {e}", path.display()).into())
}

fn build_cov4_font(
    sources: &[&MirxFontProvider],
    chars: &[char],
    target_ppem: u16,
    atlas_w_hint: u32,
) -> Result<Vec<u8>> {
    let base_metrics = sources[0].metrics(target_ppem);
    let mut cmap = Vec::with_capacity(chars.len());
    let mut advances = Vec::with_capacity(chars.len());
    let mut metrics = Vec::with_capacity(chars.len());
    let mut bitmaps: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(chars.len());
    let mut missing = Vec::new();

    for (index, &ch) in chars.iter().enumerate() {
        let mut found = None;
        for &src in sources {
            if let Some(gid) = src.map_char(ch) {
                found = Some((src, gid));
                break;
            }
        }
        let Some((src, gid)) = found else {
            missing.push(ch);
            continue;
        };
        let adv = src
            .glyph_advance(gid, target_ppem)
            .unwrap_or(mirui::types::Fixed::from_int(i32::from(target_ppem / 2)));
        cmap.push(CmapEntry::new(ch, GlyphId::new(index as u16)));
        advances.push(to_mirx_fixed(adv));

        if let Some(raster) = src.raster(gid, target_ppem, target_ppem)
            && let Some(region) = raster.region
            && region.width() > 0
            && region.height() > 0
        {
            let rx = region.x() as usize;
            let ry = region.y() as usize;
            let rw = region.width() as usize;
            let rh = region.height() as usize;
            let stride = raster.surface.stride() as usize;
            let samples = raster.surface.samples();
            let kind = raster.representation.kind();
            let design = raster.representation.design_ppem();

            let (alpha, out_w, out_h) = match kind {
                FontRepresentationKind::SignedDistance { bits: 8, spread } => {
                    rasterize_sdf_to_coverage(
                        SdfRegion {
                            samples,
                            stride,
                            rx,
                            ry,
                            src_w: rw,
                            src_h: rh,
                            design_ppem: design,
                            spread,
                        },
                        target_ppem,
                    )
                }
                _ => {
                    let mut raw_a8 = vec![0u8; rw * rh];
                    for y in 0..rh {
                        for x in 0..rw {
                            raw_a8[y * rw + x] =
                                sample_a8_from_glyph(samples, stride, rx, ry, x, y, kind);
                        }
                    }
                    resample_coverage(&raw_a8, rw, rh, design, target_ppem)
                }
            };
            metrics.push(RasterMetrics::new(
                to_mirx_fixed(raster.offset_x),
                to_mirx_fixed(raster.offset_y),
            ));
            bitmaps.push((out_w, out_h, alpha));
        } else {
            metrics.push(RasterMetrics::new(MirxFixed::ZERO, MirxFixed::ZERO));
            bitmaps.push((0, 0, Vec::new()));
        }
    }

    if !missing.is_empty() {
        return Err(format!(
            "missing {} glyphs from source fonts: {:?}",
            missing.len(),
            missing
        )
        .into());
    }

    let (atlas_w, atlas_h, regions, atlas_bytes) = pack_a4_atlas(&bitmaps, atlas_w_hint);
    let atlas = AtlasMap::new(atlas_w, atlas_h, &regions).map_err(|e| format!("atlas: {e:?}"))?;
    let map = GlyphMap::atlas(atlas);
    let raw = RawGlyphs::builder(map, SampleLayout::A4)
        .build(&atlas_bytes)
        .map_err(|e| format!("raw glyphs: {e:?}"))?;
    let surfaces = [GlyphSurfaceAsset::raw(raw)];
    let representations = [RepresentationAsset::new(
        FontRepresentation::coverage(4, target_ppem, atlas_bytes.len() as u32)
            .map_err(|e| format!("rep: {e:?}"))?,
        0,
    )
    .with_atlas_map(0)];
    let maps = [atlas];
    let fallback_idx = chars.iter().position(|&c| c == '?').unwrap_or(0) as u16;
    let line_gap = (base_metrics.line_height - (base_metrics.ascender - base_metrics.descender))
        .max(mirui::types::Fixed::ZERO);
    let face = FontFace::new(
        target_ppem,
        GlyphId::new(fallback_idx),
        chars.len() as u16,
        to_mirx_fixed(base_metrics.ascender),
        to_mirx_fixed(base_metrics.descender),
        to_mirx_fixed(line_gap),
    )
    .map_err(|e| format!("face: {e:?}"))?;

    let font = Font::from_asset(
        FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
            .with_rasters(&representations, &metrics, &surfaces)
            .with_atlas_maps(&maps),
        &PayloadLimits::EMBEDDED,
    )
    .map_err(|e| format!("font asset: {e:?}"))?;

    let mut doc = Document::new();
    let id = doc
        .push_font(&font)
        .map_err(|e| format!("push_font: {e:?}"))?;
    doc.set_primary(id)
        .map_err(|e| format!("set_primary font: {e:?}"))?;
    doc.encode(&EncodeOptions::new())
        .map_err(|e| format!("encode font: {e:?}").into())
}

fn pack_a1_atlas(
    glyphs: &[(u32, u32, Vec<u8>)],
    max_atlas_w: u32,
    threshold: u8,
) -> (u32, u32, Vec<Region>, Vec<u8>) {
    let atlas_w = max_atlas_w.max(32).next_multiple_of(8);
    let mut cursor_x: u32 = 0;
    let mut cursor_y: u32 = 0;
    let mut row_h: u32 = 0;
    let mut placements: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(glyphs.len());

    for &(gw, gh, _) in glyphs {
        if gw == 0 || gh == 0 {
            placements.push((0, 0, 0, 0));
            continue;
        }
        if cursor_x + gw > atlas_w {
            cursor_x = 0;
            cursor_y = cursor_y.saturating_add(row_h);
            row_h = 0;
        }
        placements.push((cursor_x, cursor_y, gw, gh));
        cursor_x = cursor_x.saturating_add(gw);
        row_h = row_h.max(gh);
    }
    let atlas_h = cursor_y.saturating_add(row_h).max(1);
    let stride = (atlas_w as usize).div_ceil(8);
    let mut bytes = vec![0u8; stride * (atlas_h as usize)];
    let mut regions = Vec::with_capacity(glyphs.len());

    for (index, &(gw, gh, ref alpha)) in glyphs.iter().enumerate() {
        let (px, py, rw, rh) = placements[index];
        if rw == 0 || rh == 0 {
            regions.push(Region::new(0, 0, 0, 0).expect("empty a1 region"));
            continue;
        }
        regions.push(Region::new(px, py, rw, rh).expect("valid a1 glyph region"));
        for y in 0..(gh as usize) {
            for x in 0..(gw as usize) {
                if alpha[y * (gw as usize) + x] >= threshold {
                    let ax = (px as usize) + x;
                    let ay = (py as usize) + y;
                    bytes[ay * stride + (ax >> 3)] |= 1u8 << (7 - (ax & 7));
                }
            }
        }
    }

    (atlas_w, atlas_h, regions, bytes)
}

fn build_multi_strike_font(
    sources: &[&MirxFontProvider],
    chars: &[char],
    sizes: &[u16],
    bits: u8,
    atlas_w_hint: u32,
) -> Result<Vec<u8>> {
    let base_ppem = *sizes.last().ok_or("multi-strike sizes must not be empty")?;
    let base_metrics = sources[0].metrics(base_ppem);
    let mut cmap = Vec::with_capacity(chars.len());
    let mut advances = Vec::with_capacity(chars.len());
    let mut resolved: Vec<(&MirxFontProvider, mirui::render::font::GlyphId)> =
        Vec::with_capacity(chars.len());
    let mut missing = Vec::new();

    for (index, &ch) in chars.iter().enumerate() {
        let mut found = None;
        for &src in sources {
            if let Some(gid) = src.map_char(ch) {
                found = Some((src, gid));
                break;
            }
        }
        let Some((src, gid)) = found else {
            missing.push(ch);
            continue;
        };
        let adv = src
            .glyph_advance(gid, base_ppem)
            .unwrap_or(mirui::types::Fixed::from_int(i32::from(base_ppem / 2)));
        cmap.push(CmapEntry::new(ch, GlyphId::new(index as u16)));
        advances.push(to_mirx_fixed(adv));
        resolved.push((src, gid));
    }

    if !missing.is_empty() {
        return Err(format!(
            "missing {} glyphs from source fonts: {:?}",
            missing.len(),
            missing
        )
        .into());
    }

    struct StrikeOwned {
        ppem: u16,
        atlas_w: u32,
        atlas_h: u32,
        regions: Vec<Region>,
        bytes: Vec<u8>,
    }

    let mut all_metrics = Vec::with_capacity(sizes.len() * chars.len());
    let mut strikes_owned: Vec<StrikeOwned> = Vec::with_capacity(sizes.len());

    for &target_ppem in sizes {
        let mut bitmaps: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(chars.len());
        for &(src, gid) in &resolved {
            if let Some(raster) = src.raster(gid, target_ppem, target_ppem)
                && let Some(region) = raster.region
                && region.width() > 0
                && region.height() > 0
            {
                let rx = region.x() as usize;
                let ry = region.y() as usize;
                let rw = region.width() as usize;
                let rh = region.height() as usize;
                let stride = raster.surface.stride() as usize;
                let samples = raster.surface.samples();
                let kind = raster.representation.kind();
                let design = raster.representation.design_ppem();

                let (alpha, out_w, out_h) = match kind {
                    FontRepresentationKind::SignedDistance { bits: 8, spread } => {
                        rasterize_sdf_to_coverage(
                            SdfRegion {
                                samples,
                                stride,
                                rx,
                                ry,
                                src_w: rw,
                                src_h: rh,
                                design_ppem: design,
                                spread,
                            },
                            target_ppem,
                        )
                    }
                    _ => {
                        let mut raw_a8 = vec![0u8; rw * rh];
                        for y in 0..rh {
                            for x in 0..rw {
                                raw_a8[y * rw + x] =
                                    sample_a8_from_glyph(samples, stride, rx, ry, x, y, kind);
                            }
                        }
                        resample_coverage(&raw_a8, rw, rh, design, target_ppem)
                    }
                };
                all_metrics.push(RasterMetrics::new(
                    to_mirx_fixed(raster.offset_x),
                    to_mirx_fixed(raster.offset_y),
                ));
                bitmaps.push((out_w, out_h, alpha));
            } else {
                all_metrics.push(RasterMetrics::new(MirxFixed::ZERO, MirxFixed::ZERO));
                bitmaps.push((0, 0, Vec::new()));
            }
        }
        let (atlas_w, atlas_h, regions, bytes) = if bits == 1 {
            // Crisp 1-bit threshold tuned so thin 8-12px stems remain solid without dropout.
            pack_a1_atlas(&bitmaps, atlas_w_hint, 112)
        } else {
            pack_a4_atlas(&bitmaps, atlas_w_hint)
        };
        strikes_owned.push(StrikeOwned {
            ppem: target_ppem,
            atlas_w,
            atlas_h,
            regions,
            bytes,
        });
    }

    let layout = if bits == 1 {
        SampleLayout::A1
    } else {
        SampleLayout::A4
    };
    let mut maps = Vec::with_capacity(strikes_owned.len());
    let mut surfaces = Vec::with_capacity(strikes_owned.len());
    let mut representations = Vec::with_capacity(strikes_owned.len());
    for (idx, strike) in strikes_owned.iter().enumerate() {
        let atlas = AtlasMap::new(strike.atlas_w, strike.atlas_h, &strike.regions)
            .map_err(|e| format!("multi atlas {}: {e:?}", strike.ppem))?;
        let raw = RawGlyphs::builder(GlyphMap::atlas(atlas), layout)
            .build(&strike.bytes)
            .map_err(|e| format!("multi raw {}: {e:?}", strike.ppem))?;
        maps.push(atlas);
        surfaces.push(GlyphSurfaceAsset::raw(raw));
        representations.push(
            RepresentationAsset::new(
                FontRepresentation::coverage(bits, strike.ppem, strike.bytes.len() as u32)
                    .map_err(|e| format!("multi rep {}: {e:?}", strike.ppem))?,
                idx as u16,
            )
            .with_atlas_map(idx as u32),
        );
    }

    let fallback_idx = chars.iter().position(|&c| c == '?').unwrap_or(0) as u16;
    let line_gap = (base_metrics.line_height - (base_metrics.ascender - base_metrics.descender))
        .max(mirui::types::Fixed::ZERO);
    let face = FontFace::new(
        base_ppem,
        GlyphId::new(fallback_idx),
        chars.len() as u16,
        to_mirx_fixed(base_metrics.ascender),
        to_mirx_fixed(base_metrics.descender),
        to_mirx_fixed(line_gap),
    )
    .map_err(|e| format!("multi face: {e:?}"))?;

    let font = Font::from_asset(
        FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
            .with_rasters(&representations, &all_metrics, &surfaces)
            .with_atlas_maps(&maps),
        &PayloadLimits::EMBEDDED,
    )
    .map_err(|e| format!("multi font asset: {e:?}"))?;

    let mut doc = Document::new();
    let id = doc
        .push_font(&font)
        .map_err(|e| format!("push multi font: {e:?}"))?;
    doc.set_primary(id)
        .map_err(|e| format!("set_primary multi font: {e:?}"))?;
    doc.encode(&EncodeOptions::new())
        .map_err(|e| format!("encode multi font: {e:?}").into())
}

fn build_sdf_font(sources: &[&MirxFontProvider], chars: &[char]) -> Result<Vec<u8>> {
    let base_view = sources[0].view();
    let base_rep = base_view
        .representations()
        .get(0)
        .ok_or("source SDF font has no representation")?
        .representation();
    let design_ppem = base_rep.design_ppem();
    let spread = match base_rep.kind() {
        FontRepresentationKind::SignedDistance { bits: 8, spread } => spread,
        other => return Err(format!("expected 8-bit SDF source, got {other:?}").into()),
    };
    let base_metrics = sources[0].metrics(design_ppem);

    let mut cmap = Vec::with_capacity(chars.len());
    let mut advances = Vec::with_capacity(chars.len());
    let mut metrics = Vec::with_capacity(chars.len());
    let mut bitmaps: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(chars.len());
    let mut missing = Vec::new();

    for (index, &ch) in chars.iter().enumerate() {
        let mut found = None;
        for &src in sources {
            if let Some(gid) = src.map_char(ch) {
                found = Some((src, gid));
                break;
            }
        }
        let Some((src, gid)) = found else {
            missing.push(ch);
            continue;
        };
        let adv = src
            .glyph_advance(gid, design_ppem)
            .unwrap_or(mirui::types::Fixed::from_int(i32::from(design_ppem / 2)));
        cmap.push(CmapEntry::new(ch, GlyphId::new(index as u16)));
        advances.push(to_mirx_fixed(adv));

        if let Some(raster) = src.raster(gid, design_ppem, design_ppem)
            && let Some(region) = raster.region
            && region.width() > 0
            && region.height() > 0
        {
            let rx = region.x() as usize;
            let ry = region.y() as usize;
            let rw = region.width() as usize;
            let rh = region.height() as usize;
            let stride = raster.surface.stride() as usize;
            let samples = raster.surface.samples();
            let mut a = vec![0u8; rw * rh];
            for y in 0..rh {
                let off = (ry + y) * stride + rx;
                a[y * rw..(y + 1) * rw].copy_from_slice(&samples[off..off + rw]);
            }
            metrics.push(RasterMetrics::new(
                to_mirx_fixed(raster.offset_x),
                to_mirx_fixed(raster.offset_y),
            ));
            bitmaps.push((rw as u32, rh as u32, a));
        } else {
            metrics.push(RasterMetrics::new(MirxFixed::ZERO, MirxFixed::ZERO));
            bitmaps.push((0, 0, Vec::new()));
        }
    }

    if !missing.is_empty() {
        return Err(format!("missing {} SDF glyphs: {:?}", missing.len(), missing).into());
    }

    let (atlas_w, atlas_h, regions, atlas_bytes) = pack_a8_atlas(&bitmaps, 256);
    let atlas =
        AtlasMap::new(atlas_w, atlas_h, &regions).map_err(|e| format!("sdf atlas: {e:?}"))?;
    let map = GlyphMap::atlas(atlas);
    let raw = RawGlyphs::builder(map, SampleLayout::A8)
        .build(&atlas_bytes)
        .map_err(|e| format!("sdf raw: {e:?}"))?;
    let surfaces = [GlyphSurfaceAsset::raw(raw)];
    let representations = [RepresentationAsset::new(
        FontRepresentation::signed_distance(
            8,
            spread,
            design_ppem,
            12,
            96,
            atlas_bytes.len() as u32,
        )
        .map_err(|e| format!("sdf rep: {e:?}"))?,
        0,
    )
    .with_atlas_map(0)];
    let maps = [atlas];
    let fallback_idx = chars.iter().position(|&c| c == '0').unwrap_or(0) as u16;
    let line_gap = (base_metrics.line_height - (base_metrics.ascender - base_metrics.descender))
        .max(mirui::types::Fixed::ZERO);
    let face = FontFace::new(
        design_ppem,
        GlyphId::new(fallback_idx),
        chars.len() as u16,
        to_mirx_fixed(base_metrics.ascender),
        to_mirx_fixed(base_metrics.descender),
        to_mirx_fixed(line_gap),
    )
    .map_err(|e| format!("sdf face: {e:?}"))?;

    let font = Font::from_asset(
        FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
            .with_rasters(&representations, &metrics, &surfaces)
            .with_atlas_maps(&maps),
        &PayloadLimits::EMBEDDED,
    )
    .map_err(|e| format!("sdf font: {e:?}"))?;

    let mut doc = Document::new();
    let id = doc
        .push_font(&font)
        .map_err(|e| format!("push_font: {e:?}"))?;
    doc.set_primary(id)
        .map_err(|e| format!("set_primary sdf: {e:?}"))?;
    doc.encode(&EncodeOptions::new())
        .map_err(|e| format!("encode sdf: {e:?}").into())
}

fn encode_raw_image(
    width: u32,
    height: u32,
    layout: SampleLayout,
    pixels: &[u8],
    palette: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let surface = SurfaceDescriptor::new(width, height, layout, ColorDescription::SRGB)
        .map_err(|e| format!("surface desc: {e:?}"))?;
    let planes = [pixels];
    let asset = match palette {
        Some(table) => RawImageAsset::new(surface, &planes).with_color_table(table),
        None => RawImageAsset::new(surface, &planes),
    };
    let view = asset.view().map_err(|e| format!("image view: {e:?}"))?;
    let mut doc = Document::new();
    let id = doc
        .push_image(&view)
        .map_err(|e| format!("push_image: {e:?}"))?;
    doc.set_primary(id)
        .map_err(|e| format!("set_primary image: {e:?}"))?;
    doc.encode(&EncodeOptions::new())
        .map_err(|e| format!("encode image: {e:?}").into())
}

fn pack_rgb565_swapped(r: u8, g: u8, b: u8) -> [u8; 2] {
    let v = (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3);
    v.to_be_bytes()
}

/// 64×64 opaque Orbit-Console telemetry radar tile (`RGB565Swapped` for 1:1 `blit_fast`).
fn build_radar_tile_rgb565() -> Result<Vec<u8>> {
    const W: usize = 64;
    const H: usize = 64;
    let mut pixels = vec![0u8; W * H * 2];
    let cx = 31.5f32;
    let cy = 31.5f32;
    for y in 0..H {
        for x in 0..W {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx);
            let mut r = 22.0f32 + (1.0 - (dist / 46.0).min(1.0)) * 12.0;
            let mut g = 24.0f32 + (1.0 - (dist / 46.0).min(1.0)) * 16.0;
            let mut b = 30.0f32 + (1.0 - (dist / 46.0).min(1.0)) * 26.0;
            if x.is_multiple_of(16) || y.is_multiple_of(16) {
                r += 10.0;
                g += 12.0;
                b += 18.0;
            }
            for ring in [12.0f32, 22.0, 29.0] {
                let d = (dist - ring).abs();
                if d < 1.1 {
                    let k = 1.0 - d / 1.1;
                    r += k * 54.0;
                    g += k * 72.0;
                    b += k * 145.0;
                }
            }
            if dist < 29.0 && angle > -1.1 && angle < -0.15 {
                let sweep = ((angle + 1.1) / 0.95).powf(2.0);
                r += sweep * 30.0;
                g += sweep * 120.0;
                b += sweep * 80.0;
            }
            if x == 0 || y == 0 || x == W - 1 || y == H - 1 {
                r = 58.0;
                g = 64.0;
                b = 80.0;
            }
            let pair = pack_rgb565_swapped(
                r.clamp(0.0, 255.0) as u8,
                g.clamp(0.0, 255.0) as u8,
                b.clamp(0.0, 255.0) as u8,
            );
            let off = (y * W + x) * 2;
            pixels[off] = pair[0];
            pixels[off + 1] = pair[1];
        }
    }
    encode_raw_image(
        W as u32,
        H as u32,
        SampleLayout::RGB565_SWAPPED,
        &pixels,
        None,
    )
}

/// 48×48 anti-aliased orbital core emblem (`RGBA8888` with smooth radial alpha).
fn build_orb_badge_rgba8888() -> Result<Vec<u8>> {
    const W: usize = 48;
    const H: usize = 48;
    let mut pixels = vec![0u8; W * H * 4];
    let cx = 23.5f32;
    let cy = 23.5f32;
    for y in 0..H {
        for x in 0..W {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let outer_a = ((22.0 - dist) / 1.5).clamp(0.0, 1.0);
            let ring = (1.0 - ((dist - 17.0).abs() / 2.2).min(1.0)).max(0.0);
            let core = (1.0 - (dist / 10.5).min(1.0)).powf(1.4);
            let spec = {
                let sdx = dx + 4.5;
                let sdy = dy + 5.0;
                (1.0 - ((sdx * sdx + sdy * sdy).sqrt() / 7.5).min(1.0)).powf(2.0)
            };
            let r = 34.0 + ring * 88.0 + core * 72.0 + spec * 110.0;
            let g = 42.0 + ring * 108.0 + core * 145.0 + spec * 115.0;
            let b = 78.0 + ring * 170.0 + core * 185.0 + spec * 90.0;
            let alpha = (outer_a * (0.28 + ring * 0.72 + core * 0.72)).clamp(0.0, 1.0);
            let off = (y * W + x) * 4;
            pixels[off] = r.clamp(0.0, 255.0) as u8;
            pixels[off + 1] = g.clamp(0.0, 255.0) as u8;
            pixels[off + 2] = b.clamp(0.0, 255.0) as u8;
            pixels[off + 3] = (alpha * 255.0 + 0.5) as u8;
        }
    }
    encode_raw_image(W as u32, H as u32, SampleLayout::RGBA8888, &pixels, None)
}

/// 24×24 chamfered instrument panel bezel (`RGBA8888` for `NineSlice` inset = 7px).
fn build_bezel_9slice_rgba8888() -> Result<Vec<u8>> {
    const W: usize = 24;
    const H: usize = 24;
    let mut pixels = vec![0u8; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let ex = x.min(W - 1 - x);
            let ey = y.min(H - 1 - y);
            let corner_sum = ex + ey;
            let off = (y * W + x) * 4;
            if corner_sum < 3 {
                continue;
            }
            let is_border = ex == 0 || ey == 0 || corner_sum == 3;
            let is_bracket = (ex == 1 || ey == 1) && (ex < 6 && ey < 6) && corner_sum >= 4;
            let (r, g, b, a) = if is_bracket {
                (111u8, 130u8, 255u8, 220u8)
            } else if is_border {
                (68u8, 74u8, 92u8, 240u8)
            } else {
                (28u8, 30u8, 36u8, 215u8)
            };
            pixels[off] = r;
            pixels[off + 1] = g;
            pixels[off + 2] = b;
            pixels[off + 3] = a;
        }
    }
    encode_raw_image(W as u32, H as u32, SampleLayout::RGBA8888, &pixels, None)
}

/// 32×32 `I4` 16-color indexed orbital chevron emblem (tests `Texture::repaletted`).
fn build_emblem_i4() -> Result<Vec<u8>> {
    const W: usize = 32;
    const H: usize = 32;
    const PALETTE: [[u8; 4]; 16] = [
        [0, 0, 0, 0],
        [24, 26, 32, 255],
        [36, 40, 50, 255],
        [52, 58, 74, 255],
        [72, 82, 110, 255],
        [88, 102, 165, 255],
        [102, 120, 220, 255],
        [111, 130, 255, 255],
        [136, 154, 255, 255],
        [168, 184, 255, 255],
        [63, 185, 80, 255],
        [104, 214, 122, 255],
        [240, 168, 72, 255],
        [255, 106, 90, 255],
        [210, 216, 226, 255],
        [244, 246, 250, 255],
    ];
    let mut palette_bytes = [0u8; 64];
    for (i, rgba) in PALETTE.iter().enumerate() {
        palette_bytes[i * 4..i * 4 + 4].copy_from_slice(rgba);
    }

    let mut indices = vec![0u8; (W / 2) * H];
    let cx = 15.5f32;
    let cy = 15.5f32;
    for y in 0..H {
        for x in 0..W {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx: u8 = if dist > 14.5 {
                0
            } else if dist > 12.5 {
                7
            } else if (dx.abs() + (dy + 2.0).abs() - 7.0).abs() < 1.6 && dy < 4.5 {
                15
            } else if dist < 4.0 {
                10
            } else if (x + y).is_multiple_of(4) {
                3
            } else {
                1
            };
            let byte = &mut indices[y * (W / 2) + (x / 2)];
            if x.is_multiple_of(2) {
                *byte = (*byte & 0x0F) | (idx << 4);
            } else {
                *byte = (*byte & 0xF0) | (idx & 0x0F);
            }
        }
    }
    encode_raw_image(
        W as u32,
        H as u32,
        SampleLayout::I4,
        &indices,
        Some(&palette_bytes),
    )
}

pub fn generate_assets(root: &Path) -> Result {
    let charset_text = fs::read_to_string(root.join(CHARSET_REL))?;
    let charsets = parse_charsets(&charset_text)?;
    let out_dir = root.join(OUT_DIR_REL);
    fs::create_dir_all(&out_dir)?;

    let geist = open_provider(&root.join("src/gallery/demos/assets/ui_geist.mirx"))?;
    let misans_ui = open_provider(&root.join("src/gallery/demos/assets/misans_ui.mirx"))?;
    let misans_sdf = open_provider(&root.join("tests/fixtures/misans_sdf_ascii_32.mirx"))?;
    let play_ui = open_provider(&root.join("src/gallery/demos/assets/play_ui.mirx"))?;
    let typo_cjk = open_provider(&root.join("src/gallery/demos/assets/typography_cjk.mirx"))?;

    let ui_cov4 = build_cov4_font(&[&geist, &misans_ui, &play_ui], &charsets.ui, 16, 256)?;
    let ui_multi_a4 = build_multi_strike_font(
        &[&geist, &misans_ui, &play_ui],
        &charsets.ui,
        &[8, 9, 10, 11, 12, 13, 14, 15, 16],
        4,
        256,
    )?;
    let ui_multi_a1 = build_multi_strike_font(
        &[&geist, &misans_ui, &play_ui],
        &charsets.ui,
        &[8, 9, 10, 11, 12, 13, 14, 15, 16],
        1,
        256,
    )?;
    let display_sdf = build_sdf_font(&[&misans_sdf, &misans_ui, &play_ui], &charsets.sdf)?;
    let cjk_cov4 = build_cov4_font(&[&play_ui, &typo_cjk, &misans_ui], &charsets.cjk, 16, 256)?;

    let tile_radar = build_radar_tile_rgb565()?;
    let badge_orb = build_orb_badge_rgba8888()?;
    let bezel_9slice = build_bezel_9slice_rgba8888()?;
    let emblem_i4 = build_emblem_i4()?;

    // Pre-compile dual-source mirvm parity modules into compact verified `.mrvm` bytecode
    // so `#![no_std]` MCU targets (ESP32-C3 / ESP32-S3) run VM parity with zero compiler overhead.
    let vm_vector_src =
        fs::read_to_string(root.join("benchmarks/mirui-bench/src/vm_modules/vector_paths_mod.rs"))?;
    let vm_orbit_src = fs::read_to_string(
        root.join("benchmarks/mirui-bench/src/vm_modules/orbit_cockpit_mod.rs"),
    )?;
    let vm_vector_bytes = mircc::Compiler::new()
        .with_module_name("bench_vector_parity")
        .compile_str(&vm_vector_src)
        .map_err(|e| format!("compile vector_paths_mod.rs: {e:?}"))?
        .mrvm_bytes;
    let vm_orbit_bytes = mircc::Compiler::new()
        .with_module_name("bench_orbit_parity")
        .compile_str(&vm_orbit_src)
        .map_err(|e| format!("compile orbit_cockpit_mod.rs: {e:?}"))?
        .mrvm_bytes;

    let outputs: &[(&str, &[u8])] = &[
        ("ui_cov4_16.mirx", &ui_cov4),
        ("ui_multi_a4.mirx", &ui_multi_a4),
        ("ui_multi_a1.mirx", &ui_multi_a1),
        ("display_sdf_32.mirx", &display_sdf),
        ("cjk_cov4_16.mirx", &cjk_cov4),
        ("tile_radar_rgb565.mirx", &tile_radar),
        ("badge_orb_rgba8888.mirx", &badge_orb),
        ("bezel_9slice_rgba8888.mirx", &bezel_9slice),
        ("emblem_i4.mirx", &emblem_i4),
        ("vector_paths_mod.mrvm", &vm_vector_bytes),
        ("orbit_cockpit_mod.mrvm", &vm_orbit_bytes),
    ];

    let mut default_bytes = 0usize;
    let mut total_bytes = 0usize;
    for &(name, data) in outputs {
        fs::write(out_dir.join(name), data)?;
        total_bytes += data.len();
        if name != "cjk_cov4_16.mirx" && !name.ends_with(".mrvm") {
            default_bytes += data.len();
        }
        println!("  wrote {OUT_DIR_REL}/{name}: {} bytes", data.len());
    }
    println!(
        "  total: default = {:.1} KiB, with cjk-font = {:.1} KiB",
        default_bytes as f64 / 1024.0,
        total_bytes as f64 / 1024.0,
    );
    Ok(())
}
