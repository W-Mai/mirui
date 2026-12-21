use super::*;

#[test]
fn profiles_match_the_published_resource_bounds() {
    let embedded = PayloadLimits::EMBEDDED;
    assert_eq!(embedded.max_decoded_bytes(), 131_072);
    assert_eq!(embedded.max_raster_groups(), 1_024);
    assert_eq!(embedded.max_raster_units(), 65_535);
    assert_eq!(embedded.max_raster_work(), 16_777_216);
    assert_eq!(embedded.max_font_glyphs(), 4_096);
    assert_eq!(embedded.max_font_cmap_entries(), 16_384);
    assert_eq!(embedded.max_font_representations(), 64);
    assert_eq!(embedded.max_font_shaping_bytes(), 524_288);
    assert_eq!(embedded.max_scene_ops(), 4_096);
    assert_eq!(embedded.max_positioned_glyphs(), 65_535);
    assert_eq!(embedded.max_path_commands(), 16_384);
    assert_eq!(embedded.max_gradient_stops(), 4_096);
    assert_eq!(embedded.max_dash_elements(), 4_096);
    assert_eq!(embedded.max_string_bytes(), 65_536);
    assert_eq!(embedded.max_meta_entries(), 1_024);
    assert_eq!(embedded.max_meta_bytes(), 65_536);
    assert_eq!(embedded.max_frame_records(), 4_096);
    assert_eq!(embedded.max_palette_colors(), 256);

    let host = PayloadLimits::HOST;
    assert_eq!(host.max_decoded_bytes(), 67_108_864);
    assert_eq!(host.max_raster_groups(), 65_535);
    assert_eq!(host.max_raster_units(), 16_777_216);
    assert_eq!(host.max_raster_work(), 1_073_741_824);
    assert_eq!(host.max_font_glyphs(), 65_535);
    assert_eq!(host.max_font_cmap_entries(), 1_000_000);
    assert_eq!(host.max_font_representations(), 1_024);
    assert_eq!(host.max_font_shaping_bytes(), 67_108_864);
    assert_eq!(host.max_scene_ops(), 1_000_000);
    assert_eq!(host.max_positioned_glyphs(), 16_777_216);
    assert_eq!(host.max_path_commands(), 4_000_000);
    assert_eq!(host.max_gradient_stops(), 1_000_000);
    assert_eq!(host.max_dash_elements(), 1_000_000);
    assert_eq!(host.max_string_bytes(), 16_777_216);
    assert_eq!(host.max_meta_entries(), 65_535);
    assert_eq!(host.max_meta_bytes(), 67_108_864);
    assert_eq!(host.max_frame_records(), 65_535);
    assert_eq!(host.max_palette_colors(), 1_000_000);
}

#[test]
fn default_is_the_embedded_profile() {
    assert_eq!(PayloadLimits::new(), PayloadLimits::EMBEDDED);
    assert_eq!(PayloadLimits::default(), PayloadLimits::EMBEDDED);
}

#[test]
fn custom_profile_builders_cover_every_bound_and_accept_zero() {
    let limits = PayloadLimits::HOST
        .with_max_decoded_bytes(0)
        .with_max_raster_groups(0)
        .with_max_raster_units(0)
        .with_max_raster_work(0)
        .with_max_font_glyphs(1)
        .with_max_font_cmap_entries(11)
        .with_max_font_representations(0)
        .with_max_font_shaping_bytes(12)
        .with_max_scene_ops(2)
        .with_max_path_commands(3)
        .with_max_gradient_stops(4)
        .with_max_dash_elements(5)
        .with_max_string_bytes(6)
        .with_max_meta_entries(7)
        .with_max_meta_bytes(8)
        .with_max_frame_records(9)
        .with_max_palette_colors(10);

    assert_eq!(limits.max_decoded_bytes(), 0);
    assert_eq!(limits.max_raster_groups(), 0);
    assert_eq!(limits.max_raster_units(), 0);
    assert_eq!(limits.max_raster_work(), 0);
    assert_eq!(limits.max_font_glyphs(), 1);
    assert_eq!(limits.max_font_cmap_entries(), 11);
    assert_eq!(limits.max_font_representations(), 0);
    assert_eq!(limits.max_font_shaping_bytes(), 12);
    assert_eq!(limits.max_scene_ops(), 2);
    assert_eq!(limits.max_path_commands(), 3);
    assert_eq!(limits.max_gradient_stops(), 4);
    assert_eq!(limits.max_dash_elements(), 5);
    assert_eq!(limits.max_string_bytes(), 6);
    assert_eq!(limits.max_meta_entries(), 7);
    assert_eq!(limits.max_meta_bytes(), 8);
    assert_eq!(limits.max_frame_records(), 9);
    assert_eq!(limits.max_palette_colors(), 10);
}
