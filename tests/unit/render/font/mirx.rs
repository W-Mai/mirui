use super::*;
use mirx::{
    coding::Rle,
    font::{
        CmapEntry, FontAdvanceSource, FontAsset, FontFace, GlyphId, GlyphMap, GlyphSurfaceAsset,
        RasterMetrics, RawGlyphs, RepresentationAsset,
    },
    image::{
        AtlasMap, ColorDescription, EncodedImageAsset, PlaneMemoryLayout, Region, SampleLayout,
        SurfaceDescriptor,
    },
    types::Fixed,
};

fn atlas_face() -> MirxFontProvider {
    let cmap = [
        CmapEntry::new(' ', GlyphId::new(0)),
        CmapEntry::new('A', GlyphId::new(1)),
    ];
    let regions = [
        Region::new(0, 0, 0, 0).unwrap(),
        Region::new(3, 1, 3, 2).unwrap(),
    ];
    let atlas = AtlasMap::new(8, 4, &regions).unwrap();
    let map = GlyphMap::atlas(atlas);
    let surface = SurfaceDescriptor::new(8, 4, SampleLayout::A1, ColorDescription::NONE).unwrap();
    let memory = PlaneMemoryLayout::builder(surface.plane(0).unwrap())
        .with_stride(64)
        .with_alignment(mirx::types::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    let samples = [0xa5; 256];
    let glyphs = RawGlyphs::builder(map, SampleLayout::A1)
        .with_memory_layout(memory)
        .build(&samples)
        .unwrap();
    let advances = [Fixed::from_int(250), Fixed::from_ratio(1_375, 4)];
    let face = FontFace::new(
        1_000,
        GlyphId::NOTDEF,
        2,
        Fixed::from_int(750),
        Fixed::from_int(-250),
        Fixed::ZERO,
    )
    .unwrap();
    let representation = RepresentationAsset::new(
        mirx::font::FontRepresentation::coverage(1, 16, 4).unwrap(),
        0,
    )
    .with_atlas_map(0);
    let raster_metrics = [
        RasterMetrics::new(Fixed::ZERO, Fixed::from_int(12)),
        RasterMetrics::new(Fixed::from_ratio(-1, 2), Fixed::from_ratio(45, 4)),
    ];
    let payload = FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
        .with_rasters(
            &[representation],
            &raster_metrics,
            &[GlyphSurfaceAsset::raw(glyphs)],
        )
        .with_atlas_maps(&[atlas])
        .encode()
        .unwrap();
    MirxFontProvider::from_payload(alloc::vec::Vec::leak(payload), &PayloadLimits::HOST).unwrap()
}

#[test]
fn atlas_regions_and_fractional_metrics_reach_the_renderer_unchanged() {
    let provider = atlas_face();
    let glyph_id = provider.map_char('A').unwrap();
    let glyph = provider.raster(glyph_id, 16, 16).unwrap();
    assert_eq!(
        provider.glyph_advance(glyph_id, 16),
        Some(crate::types::Fixed::from_ratio(11, 2))
    );
    assert_eq!(glyph.surface.stride(), 64);
    let region = glyph.region.unwrap();
    assert_eq!(
        (region.x(), region.y(), region.width(), region.height()),
        (3, 1, 3, 2)
    );
    assert_eq!(glyph.offset_x, crate::types::Fixed::from_ratio(-1, 2));
    assert_eq!(glyph.offset_y, crate::types::Fixed::from_ratio(45, 4));
    let space = provider.map_char(' ').unwrap();
    assert!(provider.raster(space, 16, 16).unwrap().region.is_none());
    assert!(provider.map_char('Z').is_none());
}

#[test]
fn cached_raw_cells_preserve_each_glyphs_padded_storage() {
    let cmap = [
        CmapEntry::new('A', GlyphId::new(0)),
        CmapEntry::new('B', GlyphId::new(1)),
    ];
    let face = FontFace::new(1, GlyphId::NOTDEF, 2, Fixed::ONE, Fixed::ZERO, Fixed::ZERO).unwrap();
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let memory = PlaneMemoryLayout::builder(surface.plane(0).unwrap())
        .with_stride(4)
        .with_alignment(mirx::types::ByteAlignment::new(16).unwrap())
        .build()
        .unwrap();
    let mut samples = [0; 24];
    samples[..8].fill(17);
    samples[16..].fill(231);
    let raw = RawGlyphs::builder(GlyphMap::cells(2, 2, cmap.len()).unwrap(), SampleLayout::A8)
        .with_memory_layout(memory)
        .build(&samples)
        .unwrap();
    let rep = RepresentationAsset::new(
        mirx::font::FontRepresentation::coverage(8, 1, 8).unwrap(),
        0,
    );
    let payload = FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&[Fixed::ONE; 2]))
        .with_rasters(
            &[rep],
            &[RasterMetrics::default(); 2],
            &[GlyphSurfaceAsset::raw(raw)],
        )
        .encode()
        .unwrap();
    let provider =
        MirxFontProvider::from_payload(alloc::vec::Vec::leak(payload), &PayloadLimits::HOST)
            .unwrap();
    let count = crate::test_support::tracked_allocations(|| {
        for (ch, sample) in [('A', 17), ('B', 231), ('A', 17)] {
            let glyph = provider
                .raster(provider.map_char(ch).unwrap(), 1, 1)
                .unwrap();
            assert_eq!(glyph.region, Region::new(0, 0, 2, 2).ok());
            assert_eq!(glyph.surface.stride(), 4);
            assert_eq!(glyph.surface.samples(), &[sample; 8]);
        }
    });
    assert_eq!(count, 0);
}

#[test]
fn changing_output_ppem_rebinds_the_selected_atlas_but_keeps_layout_size() {
    let bytes = include_bytes!("../../../../src/gallery/demos/assets/play_pixel.mirx");
    let provider = MirxFontProvider::from_mirx(bytes, &PayloadLimits::HOST).unwrap();
    let glyph = provider.map_char('8').unwrap();
    let face = provider.view();
    let id = GlyphId::new(glyph.value());
    let ordinal = face.raster_ordinal(id).unwrap();
    let count = crate::test_support::tracked_allocations(|| {
        for (index, size) in [(0, 10), (1, 20), (2, 30), (0, 10)] {
            let expected = face.representation(index).unwrap();
            let FontGlyphs::Raw(raw) = expected.glyphs() else {
                unreachable!()
            };
            let raster = provider.raster(glyph, 15, size).unwrap();
            let metric = expected.raster_metrics(id).unwrap();
            assert_eq!(raster.representation.design_ppem(), size);
            assert_eq!(raster.offset_y, scale(metric.offset_y(), 15, size));
            assert_eq!(raster.region, raw.map().get(ordinal));
            assert_eq!(
                raster.surface.samples(),
                raw.memory_layout().bytes(raw.as_bytes()).unwrap()
            );
        }
    });
    assert_eq!(count, 0);
}

#[test]
fn face_metrics_and_glyph_advances_scale_with_requested_size() {
    let provider = atlas_face();
    let metrics = provider.metrics(8);
    assert_eq!(metrics.ascender, crate::types::Fixed::from_int(6));
    assert_eq!(metrics.descender, crate::types::Fixed::from_int(-2));
    assert_eq!(metrics.line_height, crate::types::Fixed::from_int(8));
    assert_eq!(
        provider.glyph_advance(provider.map_char('A').unwrap(), 8),
        Some(crate::types::Fixed::from_ratio(11, 4))
    );
}

#[test]
fn encoded_surfaces_require_an_explicit_decode_workspace_provider() {
    let cmap = [
        CmapEntry::new('A', GlyphId::new(0)),
        CmapEntry::new('B', GlyphId::new(1)),
    ];
    let advances = [Fixed::ONE; 2];
    let face = FontFace::new(1, GlyphId::NOTDEF, 2, Fixed::ONE, Fixed::ZERO, Fixed::ZERO).unwrap();
    let map = GlyphMap::cells(2, 2, cmap.len()).unwrap();
    let surface = SurfaceDescriptor::new(2, 4, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let image = EncodedImageAsset::new(surface, Rle::new().record(), &[0x87, 42]);
    let representation = RepresentationAsset::new(
        mirx::font::FontRepresentation::coverage(8, 1, 8).unwrap(),
        0,
    );
    let raster_metrics = [RasterMetrics::default(); 2];
    let payload = FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
        .with_rasters(
            &[representation],
            &raster_metrics,
            &[GlyphSurfaceAsset::Encoded { map, image }],
        )
        .encode()
        .unwrap();
    assert!(matches!(
        MirxFontProvider::from_payload(alloc::vec::Vec::leak(payload), &PayloadLimits::HOST),
        Err(MirxFontError::EncodedStorage)
    ));
}

fn encoded_face_payload() -> &'static [u8] {
    let cmap = [
        CmapEntry::new('A', GlyphId::new(0)),
        CmapEntry::new('B', GlyphId::new(1)),
    ];
    let advances = [Fixed::ONE; 2];
    let face = FontFace::new(1, GlyphId::NOTDEF, 2, Fixed::ONE, Fixed::ZERO, Fixed::ZERO).unwrap();
    let map = GlyphMap::cells(2, 2, cmap.len()).unwrap();
    let surface = SurfaceDescriptor::new(2, 4, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let image = EncodedImageAsset::new(surface, Rle::new().record(), &[0x87, 42]);
    let representation = RepresentationAsset::new(
        mirx::font::FontRepresentation::coverage(8, 1, 8).unwrap(),
        0,
    );
    let raster_metrics = [RasterMetrics::default(); 2];
    alloc::vec::Vec::leak(
        FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
            .with_rasters(
                &[representation],
                &raster_metrics,
                &[GlyphSurfaceAsset::Encoded { map, image }],
            )
            .encode()
            .unwrap(),
    )
}

#[test]
fn encoded_surfaces_reside_in_aligned_caller_storage() {
    #[repr(align(64))]
    struct Aligned([u8; 320]);

    let payload = encoded_face_payload();
    let surfaces = alloc::boxed::Box::leak(alloc::boxed::Box::new([None]));
    let output = &mut alloc::boxed::Box::leak(alloc::boxed::Box::new(Aligned([0xa5; 320]))).0[1..];
    let mut groups = [None];
    let mut workspace = [0x5a; 8];
    let storage = MirxFontStorage::new(surfaces, output, &mut groups, &mut workspace)
        .with_requirements(
            SurfaceRequirements::new()
                .with_base_alignment(mirx::types::ByteAlignment::new(64).unwrap())
                .with_stride_multiple(64),
        );
    let provider =
        MirxFontProvider::from_payload_with_storage(payload, &PayloadLimits::HOST, storage)
            .unwrap();

    for (ch, y) in [('A', 0), ('B', 2)] {
        let glyph = provider
            .raster(provider.map_char(ch).unwrap(), 8, 8)
            .unwrap();
        let samples = glyph.surface.samples();
        let stride = glyph.surface.stride();
        let region = glyph.region.unwrap();
        assert_eq!(samples.as_ptr() as usize % 64, 0);
        assert_eq!(samples.len(), 256);
        assert_eq!(stride, 64);
        assert_eq!(region, Region::new(0, y, 2, 2).unwrap());
        for row in 0..4 {
            assert_eq!(&samples[row * 64..row * 64 + 2], &[42; 2]);
            assert!(
                samples[row * 64 + 2..row * 64 + 64]
                    .iter()
                    .all(|byte| *byte == 0)
            );
        }
    }

    groups.fill(None);
    workspace.fill(0);
}

#[test]
fn encoded_surface_admission_precedes_persistent_writes() {
    #[repr(align(64))]
    struct Short([u8; 255]);

    let payload = encoded_face_payload();
    let surfaces = alloc::boxed::Box::leak(alloc::boxed::Box::new([None]));
    let surfaces_ptr = surfaces.as_ptr();
    let output = &mut alloc::boxed::Box::leak(alloc::boxed::Box::new(Short([0xa5; 255]))).0;
    let output_ptr = output.as_ptr();
    let mut groups = [None];
    let mut workspace = [0x5a; 8];
    let storage = MirxFontStorage::new(surfaces, output, &mut groups, &mut workspace)
        .with_requirements(
            SurfaceRequirements::new()
                .with_base_alignment(mirx::types::ByteAlignment::new(64).unwrap())
                .with_stride_multiple(64),
        );
    assert!(matches!(
        MirxFontProvider::from_payload_with_storage(payload, &PayloadLimits::HOST, storage),
        Err(MirxFontError::SurfaceOutputTooSmall {
            surface: 0,
            needed: 256,
            available: 255,
        })
    ));

    // SAFETY: construction failed, so no provider retains the static
    // buffers; the leaked allocations remain live and uniquely owned here.
    let output = unsafe { core::slice::from_raw_parts(output_ptr, 255) };
    let surfaces = unsafe { core::slice::from_raw_parts(surfaces_ptr, 1) };
    assert!(output.iter().all(|byte| *byte == 0xa5));
    assert_eq!(surfaces, &[None]);
}

#[test]
fn owned_mirx_font_opens_runtime_bytes_without_static_leak() {
    use crate::core::cache::HasSize;

    let bytes = include_bytes!("../../../../src/render/font/assets/default.mirx").to_vec();
    let byte_len = bytes.len();
    let font = Font::from_mirx_with(
        alloc::string::String::from("runtime-default"),
        8,
        bytes,
        &PayloadLimits::EMBEDDED,
    )
    .expect("owned MIRX font should load from Vec<u8>");

    assert_eq!(font.family, "runtime-default");
    assert_eq!(font.size, 8);
    assert!(font.cache_size() >= byte_len);
    let glyph_id = font.map_char('A').expect("ASCII 'A' present");
    assert!(font.glyph_advance(glyph_id, 8).is_some());
    let raster = font.raster(glyph_id, 8).expect("raster glyph present");
    assert!(raster.region.is_some());
    assert_eq!(font.metrics(8), Font::default().metrics(8));

    // O(1) size derivation shares the same underlying provider.
    let larger = font.with_size(24).expect("nonzero size");
    assert_eq!(larger.size, 24);
    assert_eq!(larger.face_id(), font.face_id());
    assert!(font.with_size(0).is_none());
}

#[test]
fn owned_mirx_payload_matches_static_provider_metrics_and_raster() {
    let cmap = [
        CmapEntry::new(' ', GlyphId::new(0)),
        CmapEntry::new('A', GlyphId::new(1)),
    ];
    let regions = [
        Region::new(0, 0, 0, 0).unwrap(),
        Region::new(3, 1, 3, 2).unwrap(),
    ];
    let atlas = AtlasMap::new(8, 4, &regions).unwrap();
    let map = GlyphMap::atlas(atlas);
    let surface = SurfaceDescriptor::new(8, 4, SampleLayout::A1, ColorDescription::NONE).unwrap();
    let memory = PlaneMemoryLayout::builder(surface.plane(0).unwrap())
        .with_stride(64)
        .with_alignment(mirx::types::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    let samples = [0xa5; 256];
    let glyphs = RawGlyphs::builder(map, SampleLayout::A1)
        .with_memory_layout(memory)
        .build(&samples)
        .unwrap();
    let advances = [Fixed::from_int(250), Fixed::from_ratio(1_375, 4)];
    let face = FontFace::new(
        1_000,
        GlyphId::NOTDEF,
        2,
        Fixed::from_int(750),
        Fixed::from_int(-250),
        Fixed::ZERO,
    )
    .unwrap();
    let representation = RepresentationAsset::new(
        mirx::font::FontRepresentation::coverage(1, 16, 4).unwrap(),
        0,
    )
    .with_atlas_map(0);
    let raster_metrics = [
        RasterMetrics::new(Fixed::ZERO, Fixed::from_int(12)),
        RasterMetrics::new(Fixed::from_ratio(-1, 2), Fixed::from_ratio(45, 4)),
    ];
    let payload = FontAsset::new(face, &cmap, FontAdvanceSource::Advances(&advances))
        .with_rasters(
            &[representation],
            &raster_metrics,
            &[GlyphSurfaceAsset::raw(glyphs)],
        )
        .with_atlas_maps(&[atlas])
        .encode()
        .unwrap();

    let font = Font::from_mirx_payload_with("owned-atlas", 16, payload, &PayloadLimits::HOST)
        .expect("owned MIRX payload should open");
    let glyph_id = font.map_char('A').unwrap();
    assert_eq!(
        font.glyph_advance(glyph_id, 16),
        Some(crate::types::Fixed::from_ratio(11, 2))
    );
    let raster = font.raster(glyph_id, 16).unwrap();
    let region = raster.region.unwrap();
    assert_eq!(
        (region.x(), region.y(), region.width(), region.height()),
        (3, 1, 3, 2)
    );
}

#[test]
fn font_from_mirx_transparently_decodes_encoded_glyphs_and_reports_errors() {
    use crate::core::cache::HasSize;

    // Wrap the encoded FONT payload into a complete MIRX container.
    let payload = encoded_face_payload();
    let view = mirx::font::FontView::open(payload, &PayloadLimits::HOST).unwrap();
    let mut doc = mirx::Document::new_with_limits(&PayloadLimits::HOST);
    doc.push_font_view(view).unwrap();
    let container = doc.encode(&Default::default()).unwrap();

    // Both owned Vec<u8> and static &'static [u8] transparently decode encoded glyphs.
    let owned = Font::from_mirx("encoded-owned", 8, container.clone()).unwrap();
    assert!(owned.cache_size() >= container.len());
    for ch in ['A', 'B'] {
        let g = owned.raster(owned.map_char(ch).unwrap(), 8).unwrap();
        assert_eq!(g.surface.samples(), &[42; 8]);
    }

    let leaked: &'static [u8] = alloc::boxed::Box::leak(container.into_boxed_slice());
    let from_static = Font::from_mirx("encoded-static", 8, leaked).unwrap();
    let g = from_static
        .raster(from_static.map_char('A').unwrap(), 8)
        .unwrap();
    assert_eq!(g.surface.samples(), &[42; 8]);

    // MirxFontError preserves root ReadError and implements Display + core::error::Error.
    let err = Font::from_mirx("bad", 8, &b"not-mirx"[..]).unwrap_err();
    assert!(matches!(err, MirxFontError::Container(ReadError::BadMagic)));
    let msg = alloc::format!("{err}");
    assert!(!msg.is_empty());
    assert!(core::error::Error::source(&err).is_some());
}

#[test]
fn single_representation_mirx_font_reuses_selected_strike_across_sizes() {
    let provider = atlas_face();
    assert_eq!(provider.view().representations().len(), 1);
    let glyph_id = provider.map_char('A').unwrap();
    let ordinal = provider
        .view()
        .raster_ordinal(mirx::font::GlyphId::new(glyph_id.value()))
        .unwrap();
    assert_eq!(
        provider.view().raster_metrics_by_ordinal(0, ordinal),
        provider
            .view()
            .raster_metrics(0, mirx::font::GlyphId::new(glyph_id.value()))
    );
    assert_eq!(
        provider.view().raster_metrics_by_ordinal(0, usize::MAX),
        None
    );

    let first = provider.raster(glyph_id, 12, 12).unwrap();
    assert_eq!(provider.selected.get().map(|(ppem, _)| ppem), Some(12));

    // Querying another output ppem keeps the cached single representation without re-selecting.
    let second = provider.raster(glyph_id, 48, 48).unwrap();
    assert_eq!(provider.selected.get().map(|(ppem, _)| ppem), Some(12));
    assert_eq!(first.region, second.region);
    assert_eq!(
        second.offset_x,
        first.offset_x * crate::types::Fixed::from_int(4)
    );
    assert_eq!(
        second.offset_y,
        first.offset_y * crate::types::Fixed::from_int(4)
    );
}

#[test]
fn mirx_providers_report_complex_shaping_kerning_and_fast_owned_cmap() {
    use textflow::shaping::Typeface;

    // 1. Face without shaping section: never complex, never has kerning.
    let plain = atlas_face();
    assert!(!plain.supports_complex_shaping());
    assert!(!plain.has_kerning());

    // 2. Face WITH shaping section (misans_ui): respects cfg!(feature = "complex-scripts").
    let ui_bytes = include_bytes!("../../../../src/gallery/demos/assets/misans_ui.mirx");
    let static_ui = MirxFontProvider::from_mirx(ui_bytes, &PayloadLimits::HOST).unwrap();
    let owned_ui =
        OwnedMirxFontProvider::from_mirx(ui_bytes.to_vec(), &PayloadLimits::HOST).unwrap();
    assert_eq!(
        static_ui.supports_complex_shaping(),
        cfg!(feature = "complex-scripts")
    );
    assert_eq!(
        owned_ui.supports_complex_shaping(),
        cfg!(feature = "complex-scripts")
    );
    assert_eq!(static_ui.has_kerning(), owned_ui.has_kerning());

    // 3. OwnedMirxFontProvider::map_char via FontViewIndex::cmap matches full view lookup.
    for ch in [' ', 'A', 'z', '0', '\u{10FFFF}'] {
        assert_eq!(
            owned_ui.map_char(ch),
            owned_ui
                .view()
                .map_char(ch)
                .map(|g| super::GlyphId::new(g.get()))
        );
    }
    // FontViewIndex::cmap rejects truncated or header-tampered payload slices.
    assert!(owned_ui.index.cmap(&[]).is_none());
    let mut tampered = owned_ui.bytes.as_slice().to_vec();
    tampered[0] ^= 0xff;
    assert!(owned_ui.index.cmap(&tampered).is_none());

    // 4. FontTypeface respects ShapingPolicy and PixelGrid propagates has_kerning.
    let plain_font = Font {
        family: Cow::Borrowed("plain"),
        size: 16,
        provider: Rc::new(plain),
    };
    let grid_font = plain_font.clone().with_pixel_grid(8);
    assert!(!grid_font.provider.has_kerning());

    let auto_tf = super::super::FontTypeface::new(&plain_font, 16);
    assert!(!auto_tf.supports_complex_shaping());
    assert!(!auto_tf.has_kerning());

    let simple_tf = super::super::FontTypeface::new(&plain_font, 16)
        .with_shaping(crate::ui::widgets::ShapingPolicy::Simple);
    assert!(!simple_tf.supports_complex_shaping());
    assert!(!simple_tf.has_kerning());

    let req_tf = super::super::FontTypeface::new(&plain_font, 16)
        .with_shaping(crate::ui::widgets::ShapingPolicy::Required);
    assert!(!req_tf.covers("A").unwrap());
}
