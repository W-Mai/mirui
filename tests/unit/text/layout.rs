use super::*;
use core::cell::Cell;
use textflow::shaping::{FontAccessError, FontId, FontMetrics, GlyphId, GlyphSource};

struct Source;

impl GlyphSource for Source {
    fn id(&self) -> FontId {
        FontId::new(1)
    }

    fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
        Ok(FontMetrics::default())
    }

    fn glyph_for(&self, character: char) -> Result<Option<GlyphId>, FontAccessError> {
        Ok(Some(GlyphId::new(character as u16)))
    }

    fn glyph_advance(&self, _glyph: GlyphId) -> Result<FlowPoint, FontAccessError> {
        Ok(FlowPoint { x: 256, y: 0 })
    }
}

struct CountingSource {
    glyph_queries: Cell<usize>,
}

impl GlyphSource for CountingSource {
    fn id(&self) -> FontId {
        FontId::new(2)
    }

    fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
        Ok(FontMetrics::default())
    }

    fn glyph_for(&self, character: char) -> Result<Option<GlyphId>, FontAccessError> {
        self.glyph_queries.set(self.glyph_queries.get() + 1);
        Ok(Some(GlyphId::new(character as u16)))
    }

    fn glyph_advance(&self, _glyph: GlyphId) -> Result<FlowPoint, FontAccessError> {
        Ok(FlowPoint { x: 256, y: 0 })
    }
}

fn request<'a>(text: &'a str, width: i32) -> TextLayoutRequest<'a> {
    TextLayoutRequest {
        text,
        max_width: width,
        width: (width != i32::MAX).then_some(width),
        max_lines: usize::MAX,
        line_height: 256,
        baseline: 192,
        direction: BaseDirection::Auto,
        wrap: WrapMode::WordOrGrapheme,
        alignment: Alignment::Start,
        overflow: Overflow::Clip,
        spacing: TextSpacing::default(),
        features: &[],
        line_widths: None,
    }
}

#[test]
fn frame_arena_reuses_capacity_and_invalidates_handles() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let handle = cache.layout(request("ab cd", 3 * 256), &typefaces).unwrap();
    let resident = cache.resident_bytes();
    let layout = cache.get(handle).unwrap();
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(layout.measure().height, Fixed::from_int(2));
    cache.begin_frame();
    assert!(cache.get(handle).is_none());
    assert_eq!(cache.resident_bytes(), resident);
}

#[test]
fn cached_layout_keeps_its_stable_handle_across_frames() {
    let source = CountingSource {
        glyph_queries: Cell::new(0),
    };
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let first = cache
        .layout_cached(7, 11, request("persistent", i32::MAX), &typefaces)
        .unwrap();
    let resident = cache.resident_bytes();
    let glyph_queries = source.glyph_queries.get();

    cache.begin_frame();
    let second = cache
        .layout_cached(7, 11, request("persistent", i32::MAX), &typefaces)
        .unwrap();

    assert_eq!(second, first);
    assert_eq!(cache.get(second).unwrap().glyphs().len(), 10);
    assert_eq!(cache.resident_bytes(), resident);
    assert_eq!(source.glyph_queries.get(), glyph_queries);
}

#[test]
fn raster_ink_follows_layout_lifetime_and_physical_scale() {
    let source = CountingSource {
        glyph_queries: Cell::new(0),
    };
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let handle = cache
        .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
        .unwrap();
    let resident = cache.resident_bytes();
    let first = Rect::new(-1, -2, 8, 9);
    let other = Rect::new(-2, -3, 17, 19);
    let lookup = |cache: &TextLayoutCache, handle, scale, value| {
        cache
            .raster_ink(handle, scale, |_| value)
            .map(|(_, ink)| ink)
    };
    assert_eq!(lookup(&cache, handle, Fixed::ZERO, Some(first)), None);
    assert_eq!(lookup(&cache, handle, Fixed::ONE, Some(first)), Some(first));
    cache.begin_frame();
    assert_eq!(lookup(&cache, handle, Fixed::ONE, None), Some(first));
    assert_eq!(lookup(&cache, handle, Fixed::HALF, None), None);
    assert_eq!(lookup(&cache, handle, Fixed::ONE, None), Some(first));
    assert_eq!(
        lookup(&cache, handle, Fixed::HALF, Some(other)),
        Some(other)
    );
    assert_eq!(cache.resident_bytes(), resident);

    cache.begin_frame();
    let new = cache
        .layout_cached(7, 12, request("new", i32::MAX), &typefaces)
        .unwrap();
    assert_eq!(handle.slot, new.slot);
    assert_ne!(handle.generation, new.generation);
    assert_eq!(lookup(&cache, handle, Fixed::HALF, Some(other)), None);
    assert_eq!(
        lookup(&cache, new, Fixed::HALF, Some(Rect::ZERO)),
        Some(Rect::ZERO)
    );
    assert_eq!(lookup(&cache, new, Fixed::HALF, None), Some(Rect::ZERO));
}

#[test]
fn exhausted_layout_slot_is_not_reused() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    cache
        .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
        .unwrap();
    cache.slot_generations[0] = u32::MAX - 1;
    let exhausted = cache
        .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
        .unwrap();

    cache.begin_frame();
    cache.begin_frame();
    let replacement = cache
        .layout_cached(7, 11, request("new", i32::MAX), &typefaces)
        .unwrap();

    assert_eq!(cache.slot_generations[0], u32::MAX);
    assert_eq!(replacement.slot, 1);
    assert!(cache.get(exhausted).is_none());
    assert!(cache.get(replacement).is_some());
}

#[test]
fn cached_layout_invalidates_on_font_revision_changes() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let first = cache
        .layout_cached(7, 11, request("revision", i32::MAX), &typefaces)
        .unwrap();
    let changed = cache
        .layout_cached(7, 12, request("revision", i32::MAX), &typefaces)
        .unwrap();

    assert_ne!(changed, first);
    assert_eq!(cache.entries.iter().flatten().count(), 2);
}

#[test]
fn cached_layout_includes_per_line_widths_in_its_key() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let first_widths = [2 * 256, 256];
    let second_widths = [256, 2 * 256];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut first_request = request("abc", i32::MAX);
    first_request.line_widths = Some(&first_widths);
    let first = cache
        .layout_cached(7, 11, first_request, &typefaces)
        .unwrap();
    let mut second_request = request("abc", i32::MAX);
    second_request.line_widths = Some(&second_widths);
    let second = cache
        .layout_cached(7, 11, second_request, &typefaces)
        .unwrap();

    assert_ne!(second, first);
    assert_eq!(cache.get(first).unwrap().lines()[0].advance(), 2 * 256);
    assert_eq!(cache.get(second).unwrap().lines()[0].advance(), 256);
}

#[test]
fn stale_layouts_compact_without_invalidating_live_slots() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let first = cache
        .layout_cached(1, 1, request("a", i32::MAX), &typefaces)
        .unwrap();
    let stale = cache
        .layout_cached(2, 1, request("bb", i32::MAX), &typefaces)
        .unwrap();
    let third = cache
        .layout_cached(3, 1, request("ccc", i32::MAX), &typefaces)
        .unwrap();

    cache.begin_frame();
    assert_eq!(
        cache
            .layout_cached(1, 1, request("a", i32::MAX), &typefaces)
            .unwrap(),
        first
    );
    assert_eq!(
        cache
            .layout_cached(3, 1, request("ccc", i32::MAX), &typefaces)
            .unwrap(),
        third
    );
    cache.begin_frame();

    assert!(cache.get(stale).is_none());
    assert_eq!(cache.get(first).unwrap().glyphs().len(), 1);
    assert_eq!(cache.get(third).unwrap().glyphs().len(), 3);
    let reused = cache
        .layout_cached(4, 1, request("dddd", i32::MAX), &typefaces)
        .unwrap();
    assert_eq!(reused.slot, stale.slot);
    assert_ne!(reused.generation, stale.generation);
    assert_eq!(cache.get(reused).unwrap().glyphs().len(), 4);
}

#[test]
fn owner_filter_retires_layouts_and_measurements_together() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame_with_owner_filter(|_| true);
    let kept = cache
        .layout_cached(1, 1, request("keep", i32::MAX), &typefaces)
        .unwrap();
    let retired = cache
        .layout_cached(2, 1, request("retire", i32::MAX), &typefaces)
        .unwrap();
    cache
        .measure_cached(1, 1, request("keep", i32::MAX), &typefaces)
        .unwrap();
    cache
        .measure_cached(2, 1, request("retire", i32::MAX), &typefaces)
        .unwrap();
    let resident = cache.resident_bytes();

    cache.begin_frame_with_owner_filter(|owner| owner == 1);

    assert!(cache.get(kept).is_some());
    assert!(cache.get(retired).is_none());
    assert_eq!(cache.measurements.len(), 1);
    assert_eq!(cache.measurements[0].key.owner, 1);
    assert_eq!(cache.resident_bytes(), resident);
}

#[test]
fn measurement_cache_invalidates_on_constraint_changes() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let first = cache
        .measure_cached(5, 9, request("ab cd", 3 * 256), &typefaces)
        .unwrap();
    assert_eq!(cache.measurements.len(), 1);

    let repeated = cache
        .measure_cached(5, 9, request("ab cd", 3 * 256), &typefaces)
        .unwrap();
    let changed = cache
        .measure_cached(5, 9, request("ab cd", 5 * 256), &typefaces)
        .unwrap();

    assert_eq!(repeated, first);
    assert_ne!(changed, first);
    assert_eq!(cache.measurements.len(), 2);
}

#[test]
fn measurement_does_not_commit_output_ranges() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    let measure = cache.measure(request("abc", i32::MAX), &typefaces).unwrap();
    assert_eq!(measure.width, Fixed::from_int(3));
    assert!(cache.entries.is_empty());
    assert!(cache.lines.is_empty());
    assert!(cache.glyphs.is_empty());
}

#[test]
fn empty_measurement_keeps_pipeline_storage_empty() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();

    assert_eq!(
        cache.measure(request("", i32::MAX), &typefaces).unwrap(),
        TextMeasure::default()
    );
    assert_eq!(cache.resident_bytes(), 0);
}

#[test]
fn budget_failure_precedes_unbounded_growth() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::new(TextLayoutLimits::EMBEDDED.with_cache_bytes(64));
    cache.begin_frame();
    assert!(matches!(
        cache.layout(request("a paragraph that cannot fit", 4 * 256), &typefaces,),
        Err(TextLayoutError::CacheBudget { .. })
    ));
    assert!(cache.resident_bytes() <= cache.limits().cache_bytes);
}

#[test]
fn max_lines_limits_retained_output_and_measurement() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut limited = request("ab cd ef", 2 * 256);
    limited.max_lines = 2;
    let handle = cache.layout(limited, &typefaces).unwrap();
    let layout = cache.get(handle).unwrap();
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(layout.measure().height, Fixed::from_int(2));
    assert_eq!(layout.runs().len(), 2);
    assert_eq!(layout.glyphs().len(), 3);
}

#[test]
fn ellipsis_is_part_of_the_retained_glyph_layout() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut limited = request("ab cd", 3 * 256);
    limited.max_lines = 1;
    limited.overflow = Overflow::Ellipsis;
    let handle = cache.layout(limited, &typefaces).unwrap();
    let layout = cache.get(handle).unwrap();

    assert_eq!(layout.lines().len(), 1);
    assert_eq!(layout.lines()[0].text().end, 2);
    assert_eq!(layout.glyphs().len(), 3);
    assert_eq!(
        layout.glyphs()[2].glyph_id(),
        GlyphId::new('\u{2026}' as u16)
    );
    assert_eq!(layout.carets().len(), 3);
    assert_eq!(layout.measure().width, Fixed::from_int(3));
}

#[test]
fn wrap_mode_changes_the_selected_line_boundary() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];

    let first_line_end = |wrap| {
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut request = request("ab cd", 4 * 256);
        request.wrap = wrap;
        let handle = cache.layout(request, &typefaces).unwrap();
        cache.get(handle).unwrap().lines()[0].text().end
    };

    assert_eq!(first_line_end(WrapMode::Word), 3);
    assert_eq!(first_line_end(WrapMode::Grapheme), 4);

    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut request = request("ab cd", 4 * 256);
    request.wrap = WrapMode::NoWrap;
    let handle = cache.layout(request, &typefaces).unwrap();
    assert_eq!(cache.get(handle).unwrap().lines().len(), 1);
}

#[test]
fn spacing_participates_in_measurement_and_glyph_positions() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut request = request("ab c", i32::MAX);
    request.wrap = WrapMode::NoWrap;
    request.spacing = TextSpacing {
        letter: 256,
        word: 2 * 256,
    };
    let handle = cache.layout(request, &typefaces).unwrap();
    let layout = cache.get(handle).unwrap();

    assert_eq!(layout.measure().width, Fixed::from_int(9));
    assert_eq!(layout.glyphs()[1].origin.x, 2 * 256);
    assert_eq!(layout.glyphs()[2].origin.x, 4 * 256);
    assert_eq!(layout.glyphs()[3].origin.x, 8 * 256);
}

#[test]
fn alignment_is_retained_in_authoritative_positions() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    let mut request = request("ab", 10 * 256);
    request.wrap = WrapMode::NoWrap;
    request.alignment = Alignment::Center;
    let handle = cache.layout(request, &typefaces).unwrap();
    let layout = cache.get(handle).unwrap();

    assert_eq!(layout.lines()[0].origin().x, 4 * 256);
    assert_eq!(layout.glyphs()[0].origin.x, 4 * 256);
    assert_eq!(layout.carets()[0].position.x, 4 * 256);
    assert_eq!(layout.measure().width, Fixed::from_int(2));
}

#[test]
fn bounded_cache_keeps_same_frame_layouts_and_memory_warning_capacity() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let capacity = TextLayoutCapacity {
        layout_slots: 2,
        measurements: 2,
        lines: 8,
        runs: 8,
        glyphs: 32,
        carets: 32,
        workspace: WorkspaceCapacity {
            runs: 8,
            glyphs: 16,
            scratch_glyphs: 16,
            lines: 8,
        },
    };
    let mut cache = TextLayoutCache::try_new_bounded(
        TextLayoutLimits::HOST.with_cache_bytes(64 * 1024),
        capacity,
    )
    .unwrap();
    let resident = cache.resident_bytes();
    let (first, second) = {
        cache.begin_frame();
        let first = cache
            .layout_cached(1, 0, request("AB", 16 * 256), &typefaces)
            .unwrap();
        let second = cache
            .layout_cached(2, 0, request("CD", 16 * 256), &typefaces)
            .unwrap();
        assert_eq!(cache.get(first).unwrap().glyphs().len(), 2);
        assert_eq!(cache.get(second).unwrap().glyphs().len(), 2);
        assert_eq!(
            cache.layout_cached(3, 0, request("EF", 16 * 256), &typefaces),
            Err(TextLayoutError::Capacity {
                buffer: TextLayoutBuffer::LayoutSlots,
                required: 3,
                capacity: 2,
            })
        );
        assert_eq!(cache.resident_bytes(), resident);
        (first, second)
    };
    cache.trim_memory();
    assert_eq!(cache.bounded_capacity, Some(capacity));
    assert_eq!(cache.resident_bytes(), resident);
    assert!(cache.get(first).is_some());
    assert!(cache.get(second).is_some());
}

#[test]
fn unbounded_cache_trim_releases_storage_and_preserves_limits() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let limits = TextLayoutLimits::HOST.with_cache_bytes(64 * 1024);
    let mut cache = TextLayoutCache::new(limits);
    cache.begin_frame();
    let handle = cache
        .layout_cached(1, 0, request("AB", 16 * 256), &typefaces)
        .unwrap();
    assert!(cache.resident_bytes() > 0);

    cache.trim_memory();

    assert_eq!(cache.limits(), limits);
    assert_eq!(cache.bounded_capacity(), None);
    assert_eq!(cache.resident_bytes(), 0);
    assert!(cache.get(handle).is_none());
}

#[test]
fn bounded_output_uses_actual_visible_line_count() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::try_new_bounded(
        TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
        TextLayoutCapacity {
            layout_slots: 1,
            measurements: 1,
            lines: 1,
            runs: 1,
            glyphs: 1,
            carets: 2,
            workspace: WorkspaceCapacity {
                runs: 4,
                glyphs: 4,
                scratch_glyphs: 4,
                lines: 4,
            },
        },
    )
    .unwrap();
    cache.begin_frame();
    let handle = cache
        .layout_cached(1, 0, request("A", 16 * 256), &typefaces)
        .unwrap();
    assert_eq!(cache.get(handle).unwrap().lines().len(), 1);
    assert_eq!(cache.get(handle).unwrap().glyphs().len(), 1);
}

#[test]
fn bounded_output_reports_actual_glyph_overflow_after_clamped_estimate() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::try_new_bounded(
        TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
        TextLayoutCapacity {
            layout_slots: 1,
            measurements: 1,
            lines: 2,
            runs: 2,
            glyphs: 1,
            carets: 4,
            workspace: WorkspaceCapacity {
                runs: 4,
                glyphs: 4,
                scratch_glyphs: 4,
                lines: 4,
            },
        },
    )
    .unwrap();
    cache.begin_frame();
    assert_eq!(
        cache.layout_cached(1, 0, request("AB", 16 * 256), &typefaces),
        Err(TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::Glyphs,
            required: 2,
            capacity: 1,
        })
    );
    let handle = cache
        .layout_cached(1, 0, request("A", 16 * 256), &typefaces)
        .unwrap();
    assert_eq!(cache.get(handle).unwrap().glyphs().len(), 1);
}

#[test]
fn bounded_workspace_overflow_identifies_its_declared_buffer() {
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::try_new_bounded(
        TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
        TextLayoutCapacity {
            layout_slots: 1,
            measurements: 1,
            lines: 4,
            runs: 4,
            glyphs: 8,
            carets: 8,
            workspace: WorkspaceCapacity {
                runs: 4,
                glyphs: 1,
                scratch_glyphs: 4,
                lines: 4,
            },
        },
    )
    .unwrap();
    cache.begin_frame();
    assert_eq!(
        cache.layout_cached(1, 0, request("AB", 16 * 256), &typefaces),
        Err(TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::WorkspaceGlyphs,
            required: 2,
            capacity: 1,
        })
    );
}

#[test]
fn staged_unconstrained_measure_promotes_bit_exact_and_reclaims_unpromotable() {
    let cases: &[(&str, Alignment, BaseDirection, Overflow, i32, bool)] = &[
        (
            "46",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            2 * 256,
            true,
        ),
        (
            "46",
            Alignment::Center,
            BaseDirection::Auto,
            Overflow::Clip,
            2 * 256,
            true,
        ),
        (
            "46",
            Alignment::End,
            BaseDirection::Auto,
            Overflow::Clip,
            2 * 256,
            true,
        ),
        (
            "46",
            Alignment::Justify,
            BaseDirection::Auto,
            Overflow::Clip,
            2 * 256,
            true,
        ),
        (
            "46",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            6 * 256,
            true,
        ),
        (
            "46",
            Alignment::Center,
            BaseDirection::Auto,
            Overflow::Clip,
            6 * 256,
            false,
        ),
        (
            "46",
            Alignment::End,
            BaseDirection::Auto,
            Overflow::Clip,
            6 * 256,
            false,
        ),
        (
            "ab cd",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            3 * 256,
            false,
        ),
        (
            "abcd",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Ellipsis,
            2 * 256,
            false,
        ),
        (
            "",
            Alignment::Center,
            BaseDirection::Auto,
            Overflow::Clip,
            4 * 256,
            true,
        ),
        (
            "a\nb",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            4 * 256,
            false,
        ),
        (
            "\u{05d0}\u{05d1}",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            2 * 256,
            true,
        ),
        (
            "\u{05d0}\u{05d1}",
            Alignment::Start,
            BaseDirection::Auto,
            Overflow::Clip,
            6 * 256,
            false,
        ),
        (
            "\u{05d0}\u{05d1}",
            Alignment::End,
            BaseDirection::RightToLeft,
            Overflow::Clip,
            6 * 256,
            true,
        ),
    ];

    for &(text, alignment, direction, overflow, target_w, expect_promoted) in cases {
        let counting = CountingSource {
            glyph_queries: Cell::new(0),
        };
        let face = textflow::shaping::SimpleTypeface::new(&counting);
        let typefaces: [&dyn Typeface; 1] = [&face];

        let mut staged = TextLayoutCache::default();
        staged.begin_frame();
        let mut unconst = request(text, i32::MAX);
        unconst.width = None;
        unconst.alignment = alignment;
        unconst.direction = direction;
        unconst.overflow = overflow;
        staged.measure_cached(1, 7, unconst, &typefaces).unwrap();
        let queries_after_measure = counting.glyph_queries.get();

        let mut constrained = unconst;
        constrained.max_width = target_w;
        constrained.width = Some(target_w);
        let handle = staged.layout_cached(1, 7, constrained, &typefaces).unwrap();
        let queries_after_layout = counting.glyph_queries.get();
        if expect_promoted {
            assert_eq!(
                queries_after_layout, queries_after_measure,
                "expected single-pass promotion for ({text:?}, {alignment:?}, {direction:?}, w={target_w})"
            );
        } else if !text.is_empty() {
            assert!(
                queries_after_layout > queries_after_measure,
                "expected second layout when unpromotable for ({text:?}, {alignment:?}, {direction:?}, w={target_w})"
            );
        }

        let ref_source = CountingSource {
            glyph_queries: Cell::new(0),
        };
        let ref_face = textflow::shaping::SimpleTypeface::new(&ref_source);
        let ref_typefaces: [&dyn Typeface; 1] = [&ref_face];
        let mut reference = TextLayoutCache::default();
        reference.begin_frame();
        let ref_handle = reference
            .layout_cached(1, 7, constrained, &ref_typefaces)
            .unwrap();

        let got = staged.get(handle).unwrap();
        let want = reference.get(ref_handle).unwrap();
        assert_eq!(
            got.measure(),
            want.measure(),
            "measure mismatch on {text:?}"
        );
        assert_eq!(got.lines(), want.lines(), "lines mismatch on {text:?}");
        assert_eq!(got.runs(), want.runs(), "runs mismatch on {text:?}");
        assert_eq!(got.glyphs(), want.glyphs(), "glyphs mismatch on {text:?}");
        assert_eq!(got.carets(), want.carets(), "carets mismatch on {text:?}");
        // Verify unpromotable staged slots were reclaimed without leaking arena space.
        assert_eq!(
            staged.glyphs.len(),
            reference.glyphs.len(),
            "arena glyphs leaked on {text:?}"
        );
        assert_eq!(
            staged.entries.iter().filter(|e| e.is_some()).count(),
            1,
            "live layout slot count mismatch on {text:?}"
        );
    }

    // Verify `retire_owners` drops only targeted owners while keeping others intact.
    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();
    cache
        .measure_cached(1, 1, request("keep", i32::MAX), &typefaces)
        .unwrap();
    let kept = cache
        .layout_cached(1, 1, request("keep", 4 * 256), &typefaces)
        .unwrap();
    cache
        .measure_cached(2, 1, request("drop", i32::MAX), &typefaces)
        .unwrap();
    let dropped = cache
        .layout_cached(2, 1, request("drop", 4 * 256), &typefaces)
        .unwrap();
    cache.retire_owners(|owner| owner == 2);
    assert!(cache.get(kept).is_some());
    assert!(cache.get(dropped).is_none());
    assert!(cache.unique_measurement(1).is_some());
    assert!(cache.unique_measurement(2).is_none());
}

#[test]
fn tail_retirement_truncates_outputs_in_place_and_preserves_direct_staged_promotion() {
    struct Source;
    impl GlyphSource for Source {
        fn id(&self) -> FontId {
            FontId::new(1)
        }
        fn metrics(&self) -> Result<textflow::shaping::FontMetrics, FontAccessError> {
            Ok(textflow::shaping::FontMetrics {
                units_per_em: 8,
                ascender: 7 * 256,
                descender: -256,
                line_gap: 0,
            })
        }
        fn glyph_for(&self, ch: char) -> Result<Option<GlyphId>, FontAccessError> {
            Ok(Some(GlyphId::new(ch as u16)))
        }
        fn glyph_advance(&self, _: GlyphId) -> Result<FlowPoint, FontAccessError> {
            Ok(FlowPoint { x: 8 * 256, y: 0 })
        }
        fn notdef_glyph(&self) -> Result<Option<GlyphId>, FontAccessError> {
            Ok(Some(GlyphId::new(0)))
        }
    }

    let request = |text, width| TextLayoutRequest {
        text,
        max_width: width,
        width: (width != i32::MAX).then_some(width),
        line_widths: None,
        max_lines: usize::MAX,
        line_height: 8 * 256,
        baseline: 7 * 256,
        direction: BaseDirection::LeftToRight,
        wrap: WrapMode::Word,
        alignment: Alignment::Start,
        overflow: Overflow::Clip,
        spacing: TextSpacing::default(),
        features: &[],
    };

    let source = Source;
    let face = textflow::shaping::SimpleTypeface::new(&source);
    let typefaces: [&dyn Typeface; 1] = [&face];
    let mut cache = TextLayoutCache::default();
    cache.begin_frame();

    let static_handle = cache
        .layout_cached(1, 1, request("static", 64 * 256), &typefaces)
        .unwrap();
    let static_glyphs_len = cache.glyphs.len();
    let (m1, slot1) = cache
        .measure_cached_with_slot(2, 1, request("12", i32::MAX), &typefaces)
        .unwrap();
    assert!(slot1.is_some());
    let h1 = cache
        .promote_staged_or_layout_cached(slot1, 2, 1, request("12", 64 * 256), &typefaces)
        .unwrap();
    assert_eq!(cache.entry_measure(h1), Some(m1));
    assert_eq!(cache.glyphs.len(), static_glyphs_len + 2);

    // Retiring only the tail owner truncates directly back to `static_glyphs_len`
    // without renumbering the surviving entry's order or moving its slices.
    let order_before = cache.entries[static_handle.slot as usize]
        .as_ref()
        .unwrap()
        .order;
    cache.retire_owners(|owner| owner == 2);
    assert_eq!(cache.glyphs.len(), static_glyphs_len);
    assert_eq!(
        cache.entries[static_handle.slot as usize]
            .as_ref()
            .unwrap()
            .order,
        order_before
    );
    assert_eq!(cache.get(static_handle).unwrap().glyphs().len(), 6);

    // Re-populating and retiring the leading entry exercises the gap-compaction path.
    let (_, slot2) = cache
        .measure_cached_with_slot(2, 1, request("34", i32::MAX), &typefaces)
        .unwrap();
    let h2 = cache
        .promote_staged_or_layout_cached(slot2, 2, 1, request("34", 64 * 256), &typefaces)
        .unwrap();
    cache.retire_owners(|owner| owner == 1);
    assert!(cache.get(static_handle).is_none());
    assert_eq!(cache.glyphs.len(), 2);
    assert_eq!(cache.get(h2).unwrap().glyphs().len(), 2);
}
