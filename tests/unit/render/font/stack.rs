use super::*;
use crate::render::font::default_font_manager;
use alloc::borrow::Cow;

#[test]
fn resolved_stack_validates_capacity_before_an_optional_manager() {
    static FALLBACKS: &[FontToken] = &[FontToken::Heading];
    let stack = FontStack::default().with_fallbacks(Cow::Borrowed(FALLBACKS));
    let result = ResolvedFontStack::resolve(None, &stack, None, 1);
    assert!(matches!(
        result,
        Err(FontStackCapacityError {
            required: 2,
            limit: 1
        })
    ));
    assert!(
        ResolvedFontStack::resolve(None, &stack, None, 2)
            .unwrap()
            .is_none()
    );
    let manager = default_font_manager();
    manager.prefetch(FontToken::Default.cache_key());
    manager.prefetch(FontToken::Heading.cache_key());
    for _ in 0..2 {
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                let fonts = ResolvedFontStack::resolve(Some(&manager), &stack, Some(14), 2)
                    .unwrap()
                    .unwrap();
                assert_eq!(fonts.len, 2);
                assert_eq!(fonts.ppem, 14);
                assert_eq!(
                    fonts
                        .for_paint()
                        .font(fonts.primary().face_id())
                        .unwrap()
                        .size,
                    14
                );
            }),
            0
        );
    }
}

#[test]
fn resolving_a_stack_for_layout_never_copies_owned_family_names() {
    let manager = default_font_manager();
    let stack = FontStack::new(FontToken::Heading);
    for (token, family) in [
        (FontToken::Heading, "Document"),
        (FontToken::FALLBACK, "Symbols"),
    ] {
        manager.add_static(
            token,
            Font {
                family: Cow::Owned(alloc::string::String::from(family)),
                ..Font::default()
            },
        );
    }
    let resolve = || {
        ResolvedFontStack::resolve(Some(&manager), &stack, Some(14), 2)
            .unwrap()
            .unwrap()
    };
    let warm = resolve();
    let id = warm.primary().face_id();
    let glyph = textflow::shaping::PositionedGlyph::new(
        warm.primary().map_char('A').unwrap(),
        textflow::shaping::FlowPoint::default(),
    );
    let count = crate::test_support::tracked_allocations(|| {
        let fonts = resolve();
        assert_eq!(fonts.len, 2);
        assert_eq!(fonts.ppem, 14);
        let bounds = fonts
            .raster_run_ink(id, Point::ZERO, &[glyph], Fixed::ONE)
            .unwrap();
        assert_eq!(bounds.w, Fixed::from_int(16));
        fonts.with_typefaces(None, crate::ui::widgets::ShapingPolicy::Auto, |faces| {
            assert_eq!(faces.len(), 2);
        });
    });
    assert_eq!(count, 0);
}

#[test]
fn paint_borrows_native_sizes_and_reuses_one_override_per_face() {
    let manager = default_font_manager();
    let stack = FontStack::new(FontToken::Heading);
    manager.add_static(
        FontToken::Heading,
        Font {
            family: Cow::Owned(alloc::string::String::from("Document")),
            ..Font::default()
        },
    );
    let resolve = |ppem| {
        ResolvedFontStack::resolve(Some(&manager), &stack, ppem, 2)
            .unwrap()
            .unwrap()
    };
    let native = resolve(None);
    let id = native.primary().face_id();
    let count = crate::test_support::tracked_allocations(|| {
        let mut paint = native.for_paint();
        assert!(core::ptr::eq(paint.font(id).unwrap(), native.primary()));
    });
    assert_eq!(count, 0);

    let scaled = resolve(Some(14));
    let mut paint = scaled.for_paint();
    let font = paint.font(id).unwrap();
    assert_eq!(font.size, 14);
    assert_eq!(font.family, "Document");
    assert_eq!(font.storage_identity(), native.primary().storage_identity());
    let count = crate::test_support::tracked_allocations(|| {
        for _ in 0..4 {
            assert_eq!(paint.font(id).unwrap().size, 14);
        }
    });
    assert_eq!(count, 0);
    assert_eq!(native.primary().size, 8);
}

#[test]
fn registered_fallback_face_closes_every_stack() {
    let manager = default_font_manager();
    let plain = ResolvedFontStack::resolve(Some(&manager), &FontStack::default(), None, 4)
        .unwrap()
        .unwrap();
    assert_eq!(plain.len, 1);

    manager.add_static(
        FontToken::FALLBACK,
        Font::from_mirx(
            "backing",
            20,
            include_bytes!("../../../../src/gallery/demos/assets/play_pixel.mirx"),
        )
        .unwrap(),
    );
    let backed = ResolvedFontStack::resolve(Some(&manager), &FontStack::default(), Some(14), 4)
        .unwrap()
        .unwrap();
    assert_eq!(backed.len, 2);
    let last = backed.fonts[1].as_ref().unwrap();
    assert_eq!((last.family.as_ref(), last.size), ("backing", 20));
    let mut paint = backed.for_paint();
    let face = paint.font(last.face_id()).unwrap();
    assert_eq!((face.family.as_ref(), face.size), ("backing", 14));

    let named = FontStack::default().with_fallbacks(&[FontToken::FALLBACK][..]);
    let named = ResolvedFontStack::resolve(Some(&manager), &named, None, 4)
        .unwrap()
        .unwrap();
    assert_eq!(named.len, 2);
    let full = ResolvedFontStack::resolve(Some(&manager), &FontStack::default(), None, 1)
        .unwrap()
        .unwrap();
    assert_eq!(full.len, 1);
}

#[test]
fn stack_cache_reuses_entries_zero_alloc_and_invalidates_on_manager_changes() {
    let manager = default_font_manager();
    let mut cache = ResolvedFontStackCache::new();
    let default_stack = FontStack::default();

    let first = cache
        .resolve(Some(&manager), &default_stack, Some(14), 4)
        .unwrap()
        .unwrap();
    assert_eq!(first.len, 1);
    assert_eq!(first.ppem, 14);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            let hit = cache
                .resolve(Some(&manager), &default_stack, Some(14), 4)
                .unwrap()
                .unwrap();
            assert_eq!(hit.len, 1);
            assert_eq!(hit.ppem, 14);
            hit.with_typefaces(None, crate::ui::widgets::ShapingPolicy::Auto, |faces| {
                assert_eq!(faces.len(), 1);
            });
        }),
        0
    );

    // Adding a FALLBACK face bumps manager revision and invalidates cached stacks.
    manager.add_static(
        FontToken::FALLBACK,
        Font {
            family: Cow::Borrowed("backing"),
            size: 20,
            ..Font::default()
        },
    );
    let backed = cache
        .resolve(Some(&manager), &default_stack, Some(14), 4)
        .unwrap()
        .unwrap();
    assert_eq!(backed.len, 2);
    assert_eq!(backed.fonts[1].as_ref().unwrap().family.as_ref(), "backing");

    // limit == 1 must not reuse the allow_backing=true cached slot.
    let single = cache
        .resolve(Some(&manager), &default_stack, Some(14), 1)
        .unwrap()
        .unwrap();
    assert_eq!(single.len, 1);

    // Layer overlay and layer drop both invalidate the cached resolution.
    {
        let _layer = manager.overlay(
            FontToken::Default.cache_key(),
            Font {
                family: Cow::Borrowed("overlaid"),
                size: 16,
                ..Font::default()
            },
        );
        let overlaid = cache
            .resolve(Some(&manager), &default_stack, None, 4)
            .unwrap()
            .unwrap();
        assert_eq!(overlaid.primary().family.as_ref(), "overlaid");
        assert_eq!(overlaid.ppem, 16);
    }
    let restored = cache
        .resolve(Some(&manager), &default_stack, None, 4)
        .unwrap()
        .unwrap();
    assert_eq!(restored.primary().family.as_ref(), "default");

    // Swapping to a brand-new manager cannot alias the previous manager's slots.
    let other = default_font_manager();
    other.set_fallback(Font {
        family: Cow::Borrowed("other"),
        size: 12,
        ..Font::default()
    });
    let switched = cache
        .resolve(Some(&other), &default_stack, None, 4)
        .unwrap()
        .unwrap();
    assert_eq!(switched.primary().family.as_ref(), "other");
    assert_eq!(switched.ppem, 12);
}

#[test]
fn with_glyph_sources_covers_single_and_multi_face_stacks_without_allocations() {
    let manager = default_font_manager();
    let single = ResolvedFontStack::resolve(Some(&manager), &FontStack::default(), Some(12), 4)
        .unwrap()
        .unwrap();
    assert_eq!(single.len(), 1);

    manager.add_static(
        FontToken::FALLBACK,
        Font::from_mirx(
            "backing",
            20,
            include_bytes!("../../../../src/gallery/demos/assets/play_pixel.mirx"),
        )
        .unwrap(),
    );
    let multi = ResolvedFontStack::resolve(Some(&manager), &FontStack::default(), Some(12), 4)
        .unwrap()
        .unwrap();
    assert_eq!(multi.len(), 2);

    let allocs = crate::test_support::tracked_allocations(|| {
        single.with_glyph_sources(crate::ui::widgets::ShapingPolicy::Auto, |sources| {
            assert_eq!(sources.len(), 1);
            assert_eq!(sources[0].id(), single.primary().face_id());
            assert!(sources[0].notdef_glyph().unwrap().is_some());
        });
        multi.with_glyph_sources(crate::ui::widgets::ShapingPolicy::Simple, |sources| {
            assert_eq!(sources.len(), 2);
            assert!(!sources[0].has_kerning());
            assert!(!sources[1].has_kerning());
        });
    });
    assert_eq!(allocs, 0);
}
