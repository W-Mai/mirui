use super::caret::CaretOverlay;
use super::runtime::{ARABIC, CJK, DEVANAGARI, ELLIPSIS, FALLBACKS, THAI, UI, mixed_stack};
use super::state::TypographyModel;
use super::style::BACKGROUND;
use super::*;
use crate::core::reactive::flush_signal_dirty;
use crate::ecs::World;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::scroll::ScrollBounds;
use crate::prelude::*;
use crate::render::font::FontManager;
use crate::text::TextGeometry;
use crate::types::Viewport;
use crate::ui::outputs::Outputs;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::{LanguageTag, Text, TextAlign, TextDirection, TextOverflow, TextWrap};
use crate::ui::{ComputedRect, Parent};

fn fixture_at(width: u16, height: u16) -> World {
    let mut app = App::headless(width, height);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    ViewRegistry::reconcile_observations(&mut app.world);
    flush_signal_dirty(&mut app.world);
    app.world
}

fn fixture() -> World {
    fixture_at(VIEWPORT.0, VIEWPORT.1)
}

fn tap(world: &mut World, id: &'static str) {
    let entity = world.find_by_id(id).expect("control id");
    {
        let decision = crate::__macro_support::dispatch_entity_gesture(
            world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target: entity,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
        assert_eq!(decision, crate::input::event::BubbleControl::Prevent);
    };
    flush_signal_dirty(world);
}

fn with_model<R>(world: &World, inspect: impl FnOnce(&TypographyModel) -> R) -> R {
    let overlay = world.find_by_id("typography_path_sample").unwrap();
    let overlay = world.get::<CaretOverlay>(overlay).unwrap();
    crate::core::model::ModelHandle::read(&overlay.model, inspect)
}

fn bounded_text_pointer(world: &World, id: &'static str) -> *const u8 {
    let text = world
        .get::<Text>(world.find_by_id(id).unwrap())
        .expect("bounded text");
    match text.content() {
        crate::ui::widgets::TextContent::Plain(alloc::borrow::Cow::Owned(value)) => value.as_ptr(),
        _ => panic!("{id} does not own bounded text storage"),
    }
}

#[test]
fn builds_the_complete_typography_matrix() {
    let world = fixture();

    for id in [
        "typography_latin",
        "typography_cjk",
        "typography_arabic",
        "typography_thai",
        "typography_devanagari",
        "typography_bidi",
        "typography_rasters",
        "typography_path",
        "typography_spans",
        "typography_spans_emphasis",
        "typography_spans_underlines",
        "typography_em_pill",
        "typography_contour",
        "typography_projective_sample",
    ] {
        assert!(world.find_by_id(id).is_some(), "missing {id}");
    }
}

#[test]
fn phone_layout_stacks_controls_below_the_grid_and_scrolls_to_them() {
    use crate::ui::ComputedRect;

    for (width, height) in [(320, 568), (422, 600), (480, 320)] {
        let mut world = fixture_at(width, height);
        let shell = world.find_by_id("typography_lab_shell").unwrap();
        let mut root = shell;
        while let Some(parent) = world.get::<Parent>(root).map(|parent| parent.0) {
            root = parent;
        }
        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(width, height, Fixed::ONE),
        )
        .unwrap();
        let grid = world.find_by_id("typography_lab_grid").unwrap();
        let controls = world.find_by_id("typography_controls").unwrap();
        let shell_rect = world.get::<ComputedRect>(shell).unwrap().0;
        let grid_rect = world.get::<ComputedRect>(grid).unwrap().0;
        let controls_rect = world.get::<ComputedRect>(controls).unwrap().0;
        let bounds = world.get::<ScrollBounds>(shell).unwrap();
        let extent = bounds.content_height;
        let max_offset = bounds.max_y;

        assert!(
            controls_rect.y >= grid_rect.y + grid_rect.h,
            "{width}x{height}",
        );
        assert!(max_offset > Fixed::ZERO, "{width}x{height}");
        assert!(
            controls_rect.y + controls_rect.h - max_offset <= shell_rect.y + shell_rect.h,
            "{width}x{height}: {controls_rect:?} {shell_rect:?} {extent:?}",
        );
        assert!(
            controls_rect.y + controls_rect.h - max_offset > shell_rect.y,
            "{width}x{height}: {controls_rect:?} {shell_rect:?} {extent:?}",
        );
    }
}

#[test]
fn large_phone_scroll_repaints_the_destination_content() {
    use crate::input::event::scroll::ScrollOffset;
    use crate::surface::FramebufferAccess;
    use crate::ui::dirty::Dirty;

    let mut app = App::headless(422, 600);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.set_root(root);
    app.render().unwrap();
    let shell = app.world.find_by_id("typography_lab_shell").unwrap();
    let bounds = *app.world.get::<ScrollBounds>(shell).unwrap();
    let max_offset = bounds.max_y;
    app.world.get_mut::<ScrollOffset>(shell).unwrap().y = max_offset;
    app.world.insert(shell, Dirty);
    app.render().unwrap();

    let background = Theme::default().resolve(BACKGROUND);
    let painted = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .chunks_exact(4)
        .filter(|pixel| pixel[..3] != [background.r, background.g, background.b])
        .count();
    let controls = app.world.find_by_id("typography_controls").unwrap();
    let controls_rect = app.world.get::<ComputedRect>(controls).unwrap().0;
    assert!(
        painted > 4_000,
        "large scroll left the viewport blank: painted={painted}, bounds={bounds:?}, max_offset={max_offset:?}, controls={controls_rect:?}",
    );
}

#[test]
fn labels_use_text_components() {
    let world = fixture();

    for id in [
        "typography_panel_count",
        "typography_wrap",
        "typography_align",
        "typography_overflow",
    ] {
        let entity = world.find_by_id(id).expect("label id");
        assert!(world.get::<Text>(entity).is_some(), "{id} is not Text");
    }
}

#[test]
fn fallback_stack_stays_borrowed_and_ordered() {
    let stack = mixed_stack();
    assert_eq!(stack.primary(), &UI);
    assert_eq!(stack.fallbacks(), &FALLBACKS);
}

#[test]
fn mixed_bidi_sample_ellipsizes_within_its_card() {
    let mut world = fixture();
    let mut root = world.find_by_id("typography_bidi").unwrap();
    while let Some(parent) = world.get::<Parent>(root).map(|parent| parent.0) {
        root = parent;
    }
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(VIEWPORT.0, VIEWPORT.1, Fixed::ONE),
    )
    .unwrap();

    let card = world.find_by_id("typography_bidi").unwrap();
    let sample = world.find_by_id("typography_bidi_sample").unwrap();
    let card_rect = world.get::<crate::ui::ComputedRect>(card).unwrap().0;
    let sample_rect = world.get::<crate::ui::ComputedRect>(sample).unwrap().0;
    assert!(sample_rect.x + sample_rect.w <= card_rect.x + card_rect.w);

    let handle = world.get::<crate::text::TextLayoutHandle>(sample).unwrap();
    let storage = world.resource::<Outputs<TextGeometry>>().unwrap().storage();
    let layout = storage.layouts.get(*handle).unwrap();
    let text = world.get::<Text>(sample).unwrap().resolve(world.resource());
    assert_eq!(layout.lines().len(), 1);
    assert!(layout.lines()[0].text().end < text.len() as u32);
    assert!(layout.measure().width <= sample_rect.w);
    let manager = world.resource::<FontManager>().unwrap();
    let ellipsis = [UI, CJK, ARABIC, DEVANAGARI, THAI, ELLIPSIS]
        .iter()
        .find_map(|token| manager.resolve(token.cache_key()).map_char('…'))
        .expect("ellipsis glyph in the configured font stack");
    assert!(
        layout
            .glyphs()
            .iter()
            .any(|glyph| glyph.glyph_id() == ellipsis)
    );
}

#[test]
fn path_tap_updates_the_probe_and_subscribed_caret_views() {
    let mut world = fixture();
    let sample = world.find_by_id("typography_path_sample").unwrap();
    let overlay = sample;
    let live_overlay = world.find_by_id("typography_live_sample").unwrap();
    assert!(world.has::<CaretOverlay>(overlay));
    assert!(world.has::<CaretOverlay>(live_overlay));
    assert_eq!(with_model(&world, |model| model.path_probe), None);
    world.remove::<crate::ui::dirty::VisualDirty>(overlay);
    world.remove::<crate::ui::dirty::VisualDirty>(live_overlay);

    {
        let decision = crate::__macro_support::dispatch_entity_gesture(
            &mut world,
            &GestureEvent::Tap {
                x: Fixed::from_int(42),
                y: Fixed::from_int(55),
                target: sample,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(&mut world).unwrap();
        assert_eq!(decision, crate::input::event::BubbleControl::Prevent);
    };
    flush_signal_dirty(&mut world);

    assert_eq!(
        with_model(&world, |model| model.path_probe),
        Some(Point::new(42, 55))
    );
    assert!(world.has::<crate::ui::dirty::VisualDirty>(overlay));
    assert!(world.has::<crate::ui::dirty::VisualDirty>(live_overlay));
    world.remove::<crate::ui::dirty::VisualDirty>(overlay);

    {
        let decision = crate::__macro_support::dispatch_entity_gesture(
            &mut world,
            &GestureEvent::DragMove {
                x: Fixed::from_int(70),
                y: Fixed::from_int(60),
                dx: Fixed::from_int(28),
                dy: Fixed::from_int(5),
                target: sample,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(&mut world).unwrap();
        assert_eq!(decision, crate::input::event::BubbleControl::Prevent);
    };
    flush_signal_dirty(&mut world);
    assert_eq!(
        with_model(&world, |model| model.path_probe),
        Some(Point::new(70, 60))
    );
    assert!(world.has::<crate::ui::dirty::VisualDirty>(overlay));
}

#[test]
fn path_sample_shares_curved_bidi_interaction_geometry() {
    let mut world = fixture();
    let root = world.find_by_id("typography_path").unwrap();
    let mut parent = root;
    while let Some(next) = world.get::<Parent>(parent).map(|parent| parent.0) {
        parent = next;
    }
    crate::ui::render_system::try_update_layout(
        &mut world,
        parent,
        &Viewport::new(VIEWPORT.0, VIEWPORT.1, Fixed::ONE),
    )
    .unwrap();
    let sample = world.find_by_id("typography_path_sample").unwrap();
    let geometry = world
        .resource::<Outputs<TextGeometry>>()
        .unwrap()
        .get(sample)
        .unwrap();
    let text = world.get::<Text>(sample).unwrap().resolve(world.resource());
    let mut storage = [crate::text::PathSelectionRibbon::default(); 32];
    let ribbons = geometry
        .selection_into(0..text.len() as u32, &mut storage)
        .unwrap();

    assert!(ribbons.iter().any(|ribbon| ribbon.bidi_level() == 0));
    assert!(ribbons.iter().any(|ribbon| ribbon.bidi_level() & 1 == 1));
    assert!(ribbons.windows(2).any(|pair| {
        let first = pair[0].quad();
        let second = pair[1].quad();
        first[1].x - first[0].x != second[1].x - second[0].x
            || first[1].y - first[0].y != second[1].y - second[0].y
    }));

    let ribbon = ribbons[0];
    let quad = ribbon.quad();
    let probe = Point {
        x: (quad[0].x + quad[3].x) / Fixed::from_int(2),
        y: (quad[0].y + quad[3].y) / Fixed::from_int(2),
    };
    let probe = geometry.transform().apply_point(probe).unwrap();
    let hit = geometry.hit_test(probe, Fixed::ONE).unwrap().unwrap();
    let range = ribbon.text_range();
    assert!(hit.text_offset() == range.start || hit.text_offset() == range.end);
}

#[test]
fn caret_overlay_places_source_local_segments_in_the_current_paint_space() {
    use crate::render::command::DrawCommand;
    use crate::render::renderer::{DrawRequest, RenderError, Renderer};
    use crate::types::Transform;
    use crate::ui::view::PaintCtx;

    #[derive(Default)]
    struct Trace {
        first_line: Option<([Point; 2], Transform)>,
    }

    impl Renderer for Trace {
        type TargetState = ();

        fn route(
            &self,
            _: &DrawRequest<'_, '_>,
        ) -> Result<crate::render::RenderRoute, RenderError> {
            Ok(crate::render::RenderRoute::Native)
        }

        fn submit(&mut self, draw: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = draw.request();
            if self.first_line.is_none()
                && let DrawCommand::Line {
                    p1, p2, transform, ..
                } = request.command
            {
                self.first_line = Some(([*p1, *p2], *transform));
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let mut world = fixture();
    let sample = world.find_by_id("typography_path_sample").unwrap();
    let mut root = sample;
    while let Some(parent) = world.get::<Parent>(root).map(|parent| parent.0) {
        root = parent;
    }
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(VIEWPORT.0, VIEWPORT.1, Fixed::ONE),
    )
    .unwrap();
    let geometry = world
        .resource::<Outputs<TextGeometry>>()
        .unwrap()
        .get(sample)
        .unwrap();
    let mut carets = [crate::text::PathCaretGeometry::default(); 128];
    let segment = geometry.carets_into(&mut carets).unwrap()[0].segment();
    let rect = Rect::new(17, 19, 190, 78);
    let transform = Transform::translate(Fixed::from_int(5), Fixed::from_int(7));
    let mut trace = Trace::default();
    {
        let mut paint = PaintCtx::new(
            &mut trace,
            world.get::<crate::ui::Style>(sample).unwrap(),
            &rect,
            &rect,
            transform,
            None,
            crate::ui::theme::WidgetState::Enabled,
        );
        super::caret::caret_overlay_view().render().unwrap()(&world, sample, &mut paint);
        assert_eq!(paint.error(), None);
    }
    assert_eq!(
        trace.first_line,
        Some((
            segment.map(|point| Point::new(rect.x + point.x, rect.y + point.y)),
            transform,
        )),
    );
}

#[test]
fn samples_keep_their_shaping_contracts() {
    let world = fixture();

    let arabic = world
        .get::<Text>(world.find_by_id("typography_arabic_sample").unwrap())
        .unwrap();
    assert_eq!(arabic.paragraph().direction, TextDirection::RightToLeft);
    assert_eq!(
        arabic
            .paragraph()
            .language
            .as_ref()
            .map(LanguageTag::as_str),
        Some("ar")
    );

    let thai = world
        .get::<Text>(world.find_by_id("typography_thai_sample").unwrap())
        .unwrap();
    assert_eq!(thai.paragraph().direction, TextDirection::LeftToRight);
    assert_eq!(
        thai.paragraph().language.as_ref().map(LanguageTag::as_str),
        Some("th")
    );

    let devanagari = world
        .get::<Text>(world.find_by_id("typography_devanagari_sample").unwrap())
        .unwrap();
    assert_eq!(devanagari.paragraph().direction, TextDirection::LeftToRight);
    assert_eq!(
        devanagari
            .paragraph()
            .language
            .as_ref()
            .map(LanguageTag::as_str),
        Some("hi")
    );

    let bidi = world
        .get::<crate::ui::Style>(world.find_by_id("typography_bidi_sample").unwrap())
        .unwrap();
    let fonts = bidi.font_stack.as_ref().unwrap();
    assert_eq!(fonts.primary(), &UI);
    assert_eq!(fonts.fallbacks(), &FALLBACKS);
}

#[test]
fn controls_publish_into_the_live_paragraph() {
    let mut world = fixture();
    let dynamic_ids = [
        "typography_ppem_value",
        "typography_width_value",
        "typography_wrap",
        "typography_align",
        "typography_overflow",
    ];
    let text_buffers = dynamic_ids.map(|id| bounded_text_pointer(&world, id));
    let sample = world
        .find_by_id("typography_live_sample")
        .expect("sample id");
    let ppem = world.find_by_id("typography_ppem").expect("ppem id");
    let width = world.find_by_id("typography_width").expect("width id");

    for (slider, new) in [(ppem, 42), (width, 320)] {
        {
            crate::input::event::emission::submit_if_listened(
                &mut world,
                slider,
                crate::ui::widgets::slider::ValueChanged {
                    new: Fixed::from_int(new),
                    old: Fixed::ZERO,
                },
            )
            .unwrap();
            crate::__macro_support::flush_entity_events(&mut world).unwrap();
        };
    }
    flush_signal_dirty(&mut world);
    tap(&mut world, "typography_wrap");
    tap(&mut world, "typography_align");
    tap(&mut world, "typography_overflow");

    let style = world.get::<crate::ui::Style>(sample).unwrap();
    assert_eq!(style.font_size, crate::ui::FontSize::Pixels(42));
    assert_eq!(style.layout.width, Dimension::px(320));
    let paragraph = world.get::<Text>(sample).unwrap().paragraph();
    assert_eq!(paragraph.wrap, TextWrap::Grapheme);
    assert_eq!(paragraph.align, TextAlign::Center);
    assert_eq!(paragraph.overflow, TextOverflow::Ellipsis);
    assert_eq!(paragraph.max_lines, Some(2));

    for (id, value, capacity) in [
        ("typography_ppem_value", "42", 2),
        ("typography_width_value", "320", 3),
        ("typography_wrap", "Grapheme", 8),
        ("typography_align", "Center", 7),
        ("typography_overflow", "Ellipsis", 8),
    ] {
        let text = world
            .get::<Text>(world.find_by_id(id).unwrap())
            .expect("bounded value text");
        assert_eq!(text.resolve(world.resource()).as_ref(), value, "{id}");
        assert_eq!(text.capacity(), Some(capacity), "{id}");
        assert!(text.has_valid_content(), "{id}");
    }
    for (id, pointer) in dynamic_ids.into_iter().zip(text_buffers) {
        assert_eq!(bounded_text_pointer(&world, id), pointer, "{id}");
    }
}

#[test]
fn rich_spans_cover_all_five_underlines_and_em_strip_scales_with_ppem() {
    use super::composition::{EMPHASIS_SPANS, EMPHASIS_TEXT, UNDERLINE_SPANS, UNDERLINE_TEXT};
    use crate::render::text_style::UnderlineStyle;

    let emphasis_words: alloc::vec::Vec<&str> = EMPHASIS_SPANS
        .iter()
        .map(|s| &EMPHASIS_TEXT[s.range()])
        .collect();
    assert_eq!(emphasis_words, ["Bold", "Italic", "Dim", "Strike", "Tag"]);

    let underline_words: alloc::vec::Vec<&str> = UNDERLINE_SPANS
        .iter()
        .map(|s| &UNDERLINE_TEXT[s.range()])
        .collect();
    assert_eq!(
        underline_words,
        ["Single", "Double", "Curly", "Dotted", "Dashed"]
    );
    let underline_styles: alloc::vec::Vec<UnderlineStyle> = UNDERLINE_SPANS
        .iter()
        .map(|s| s.style.underline_spec().unwrap().style)
        .collect();
    assert_eq!(
        underline_styles,
        [
            UnderlineStyle::Single,
            UnderlineStyle::Double,
            UnderlineStyle::Curly,
            UnderlineStyle::Dotted,
            UnderlineStyle::Dashed,
        ]
    );

    let mut world = fixture();
    let mut root = world.find_by_id("typography_em_pill").unwrap();
    while let Some(parent) = world.get::<Parent>(root).map(|parent| parent.0) {
        root = parent;
    }
    let viewport = Viewport::new(VIEWPORT.0, VIEWPORT.1, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    let pill = world.find_by_id("typography_em_pill").unwrap();
    let before = world.get::<ComputedRect>(pill).unwrap().0;

    let ppem = world.find_by_id("typography_ppem").unwrap();
    crate::input::event::emission::submit_if_listened(
        &mut world,
        ppem,
        crate::ui::widgets::slider::ValueChanged {
            new: Fixed::from_int(48),
            old: Fixed::from_int(24),
        },
    )
    .unwrap();
    crate::__macro_support::flush_entity_events(&mut world).unwrap();
    flush_signal_dirty(&mut world);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();

    let after = world.get::<ComputedRect>(pill).unwrap().0;
    assert!(
        after.w > before.w && after.h > before.h,
        "expected Dimension::Em pill to scale with PPEM: before={before:?}, after={after:?}"
    );
}
