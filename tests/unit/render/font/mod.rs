use super::*;

#[test]
fn raster_pixel_geometry_preserves_fractional_origin_and_negative_bearing() {
    use textflow::shaping::{FlowPoint, PositionedGlyph};

    let first = FlowPoint { x: 256, y: 512 };
    let glyph = PositionedGlyph::new(GlyphId::new(65), FlowPoint { x: 640, y: 384 });
    let scale = Fixed::from_ratio(3, 2);
    let allocations = crate::test_support::tracked_allocations(|| {
        let origin = raster_glyph_origin(
            Point {
                x: Fixed::from_ratio(-1, 2),
                y: Fixed::from_ratio(11, 4),
            },
            first,
            &glyph,
            Fixed::from_ratio(11, 2),
            scale,
        )
        .unwrap();
        assert_eq!(origin, Point::new(Fixed::from_ratio(5, 4), 9));
        assert_eq!(
            raster_glyph_rect(
                origin,
                Point {
                    x: Fixed::from_ratio(-3, 2),
                    y: Fixed::from_ratio(7, 2),
                },
                ::mirx::image::Region::new(0, 0, 3, 5).unwrap(),
                8,
                8,
                scale,
            ),
            (-2, 4, 5, 8)
        );
        assert!(
            raster_glyph_origin(
                Point::ZERO,
                FlowPoint { x: i32::MIN, y: 0 },
                &glyph,
                Fixed::ONE,
                scale,
            )
            .is_none()
        );
    });
    assert_eq!(allocations, 0);
}

#[test]
fn positioned_raster_preserves_baseline_offsets_and_representation_scale() {
    use textflow::shaping::{FlowPoint, PositionedGlyph};

    let font = Font::default();
    let mut raster = font
        .provider()
        .raster(font.map_char('A').unwrap(), 8, 8)
        .unwrap();
    raster.offset_x = Fixed::from_int(-2);
    raster.offset_y = Fixed::from_int(5);
    let first = FlowPoint {
        x: 10 * 256,
        y: 20 * 256,
    };
    let glyph = PositionedGlyph::new(
        GlyphId::new(65),
        FlowPoint {
            x: 13 * 256,
            y: 24 * 256,
        },
    )
    .with_offset(FlowPoint { x: 128, y: -64 });
    let transform = Transform::translate(Fixed::from_int(2), Fixed::from_int(-3));
    let expected = RasterQuad {
        rect: Rect {
            x: Fixed::from_ratio(17, 2),
            y: Fixed::from_ratio(75, 4),
            w: Fixed::from_int(12),
            h: Fixed::from_int(12),
        },
        transform,
    };
    let allocations = crate::test_support::tracked_allocations(|| {
        let quad = raster
            .positioned_quad(
                Point::new(7, 11),
                first,
                &glyph,
                12,
                Fixed::from_int(9),
                transform,
            )
            .unwrap();
        assert_eq!(quad, expected);
        let posed = raster
            .posed_quad(
                Point::new(7, 20),
                textflow::placement::GlyphFrame {
                    local_origin: FlowPoint {
                        x: 3 * 256 + 128,
                        y: 4 * 256 - 64,
                    },
                    unit_tangent: FlowPoint { x: 256, y: 0 },
                },
                12,
                transform,
            )
            .unwrap();
        assert_eq!(
            quad.transform.apply_rect(quad.rect),
            posed.transform.apply_rect(posed.rect)
        );
    });
    assert_eq!(allocations, 0);
}

#[test]
fn raster_geometry_rejects_missing_ink_and_position_overflow() {
    use textflow::shaping::{FlowPoint, PositionedGlyph};

    let font = Font::default();
    let mut raster = font
        .provider()
        .raster(font.map_char('A').unwrap(), 8, 8)
        .unwrap();
    let quad = |raster: RasterGlyph<'_>, first, glyph: PositionedGlyph| {
        raster.positioned_quad(
            Point::ZERO,
            first,
            &glyph,
            8,
            Fixed::ONE,
            Transform::IDENTITY,
        )
    };
    let origin = FlowPoint { x: 0, y: 0 };
    let glyph = PositionedGlyph::new(GlyphId::new(65), origin);
    assert!(quad(raster, FlowPoint { x: i32::MIN, y: 0 }, glyph).is_none());
    assert!(
        quad(
            raster,
            origin,
            PositionedGlyph::new(glyph.glyph_id(), FlowPoint { x: 0, y: i32::MAX },)
                .with_offset(FlowPoint { x: 0, y: 1 })
        )
        .is_none()
    );
    for region in [None, ::mirx::image::Region::new(0, 0, 0, 0).ok()] {
        raster.region = region;
        assert!(quad(raster, origin, glyph).is_none());
        assert!(
            raster
                .posed_quad(Point::ZERO, Default::default(), 8, Transform::IDENTITY)
                .is_none()
        );
    }
}

#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
#[test]
fn cached_run_origin_maps_a_baseline_to_a_line_top() {
    let font = Font::default();
    let baseline = Point::new(11, 21);
    let origin = font.line_origin_for_baseline(baseline);
    assert_eq!(origin.x, baseline.x);
    assert_eq!(origin.y + font.metrics(font.size).ascender, baseline.y);
}

#[cfg(any(feature = "sdl-gpu", feature = "wgpu"))]
#[test]
fn glyph_raster_extent_preserves_fractional_display_scale() {
    assert_eq!(
        scaled_glyph_raster_extent(17, Fixed::from_ratio(3, 2)),
        Some(26)
    );
    assert_eq!(
        scaled_glyph_raster_extent(17, Fixed::from_ratio(5, 4)),
        Some(22)
    );
}

#[cfg(feature = "sdl-gpu")]
#[test]
fn raster_run_bounds_quantize_after_fractional_scaling() {
    let scale = Fixed::from_ratio(3, 2);
    let bounds = RasterRunBounds::from_logical(
        crate::types::Rect {
            x: Fixed::from_ratio(-1, 2),
            y: Fixed::from_ratio(1, 4),
            w: Fixed::from_ratio(21, 2),
            h: Fixed::from_ratio(15, 2),
        },
        scale,
    )
    .unwrap();

    assert_eq!((bounds.width, bounds.height), (16, 12));
    assert_eq!(bounds.offset.x, Fixed::from_int(-1) / scale);
    assert_eq!(bounds.offset.y, Fixed::ZERO);
    assert_eq!(bounds.size.x, Fixed::from_int(16) / scale);
    assert_eq!(bounds.size.y, Fixed::from_int(12) / scale);
}

#[cfg(feature = "sdl-gpu")]
#[test]
fn raster_run_key_uses_font_identity_but_not_composite_alpha() {
    let font = Font::default();
    let scale = Fixed::from_ratio(3, 2);
    let faint = font.raster_run_key(&[], &crate::types::Color::rgba(1, 2, 3, 40), scale);
    let opaque = font.raster_run_key(&[], &crate::types::Color::rgba(1, 2, 3, 255), scale);
    assert_eq!(faint, opaque);

    let mut larger = font.clone();
    larger.size += 1;
    assert_ne!(
        faint,
        larger.raster_run_key(&[], &crate::types::Color::rgba(1, 2, 3, 40), scale)
    );
}

#[test]
fn default_token_resolves_to_mirx() {
    let mgr = default_font_manager();
    let f = mgr.resolve(FontToken::Default.cache_key());
    assert_eq!(f.family, "default");
    assert_eq!(f.size, 8);
}

#[test]
fn unbound_token_falls_back_to_mirx() {
    let mgr = default_font_manager();
    let f = mgr.resolve(FontToken::Heading.cache_key());
    assert_eq!(f.family, "default");
}

#[test]
fn registered_token_overrides_fallback() {
    let mgr = default_font_manager();
    mgr.add_static(
        FontToken::Heading,
        Font {
            family: "fake-heading".into(),
            size: 16,
            ..Font::default()
        },
    );
    let f = mgr.resolve(FontToken::Heading.cache_key());
    assert_eq!(f.family, "fake-heading");
    assert_eq!(f.size, 16);
}

#[test]
fn registering_default_key_overrides_bundled_font() {
    let mgr = default_font_manager();
    mgr.add_static(
        FontToken::Default,
        Font {
            family: "user-default".into(),
            size: 12,
            ..Font::default()
        },
    );
    assert_eq!(
        mgr.resolve(FontToken::Default.cache_key()).family,
        "user-default"
    );
}

#[test]
fn custom_token_resolves_when_registered() {
    let mgr = default_font_manager();
    let token = FontToken::custom("brand");
    mgr.add_static(
        &token,
        Font {
            family: "brand-face".into(),
            size: 10,
            ..Font::default()
        },
    );
    assert_eq!(mgr.resolve(token.cache_key()).family, "brand-face");
}

#[test]
fn dynamic_custom_token_resolves_without_static_str() {
    let mgr = default_font_manager();
    let token = FontToken::dynamic(alloc::string::String::from("module.display"));
    mgr.add_static(
        &token,
        Font {
            family: alloc::string::String::from("Module Display").into(),
            size: 14,
            ..Font::default()
        },
    );
    assert_eq!(mgr.resolve(token.cache_key()).family, "Module Display");
}

#[test]
fn cache_key_is_stable_per_token() {
    assert_eq!(FontToken::Default.cache_key(), "\0mirui-font-default");
    assert_eq!(FontToken::Heading.cache_key(), "\0mirui-font-heading");
    assert_eq!(FontToken::custom("brand").cache_key(), "brand");
}

#[test]
fn cache_key_never_allocates() {
    assert_eq!(
        FontToken::custom("brand").cache_key().as_ptr(),
        "brand".as_ptr()
    );
}

#[test]
fn font_stack_keeps_borrowed_fallback_order() {
    static FALLBACKS: [FontToken; 2] = [FontToken::Mono, FontToken::custom("symbols")];
    let stack = FontStack::new(FontToken::Heading).with_fallbacks(&FALLBACKS[..]);
    assert_eq!(
        stack.iter().collect::<alloc::vec::Vec<_>>(),
        alloc::vec![
            &FontToken::Heading,
            &FontToken::Mono,
            &FontToken::custom("symbols")
        ]
    );
    assert!(matches!(stack.fallbacks.as_deref(), Some(Cow::Borrowed(_))));
    let empty = FontStack::new(FontToken::Heading);
    assert!(empty.fallbacks.is_none());
}

#[test]
fn glyph_surface_rejects_short_rows_and_storage() {
    let id = FontSurfaceId::new(7);
    assert!(matches!(
        GlyphSurface::new(
            &[0; 1],
            9,
            1,
            1,
            ::mirx::image::SampleLayout::A1,
            ::mirx::types::ByteAlignment::ONE,
            id,
        ),
        Err(GlyphSurfaceError::StrideTooSmall {
            minimum: 2,
            actual: 1
        })
    ));
    assert!(matches!(
        GlyphSurface::new(
            &[0; 1],
            8,
            2,
            1,
            ::mirx::image::SampleLayout::A1,
            ::mirx::types::ByteAlignment::ONE,
            id,
        ),
        Err(GlyphSurfaceError::DataTooSmall {
            needed: 2,
            available: 1
        })
    ));
}

#[test]
fn glyph_surface_reports_actual_address_alignment() {
    #[repr(align(64))]
    struct Aligned([u8; 65]);

    let bytes = Aligned([0; 65]);
    let aligned = GlyphSurface::new(
        &bytes.0[..1],
        8,
        1,
        1,
        ::mirx::image::SampleLayout::A1,
        ::mirx::types::ByteAlignment::new(64).unwrap(),
        FontSurfaceId::new(7),
    )
    .unwrap();
    let unaligned = GlyphSurface::new(
        &bytes.0[1..2],
        8,
        1,
        1,
        ::mirx::image::SampleLayout::A1,
        ::mirx::types::ByteAlignment::new(64).unwrap(),
        FontSurfaceId::new(8),
    )
    .unwrap();
    assert!(aligned.address_is_aligned());
    assert!(!unaligned.address_is_aligned());
}

#[test]
fn metrics_is_extractable_via_has_probe() {
    let font = Font::default();
    let meta = font.extract_meta();
    assert_eq!(meta.ascender, Fixed::from_int(7));
    assert_eq!(meta.descender, Fixed::from_int(-1));
    assert_eq!(meta.line_height, crate::types::Fixed::from_int(8));
}

#[test]
fn glyph_roundtrip_for_ascii() {
    let font = Font::default();
    for ppem in [8, 16, 24] {
        let glyph = font.glyph('A', ppem).expect("ASCII glyph");
        assert_eq!(glyph.advance, Fixed::from_int(i32::from(ppem)));
        assert_eq!(
            font.metrics(ppem).line_height,
            Fixed::from_int(i32::from(ppem))
        );
        let GlyphKind::Raster {
            region,
            representation,
            bearing_y,
            ..
        } = glyph.kind;
        assert_eq!((region.width(), region.height()), (8, 8));
        assert_eq!(representation.design_ppem(), 8);
        assert_eq!(bearing_y, Fixed::from_ratio(i32::from(ppem) * 7, 8));
    }
}

#[test]
fn glyph_falls_back_to_question_mark_outside_ascii() {
    let font = Font::default();
    let GlyphKind::Raster { region: actual, .. } = font.glyph('日', 16).unwrap().kind;
    let GlyphKind::Raster {
        region: expected, ..
    } = font.glyph('?', 16).unwrap().kind;
    assert_eq!(actual, expected);
}

#[test]
fn default_font_borrows_shared_mirx_surface() {
    let font = Font::default();
    let cloned = font.clone();
    assert_eq!(font.storage_identity(), cloned.storage_identity());
    let a = font.raster(font.map_char('A').unwrap(), 8).unwrap();
    let b = cloned.raster(cloned.map_char('B').unwrap(), 8).unwrap();
    assert_eq!(a.surface.samples().as_ptr(), b.surface.samples().as_ptr());
    assert_eq!(a.surface.sample_layout(), ::mirx::image::SampleLayout::A1);
    assert_eq!(a.surface.samples().len(), 760);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for size in [8, 12, 16, 24] {
                let clone = font.clone();
                for ch in ' '..='~' {
                    let glyph = clone.map_char(ch).unwrap();
                    assert!(clone.raster(glyph, size).is_some());
                    assert_eq!(
                        clone.glyph_advance(glyph, size),
                        Some(Fixed::from_int(i32::from(size)))
                    );
                }
            }
        }),
        0
    );
}

#[cfg(feature = "wgpu")]
#[test]
fn default_font_exposes_the_shared_coverage_surface_to_gpu_backends() {
    let font = Font::default();
    font.with_raster_for_output(font.map_char('A').unwrap(), 8, 16, |raster| {
        assert_eq!(
            raster.surface.sample_layout(),
            ::mirx::image::SampleLayout::A1
        );
        assert_eq!(raster.surface.width(), 8);
        assert_eq!(raster.surface.height(), 8 * 95);
        assert_eq!(raster.region.unwrap().y(), u32::from(b'A' - b' ') * 8);
        assert_eq!(raster.representation.design_ppem(), 8);
    })
    .unwrap();
}

#[test]
fn custom_provider_routes_through_backend() {
    struct AllX;
    impl FontProvider for AllX {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(2)
        }
        fn map_char(&self, _ch: char) -> Option<GlyphId> {
            Some(GlyphId::new(1))
        }
        fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(6))
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            Some(RasterGlyph {
                surface: GlyphSurface::new(
                    &[],
                    0,
                    0,
                    0,
                    ::mirx::image::SampleLayout::A1,
                    ::mirx::types::ByteAlignment::ONE,
                    FontSurfaceId::new(2),
                )
                .unwrap(),
                region: None,
                offset_x: Fixed::ZERO,
                offset_y: Fixed::ZERO,
                representation: ::mirx::font::FontRepresentation::coverage(1, 6, 0).unwrap(),
            })
        }
        fn metrics(&self, _requested_size: u16) -> FontMetrics {
            FontMetrics {
                ascender: crate::types::Fixed::from_int(6),
                descender: crate::types::Fixed::ZERO,
                line_height: crate::types::Fixed::from_int(6),
            }
        }
    }
    let font = Font::from_provider("all-x", 6, Rc::new(AllX));
    assert_eq!(
        font.glyph('A', 16).unwrap().advance,
        crate::types::Fixed::from_int(6)
    );
    assert_eq!(
        font.metrics(font.size).line_height,
        crate::types::Fixed::from_int(6)
    );

    let mut output = [textflow::shaping::ShapedGlyph::default(); 1];
    let request = textflow::shaping::ShapeRequest::new(
        "A",
        0..1,
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Latin,
    );
    assert_eq!(font.shape_into(6, &request, &mut output), Ok(1));
    assert_eq!(output[0].glyph_id(), GlyphId::new(1));
    assert_eq!(output[0].advance.x, to_textflow(Fixed::from_int(6)));
}

#[test]
fn paragraph_language_reaches_the_font_adapter() {
    struct LanguageProbe;

    impl FontProvider for LanguageProbe {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(3)
        }

        fn map_char(&self, _ch: char) -> Option<GlyphId> {
            Some(GlyphId::new(1))
        }

        fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(6))
        }

        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            None
        }

        fn metrics(&self, _ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::from_int(7),
                descender: Fixed::from_int(-1),
                line_height: Fixed::from_int(8),
            }
        }

        fn custom_shape_into(
            &self,
            _ppem: u16,
            request: &textflow::shaping::ShapeRequest<'_>,
            output: &mut [textflow::shaping::ShapedGlyph],
        ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
            assert_eq!(request.language, Some("zh-Hans"));
            output[0] = textflow::shaping::ShapedGlyph::new(
                GlyphId::new(1),
                textflow::shaping::TextRange::new(0, 1),
            );
            Some(Ok(1))
        }
    }

    let font = Font::from_provider("language-probe", 8, Rc::new(LanguageProbe));
    let face = FontTypeface::new(&font, 8).with_language(Some("zh-Hans"));
    let request = textflow::shaping::ShapeRequest::new(
        "A",
        0..1,
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Latin,
    );
    let mut output = [textflow::shaping::ShapedGlyph::default(); 1];

    assert_eq!(
        textflow::shaping::Typeface::shape_into(&face, &request, &mut output),
        Ok(1)
    );
}

#[test]
fn required_shaping_rejects_simple_faces() {
    let font = Font::default();
    let face =
        FontTypeface::new(&font, 8).with_shaping(crate::ui::widgets::ShapingPolicy::Required);
    let request = textflow::shaping::ShapeRequest::new(
        "A",
        0..1,
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Latin,
    );
    let mut output = [textflow::shaping::ShapedGlyph::default(); 1];

    assert_eq!(
        textflow::shaping::Typeface::shape_into(&face, &request, &mut output),
        Err(textflow::shaping::ShapeError::ShapingUnavailable)
    );
}

#[test]
fn simple_policy_bypasses_complex_shaping() {
    struct ComplexProbe;

    impl FontProvider for ComplexProbe {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(4)
        }

        fn map_char(&self, _ch: char) -> Option<GlyphId> {
            Some(GlyphId::new(1))
        }

        fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(6))
        }

        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            None
        }

        fn metrics(&self, _ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::from_int(7),
                descender: Fixed::from_int(-1),
                line_height: Fixed::from_int(8),
            }
        }

        fn supports_complex_shaping(&self) -> bool {
            true
        }

        fn custom_shape_into(
            &self,
            _ppem: u16,
            request: &textflow::shaping::ShapeRequest<'_>,
            output: &mut [textflow::shaping::ShapedGlyph],
        ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
            output[0] = textflow::shaping::ShapedGlyph::new(
                GlyphId::new(77),
                textflow::shaping::TextRange::new(
                    request.range.start as u32,
                    request.range.end as u32,
                ),
            );
            Some(Ok(1))
        }
    }

    let font = Font::from_provider("complex-probe", 8, Rc::new(ComplexProbe));
    let request = textflow::shaping::ShapeRequest::new(
        "A",
        0..1,
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Latin,
    );
    let mut output = [textflow::shaping::ShapedGlyph::default(); 1];
    let automatic = FontTypeface::new(&font, 8);
    assert_eq!(
        textflow::shaping::Typeface::shape_into(&automatic, &request, &mut output),
        Ok(1)
    );
    assert_eq!(output[0].glyph_id(), GlyphId::new(77));

    let simple =
        FontTypeface::new(&font, 8).with_shaping(crate::ui::widgets::ShapingPolicy::Simple);
    assert_eq!(
        textflow::shaping::Typeface::shape_into(&simple, &request, &mut output),
        Ok(1)
    );
    assert_eq!(output[0].glyph_id(), GlyphId::new(1));
}

#[test]
fn font_glyph_source_delegates_notdef_and_kerning_by_shaping_policy() {
    use textflow::shaping::GlyphSource;

    struct KerningFace;
    impl FontProvider for KerningFace {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(55)
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            match ch {
                'A' => Some(GlyphId::new(1)),
                'V' => Some(GlyphId::new(2)),
                _ => None,
            }
        }
        fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(8))
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            None
        }
        fn metrics(&self, _ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::from_int(7),
                descender: Fixed::from_int(-1),
                line_height: Fixed::from_int(8),
            }
        }
        fn notdef_glyph(&self) -> Option<GlyphId> {
            None
        }
        fn has_kerning(&self) -> bool {
            true
        }
        fn pair_kerning(&self, left: GlyphId, right: GlyphId, _ppem: u16) -> Fixed {
            if left == GlyphId::new(1) && right == GlyphId::new(2) {
                Fixed::from_int(-2)
            } else {
                Fixed::ZERO
            }
        }
    }

    let font = Font::from_provider("kern-face", 8, Rc::new(KerningFace));
    let auto_source = FontGlyphSource::new(&font, 8, crate::ui::widgets::ShapingPolicy::Auto);
    assert_eq!(auto_source.notdef_glyph(), Ok(None));
    assert!(auto_source.has_kerning());
    assert_eq!(
        auto_source.kerning(GlyphId::new(1), GlyphId::new(2)),
        Ok(to_textflow(Fixed::from_int(-2)))
    );

    let simple_source = FontGlyphSource::new(&font, 8, crate::ui::widgets::ShapingPolicy::Simple);
    assert_eq!(simple_source.notdef_glyph(), Ok(None));
    assert!(!simple_source.has_kerning());
    assert_eq!(
        simple_source.kerning(GlyphId::new(1), GlyphId::new(2)),
        Ok(0)
    );
}

#[test]
fn pixel_grid_forwards_custom_shape_into_with_snapped_ppem() {
    struct SnappedShapeProbe(core::cell::Cell<u16>);
    impl FontProvider for SnappedShapeProbe {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(56)
        }
        fn map_char(&self, _ch: char) -> Option<GlyphId> {
            Some(GlyphId::new(1))
        }
        fn glyph_advance(&self, _glyph: GlyphId, ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(i32::from(ppem)))
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            None
        }
        fn metrics(&self, ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::from_int(i32::from(ppem)),
                descender: Fixed::ZERO,
                line_height: Fixed::from_int(i32::from(ppem)),
            }
        }
        fn custom_shape_into(
            &self,
            ppem: u16,
            _request: &textflow::shaping::ShapeRequest<'_>,
            output: &mut [textflow::shaping::ShapedGlyph],
        ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
            self.0.set(ppem);
            output[0] = textflow::shaping::ShapedGlyph::new(
                GlyphId::new(9),
                textflow::shaping::TextRange::new(0, 1),
            );
            Some(Ok(1))
        }
    }

    let probe = Rc::new(SnappedShapeProbe(core::cell::Cell::new(0)));
    let grid = Font::from_provider("snapped", 10, probe.clone()).with_pixel_grid(10);
    let request = textflow::shaping::ShapeRequest::new(
        "A",
        0..1,
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Latin,
    );
    let mut output = [textflow::shaping::ShapedGlyph::default(); 1];
    assert_eq!(grid.shape_into(16, &request, &mut output), Ok(1));
    assert_eq!(probe.0.get(), 20);
    assert_eq!(output[0].glyph_id(), GlyphId::new(9));

    let plain_grid = Font::default().with_pixel_grid(8);
    assert!(
        plain_grid
            .provider()
            .custom_shape_into(12, &request, &mut output)
            .is_none()
    );
}

#[test]
fn symbolic_font_provider_exposes_glyph_text_and_rasterless_ink_bounds() {
    use textflow::shaping::{FlowPoint, PositionedGlyph};

    struct SymbolicProvider;
    impl FontProvider for SymbolicProvider {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(909)
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            match ch {
                'A' => Some(GlyphId::new(1)),
                '中' => Some(GlyphId::new(2)),
                _ => None,
            }
        }
        fn glyph_advance(&self, glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            match glyph.value() {
                1 => Some(Fixed::from_int(1)),
                2 => Some(Fixed::from_int(2)),
                _ => None,
            }
        }
        fn raster(&self, _: GlyphId, _: u16, _: u16) -> Option<RasterGlyph<'_>> {
            None
        }
        fn metrics(&self, _ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::ONE,
                descender: Fixed::ZERO,
                line_height: Fixed::ONE,
            }
        }
        fn with_glyph_text(&self, glyph: GlyphId, visit: &mut dyn FnMut(&str)) -> bool {
            match glyph.value() {
                1 => {
                    visit("A");
                    true
                }
                2 => {
                    visit("中");
                    true
                }
                _ => false,
            }
        }
        fn glyph_ink_bounds(&self, glyph: GlyphId, _ppem: u16) -> Option<Rect> {
            match glyph.value() {
                1 => Some(Rect::new(0, 0, 1, 1)),
                2 => Some(Rect::new(0, 0, 2, 1)),
                _ => None,
            }
        }
    }

    let font = Font::from_provider("terminal", 1, Rc::new(SymbolicProvider));
    assert_eq!(font.with_glyph_text(GlyphId::new(1), |s| s.len()), Some(1));
    assert_eq!(
        font.with_glyph_text(GlyphId::new(2), |s| s == "中"),
        Some(true)
    );
    assert_eq!(font.with_glyph_text(GlyphId::new(99), |s| s.len()), None);

    let manager = FontManager::new(crate::core::cache::MaxSize::Count(4), font);
    let stack = ResolvedFontStack::resolve(
        Some(&manager),
        &FontStack::new(FontToken::custom("terminal")),
        Some(1),
        4,
    )
    .unwrap()
    .unwrap();
    let glyphs = [
        PositionedGlyph::new(GlyphId::new(1), FlowPoint { x: 0, y: 256 }),
        PositionedGlyph::new(GlyphId::new(2), FlowPoint { x: 256, y: 256 }),
    ];
    let ink = stack
        .raster_run_ink(FontFaceId::new(909), Point::new(0, 1), &glyphs, Fixed::ONE)
        .expect("rasterless symbolic provider falls back to glyph_ink_bounds");
    assert_eq!(ink, Rect::new(0, 0, 3, 1));
}
