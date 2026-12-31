use super::*;
use crate::render::backends::sw::SwRenderer;
use crate::render::canvas::Canvas;
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Color, Point, Rect};
use alloc::{vec, vec::Vec};

type GlyphContour<'a> = &'a [(i16, i16, bool)];

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(out: &mut Vec<u8>, v: i16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn encode_simple_glyph(contours: &[GlyphContour<'_>]) -> Vec<u8> {
    if contours.is_empty() {
        return Vec::new();
    }
    let mut x_min = i16::MAX;
    let mut y_min = i16::MAX;
    let mut x_max = i16::MIN;
    let mut y_max = i16::MIN;
    let mut end_pts = Vec::with_capacity(contours.len());
    let mut points = Vec::new();

    for contour in contours {
        for &(x, y, on_curve) in *contour {
            x_min = x_min.min(x);
            y_min = y_min.min(y);
            x_max = x_max.max(x);
            y_max = y_max.max(y);
            points.push((x, y, on_curve));
        }
        end_pts.push((points.len() - 1) as u16);
    }

    let mut buf = Vec::new();
    push_i16(&mut buf, contours.len() as i16);
    push_i16(&mut buf, x_min);
    push_i16(&mut buf, y_min);
    push_i16(&mut buf, x_max);
    push_i16(&mut buf, y_max);
    for end in end_pts {
        push_u16(&mut buf, end);
    }
    push_u16(&mut buf, 0);
    for &(_, _, on_curve) in &points {
        buf.push(u8::from(on_curve));
    }
    let mut prev_x = 0i16;
    for &(x, _, _) in &points {
        push_i16(&mut buf, x - prev_x);
        prev_x = x;
    }
    let mut prev_y = 0i16;
    for &(_, y, _) in &points {
        push_i16(&mut buf, y - prev_y);
        prev_y = y;
    }
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
    buf
}

fn build_cmap_format4(mappings: &[(u16, u16)]) -> Vec<u8> {
    let seg_count = (mappings.len() + 1) as u16;
    let seg_count_x2 = seg_count * 2;
    let search_range = 2 * seg_count.next_power_of_two() / 2;
    let entry_selector = (search_range / 2).trailing_zeros() as u16;
    let range_shift = seg_count_x2.saturating_sub(search_range);

    let mut subtable = Vec::new();
    push_u16(&mut subtable, 4);
    let subtable_len = 16 + usize::from(seg_count) * 8;
    push_u16(&mut subtable, subtable_len as u16);
    push_u16(&mut subtable, 0);
    push_u16(&mut subtable, seg_count_x2);
    push_u16(&mut subtable, search_range);
    push_u16(&mut subtable, entry_selector);
    push_u16(&mut subtable, range_shift);

    for &(cp, _) in mappings {
        push_u16(&mut subtable, cp);
    }
    push_u16(&mut subtable, 0xFFFF);
    push_u16(&mut subtable, 0);

    for &(cp, _) in mappings {
        push_u16(&mut subtable, cp);
    }
    push_u16(&mut subtable, 0xFFFF);

    for &(cp, gid) in mappings {
        let delta = gid.wrapping_sub(cp) as i16;
        push_i16(&mut subtable, delta);
    }
    push_i16(&mut subtable, 1);

    for _ in 0..seg_count {
        push_u16(&mut subtable, 0);
    }

    let mut table = Vec::new();
    push_u16(&mut table, 0);
    push_u16(&mut table, 1);
    push_u16(&mut table, 3);
    push_u16(&mut table, 1);
    push_u32(&mut table, 12);
    table.extend_from_slice(&subtable);
    table
}

fn build_kern_format0(pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    let n_pairs = pairs.len() as u16;
    let search_range = 6 * n_pairs.next_power_of_two() / 2;
    let entry_selector = (n_pairs.next_power_of_two() / 2).trailing_zeros() as u16;
    let range_shift = (n_pairs * 6).saturating_sub(search_range);
    let subtable_len = 14 + n_pairs * 6;

    let mut table = Vec::new();
    push_u16(&mut table, 0);
    push_u16(&mut table, 1);
    push_u16(&mut table, 0);
    push_u16(&mut table, subtable_len);
    push_u16(&mut table, 0x0001);
    push_u16(&mut table, n_pairs);
    push_u16(&mut table, search_range);
    push_u16(&mut table, entry_selector);
    push_u16(&mut table, range_shift);
    for &(left, right, value) in pairs {
        push_u16(&mut table, left);
        push_u16(&mut table, right);
        push_i16(&mut table, value);
    }
    table
}

fn assemble_sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let num_tables = tables.len() as u16;
    let max_pow2 = num_tables.next_power_of_two() / 2;
    let search_range = max_pow2 * 16;
    let entry_selector = max_pow2.trailing_zeros() as u16;
    let range_shift = (num_tables * 16).saturating_sub(search_range);

    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, num_tables);
    push_u16(&mut out, search_range);
    push_u16(&mut out, entry_selector);
    push_u16(&mut out, range_shift);

    let dir_end = 12 + usize::from(num_tables) * 16;
    let mut offset = dir_end;
    let mut offsets = Vec::with_capacity(tables.len());
    for (_, data) in &tables {
        offsets.push(offset as u32);
        let padded = (data.len() + 3) & !3;
        offset += padded;
    }
    for ((tag, data), off) in tables.iter().zip(offsets.iter()) {
        out.extend_from_slice(tag);
        push_u32(&mut out, 0);
        push_u32(&mut out, *off);
        push_u32(&mut out, data.len() as u32);
    }
    for (_, data) in tables {
        out.extend_from_slice(&data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

fn build_test_ttf(include_kern: bool, include_cmap: bool, include_outlines: bool) -> Vec<u8> {
    let notdef_outer: &[(i16, i16, bool)] = &[
        (100, 0, true),
        (100, 700, true),
        (700, 700, true),
        (700, 0, true),
    ];
    let notdef_inner: &[(i16, i16, bool)] = &[
        (250, 150, true),
        (550, 150, true),
        (550, 550, true),
        (250, 550, true),
    ];
    let glyph_a: &[(i16, i16, bool)] = &[
        (100, 0, true),
        (100, 500, true),
        (400, 850, false),
        (700, 500, true),
        (700, 0, true),
    ];
    let glyph_v: &[(i16, i16, bool)] = &[(50, 750, true), (750, 750, true), (400, 0, true)];
    let glyph_g: &[(i16, i16, bool)] = &[
        (100, -200, true),
        (100, 500, true),
        (600, 500, true),
        (600, -200, true),
    ];
    let glyph_cjk: &[(i16, i16, bool)] = &[
        (100, -100, true),
        (100, 800, true),
        (900, 800, true),
        (900, -100, true),
    ];

    let glyph_blobs = [
        encode_simple_glyph(&[notdef_outer, notdef_inner]),
        encode_simple_glyph(&[]),
        encode_simple_glyph(&[glyph_a]),
        encode_simple_glyph(&[glyph_v]),
        encode_simple_glyph(&[glyph_g]),
        encode_simple_glyph(&[glyph_cjk]),
    ];
    let advances: [(u16, i16); 6] = [
        (800, 100),
        (300, 0),
        (800, 100),
        (800, 50),
        (700, 100),
        (1000, 100),
    ];
    let num_glyphs = glyph_blobs.len() as u16;

    let mut head = Vec::with_capacity(54);
    push_u16(&mut head, 1);
    push_u16(&mut head, 0);
    push_u32(&mut head, 0x0001_0000);
    push_u32(&mut head, 0);
    push_u32(&mut head, 0x5F0F_3CF5);
    push_u16(&mut head, 0);
    push_u16(&mut head, 1000);
    head.extend_from_slice(&[0u8; 16]);
    push_i16(&mut head, 0);
    push_i16(&mut head, -200);
    push_i16(&mut head, 900);
    push_i16(&mut head, 850);
    push_u16(&mut head, 0);
    push_u16(&mut head, 8);
    push_u16(&mut head, 2);
    push_u16(&mut head, 1);
    push_u16(&mut head, 0);

    let mut hhea = Vec::with_capacity(36);
    push_u16(&mut hhea, 1);
    push_u16(&mut hhea, 0);
    push_i16(&mut hhea, 800);
    push_i16(&mut hhea, -200);
    push_i16(&mut hhea, 100);
    push_u16(&mut hhea, 1000);
    hhea.extend_from_slice(&[0u8; 22]);
    push_u16(&mut hhea, num_glyphs);

    let mut maxp = Vec::with_capacity(32);
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, num_glyphs);
    maxp.extend_from_slice(&[0u8; 26]);

    let mut hmtx = Vec::with_capacity(advances.len() * 4);
    for (adv, lsb) in advances {
        push_u16(&mut hmtx, adv);
        push_i16(&mut hmtx, lsb);
    }

    let mut loca = Vec::with_capacity((glyph_blobs.len() + 1) * 4);
    let mut glyf = Vec::new();
    for blob in &glyph_blobs {
        push_u32(&mut loca, glyf.len() as u32);
        glyf.extend_from_slice(blob);
    }
    push_u32(&mut loca, glyf.len() as u32);

    let mut tables = vec![
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"maxp", maxp),
    ];
    if include_outlines {
        tables.push((*b"loca", loca));
        tables.push((*b"glyf", glyf));
    }
    if include_cmap {
        let cmap = build_cmap_format4(&[
            (' ' as u16, 1),
            ('A' as u16, 2),
            ('V' as u16, 3),
            ('g' as u16, 4),
            ('中' as u16, 5),
        ]);
        tables.push((*b"cmap", cmap));
    }
    if include_kern {
        tables.push((*b"kern", build_kern_format0(&[(2, 3, -100)])));
    }
    assemble_sfnt(tables)
}

#[test]
fn validates_required_tables_and_metrics() {
    assert_eq!(
        RuntimeTtfFontProvider::from_bytes(build_test_ttf(false, false, true), 0).unwrap_err(),
        RuntimeTtfError::MissingCmap
    );
    assert_eq!(
        RuntimeTtfFontProvider::from_bytes(build_test_ttf(false, true, false), 0).unwrap_err(),
        RuntimeTtfError::MissingOutlines
    );
    assert_eq!(
        Font::from_runtime_ttf("Zero", 0, build_test_ttf(false, true, true), 0).unwrap_err(),
        RuntimeTtfError::InvalidSize
    );

    let provider = RuntimeTtfFontProvider::from_bytes(build_test_ttf(true, true, true), 0).unwrap();
    assert_eq!(provider.units_per_em(), 1000);
    assert_eq!(provider.glyph_count(), 6);
    assert!(provider.has_kerning());

    let metrics = provider.metrics(20);
    assert_eq!(metrics.ascender, Fixed::from_int(16));
    assert_eq!(metrics.descender, Fixed::from_int(-4));
    assert_eq!(metrics.line_height, Fixed::from_int(22));

    let gid_a = provider.map_char('A').unwrap();
    let gid_v = provider.map_char('V').unwrap();
    assert_eq!(provider.glyph_advance(gid_a, 20), Some(Fixed::from_int(16)));
    assert_eq!(provider.pair_kerning(gid_a, gid_v, 20), Fixed::from_int(-2));
}

#[test]
fn packs_multiple_glyphs_into_shared_atlas_page_with_zero_hit_allocs() {
    let provider =
        RuntimeTtfFontProvider::from_bytes(build_test_ttf(false, true, true), 0).unwrap();
    assert_eq!(provider.page_side(), 512);
    assert_eq!(provider.page_count(), 0);

    let mut ids = Vec::new();
    let mut revs = Vec::new();
    let mut regions = Vec::new();
    for ch in ['A', 'V', 'g', '中'] {
        let gid = provider.map_char(ch).unwrap();
        let (sid, rev, reg) = provider
            .with_raster_glyph(gid, 24, 24, |raster| {
                let reg = raster.region.expect("inked glyph must have region");
                assert_eq!(raster.surface.width(), 512);
                assert_eq!(raster.surface.height(), 512);
                (raster.surface.id(), raster.surface.content_revision(), reg)
            })
            .unwrap();
        ids.push(sid);
        revs.push(rev);
        regions.push(reg);
    }

    // All 4 glyphs share a SINGLE atlas page -> identical FontSurfaceId for single-batch GPU draw.
    assert_eq!(provider.page_count(), 1);
    assert!(ids.iter().all(|&id| id == ids[0]));
    // Each new glyph append monotonically bumps content_revision for in-place GPU refresh.
    for pair in revs.windows(2) {
        assert!(pair[1] > pair[0]);
    }
    // Packed regions do not overlap and preserve at least 1px gutter.
    for i in 0..regions.len() {
        for j in (i + 1)..regions.len() {
            let a = regions[i];
            let b = regions[j];
            let separated = a.x() + a.width() + 1 <= b.x()
                || b.x() + b.width() + 1 <= a.x()
                || a.y() + a.height() + 1 <= b.y()
                || b.y() + b.height() + 1 <= a.y();
            assert!(separated, "regions {a:?} and {b:?} overlapped");
        }
    }

    // Blank glyph (' ') uses no atlas pixels and returns region = None.
    let space = provider.map_char(' ').unwrap();
    let space_reg = provider
        .with_raster_glyph(space, 24, 24, |raster| raster.region)
        .unwrap();
    assert!(space_reg.is_none());

    // Steady-state cache hits perform ZERO heap allocations and keep content_revision unchanged.
    let gid_cjk = provider.map_char('中').unwrap();
    let expected_rev = *revs.last().unwrap();
    let allocs = crate::test_support::tracked_allocations(|| {
        for _ in 0..16 {
            let rev = provider
                .with_raster_glyph(gid_cjk, 24, 24, |raster| raster.surface.content_revision())
                .unwrap();
            assert_eq!(rev, expected_rev);
        }
    });
    assert_eq!(allocs, 0);
}

#[test]
fn lru_page_eviction_recycles_storage_with_fresh_surface_id_and_handles_oversized() {
    // 8 KiB budget -> 64x64 pages (4 KiB each), max 2 pages resident.
    let provider = RuntimeTtfFontProvider::from_bytes(build_test_ttf(false, true, true), 0)
        .unwrap()
        .with_budget_bytes(8 * 1024);
    assert_eq!(provider.page_side(), 64);

    let gid_cjk = provider.map_char('中').unwrap();
    let first_id = provider
        .with_raster_glyph(gid_cjk, 36, 36, |raster| raster.surface.id())
        .unwrap();

    // Rasterize many distinct sizes so both 64x64 pages fill and force LRU page recycling.
    let mut seen_ids = Vec::new();
    seen_ids.push(first_id);
    for ppem in [38u16, 40, 42, 44, 46, 48, 50, 52] {
        let sid = provider
            .with_raster_glyph(gid_cjk, ppem, ppem, |raster| {
                assert!(raster.region.is_some());
                raster.surface.id()
            })
            .unwrap();
        if !seen_ids.contains(&sid) {
            seen_ids.push(sid);
        }
    }

    assert!(provider.page_count() <= 2);
    assert!(provider.cached_bytes() <= 8 * 1024);
    // Recycled pages bump generation -> more than 2 distinct FontSurfaceIds observed.
    assert!(seen_ids.len() > 2, "expected recycled page generation bump");

    // Oversized glyph (> 64px page side) still rasterizes cleanly through dedicated slot.
    let oversized_w = provider
        .with_raster_glyph(gid_cjk, 96, 96, |raster| {
            let reg = raster.region.expect("oversized glyph must render");
            assert!(reg.width() > 64);
            reg.width()
        })
        .unwrap();
    assert!(oversized_w > 64);
}

#[test]
fn software_renderer_draws_runtime_ttf_latin_and_cjk() {
    let font = Font::from_runtime_ttf("TestTTF", 20, build_test_ttf(true, true, true), 0).unwrap();
    let mut fb = vec![0u8; 120 * 48 * 4];
    let tex = Texture::new(&mut fb, 120, 48, ColorFormat::RGBA8888).unwrap();
    let mut sw = SwRenderer::new(tex);

    let mut glyphs = Vec::new();
    let mut pen_x = Fixed::ZERO;
    for ch in ['A', 'V', '中'] {
        let gid = font.map_char(ch).unwrap();
        glyphs.push(textflow::shaping::PositionedGlyph::new(
            gid,
            textflow::shaping::FlowPoint {
                x: crate::types::fixed::to_textflow(pen_x),
                y: 0,
            },
        ));
        pen_x += font.glyph_advance(gid, 20).unwrap();
    }

    let clip = Rect::new(0, 0, 120, 48);
    sw.draw_glyph_run(
        &Point::new(4, 4),
        &glyphs,
        &font,
        &clip,
        &Color::rgb(255, 255, 255),
        255,
    );
    let lit_pixels = fb.chunks_exact(4).filter(|px| px[3] > 0).count();
    assert!(
        lit_pixels > 40,
        "expected rendered glyph pixels, got {lit_pixels}"
    );
}

#[cfg(target_has_atomic = "ptr")]
#[test]
fn runtime_ttf_bytes_from_owner_reports_zero_heap_bytes_and_renders() {
    struct CustomOwner(Vec<u8>);
    impl AsRef<[u8]> for CustomOwner {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }

    let raw = build_test_ttf(true, true, true);
    let raw_len = raw.len();
    let bytes = RuntimeTtfBytes::from_owner(CustomOwner(raw));
    assert_eq!(bytes.as_slice().len(), raw_len);
    assert_eq!(bytes.buffer_bytes(), 0);

    let provider = RuntimeTtfFontProvider::from_bytes(bytes, 0).unwrap();
    let gid = provider.map_char('中').unwrap();
    assert!(provider.glyph_advance(gid, 20).unwrap() > Fixed::ZERO);
    // memory_bytes reflects only atlas/scratch, not the externally owned file buffer.
    assert!(provider.memory_bytes() < raw_len || raw_len == 0);
}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
#[test]
fn runtime_ttf_bytes_from_file_mmap_maps_read_only_and_renders_cjk() {
    let dir = mirui_test_support::temp::TempDir::new("mirui-runtime-ttf-mmap");
    let raw = build_test_ttf(true, true, true);
    let path = dir.path().join("sample.ttf");
    std::fs::write(&path, &raw).unwrap();

    // SAFETY: Test owns this isolated temporary file exclusively and never modifies
    // or truncates it while the mapping or provider is alive.
    let mapped = unsafe { RuntimeTtfBytes::from_file_mmap(&path).unwrap() };
    assert_eq!(mapped.as_slice(), raw.as_slice());
    assert_eq!(mapped.buffer_bytes(), 0);

    let font = Font::from_runtime_ttf("MappedTTF", 20, mapped.clone(), 0).unwrap();
    let gid = font.map_char('中').unwrap();
    assert!(font.glyph_advance(gid, 20).unwrap() > Fixed::ZERO);

    // Empty regular file maps cleanly to an empty slice without EINVAL.
    let empty_path = dir.path().join("empty.ttf");
    std::fs::write(&empty_path, []).unwrap();
    // SAFETY: Empty temporary file owned exclusively by this test.
    let empty_mapped = unsafe { RuntimeTtfBytes::from_file_mmap(&empty_path).unwrap() };
    assert!(empty_mapped.as_slice().is_empty());
    assert_eq!(empty_mapped.buffer_bytes(), 0);

    // Non-regular directory path is rejected cleanly.
    // SAFETY: Directory open fails before any mmap call.
    let dir_err = unsafe { RuntimeTtfBytes::from_file_mmap(dir.path()) };
    assert!(dir_err.is_err());

    // Multi-face >64 KiB TTC (`ttcf`) exercises lazy `sfnt_directory_slice` hashing
    // across distinct `face_index`es without reading the full file body.
    fn shift_sfnt_table_offsets(mut sfnt: Vec<u8>, base_offset: u32) -> Vec<u8> {
        let num_tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            let off =
                u32::from_be_bytes([sfnt[rec + 8], sfnt[rec + 9], sfnt[rec + 10], sfnt[rec + 11]]);
            let shifted = off + base_offset;
            sfnt[rec + 8..rec + 12].copy_from_slice(&shifted.to_be_bytes());
        }
        sfnt
    }

    let face0_raw = build_test_ttf(false, true, true);
    let face1_raw = build_test_ttf(true, true, true);
    let header_len: u32 = 20; // ttcf(4) + version(4) + numFonts(4) + 2*offset(8)
    let face0_off = header_len;
    let face0_bytes = shift_sfnt_table_offsets(face0_raw, face0_off);
    let face1_off = face0_off + face0_bytes.len() as u32;
    let face1_bytes = shift_sfnt_table_offsets(face1_raw, face1_off);

    let mut ttc = Vec::with_capacity(80 * 1024);
    ttc.extend_from_slice(b"ttcf");
    push_u32(&mut ttc, 0x0001_0000);
    push_u32(&mut ttc, 2);
    push_u32(&mut ttc, face0_off);
    push_u32(&mut ttc, face1_off);
    ttc.extend_from_slice(&face0_bytes);
    ttc.extend_from_slice(&face1_bytes);
    ttc.resize(80 * 1024, 0);

    let ttc_path = dir.path().join("collection.ttc");
    std::fs::write(&ttc_path, &ttc).unwrap();
    // SAFETY: Isolated temporary TTC file owned exclusively by this test.
    let ttc_mapped = unsafe { RuntimeTtfBytes::from_file_mmap(&ttc_path).unwrap() };
    assert_eq!(ttc_mapped.buffer_bytes(), 0);
    assert!(sfnt_directory_slice(ttc_mapped.as_slice(), 0).is_some());
    assert!(sfnt_directory_slice(ttc_mapped.as_slice(), 1).is_some());
    assert_ne!(
        sfnt_directory_slice(ttc_mapped.as_slice(), 0),
        sfnt_directory_slice(ttc_mapped.as_slice(), 1)
    );
    let p0 = RuntimeTtfFontProvider::from_bytes(ttc_mapped.clone(), 0).unwrap();
    let p1 = RuntimeTtfFontProvider::from_bytes(ttc_mapped, 1).unwrap();
    assert_ne!(p0.face_id(), p1.face_id());
    assert!(!p0.has_kerning());
    assert!(p1.has_kerning());
}
