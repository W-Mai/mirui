use super::*;
use crate::app::App;
use crate::ecs::MonoClock;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::test_support::tracked_allocations;
use crate::types::Rect;
use crate::ui::ComputedRect;
use crate::ui::widgets::builtin::View;

#[test]
fn tooltip_state_delay_leave_and_pointer_press_invariants() {
    let mut world = World::new();
    let e1 = world.spawn_empty();
    let mut state = TooltipState::default();

    state.notify_hover(e1, true, 1000);
    assert_eq!(state.hovered_target(), Some(e1));
    assert!(!state.delay_elapsed(1449, DEFAULT_TOOLTIP_DELAY_MS));
    assert!(state.delay_elapsed(1450, DEFAULT_TOOLTIP_DELAY_MS));

    // Pointer press cancels immediately.
    state.notify_pointer_press();
    assert_eq!(state.hovered_target(), None);
    assert!(!state.is_visible());

    // Hover leave cancels immediately.
    state.notify_hover(e1, true, 2000);
    state.notify_hover(e1, false, 2100);
    assert_eq!(state.hovered_target(), None);
}

#[test]
fn tooltip_shared_overlay_plain_view_long_text_and_zero_steady_state_allocs() {
    let mut app = App::headless(640, 160);
    app.world.insert_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let long_tip = "Long tooltip description exceeding sixty-four characters to prove chunked zero-allocation rendering works cleanly";
    // Plain non-Button View with NO explicit HitTarget: hit_test.rs must recognize Tooltip automatically.
    let plain_view = crate::ui::UiScope::new(&mut app.world, root).spawn((
        View::build().style(Style::absolute_at(Rect::new(10, 10, 80, 28))),
        Tooltip::const_new(long_tip).with_delay_ms(400),
    ));
    let btn_b = crate::ui::UiScope::new(&mut app.world, root).spawn((
        crate::ui::widgets::Button::build().style(Style::absolute_at(Rect::new(120, 10, 80, 28))),
        Tooltip::const_new("Export Asset").with_delay_ms(400),
    ));
    app.step();

    // Hover plain_view at t = 100ms -> should NOT show yet before 500ms.
    app.advance_ms(100);
    let ra = app.world.get::<ComputedRect>(plain_view).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    app.step();
    {
        let st = app.world.resource::<TooltipState>().unwrap();
        assert_eq!(st.hovered_target(), Some(plain_view));
        assert!(!st.is_visible());
    }

    // Advance 350ms (t = 450ms < 500ms): still hidden.
    app.advance_ms(350);
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());

    // Advance another 60ms (t = 510ms >= 500ms): tooltip opens on single shared overlay!
    app.advance_ms(60);
    app.step();
    let overlay_a = {
        let st = app.world.resource::<TooltipState>().unwrap();
        assert_eq!(st.showing_for(), Some(plain_view));
        assert!(st.is_visible());
        st.overlay_entity().expect("shared overlay created")
    };
    assert!(!app.world.has::<Hidden>(overlay_a));
    assert!(app.world.has::<IgnoreHitTest>(overlay_a));
    assert_eq!(
        app.world.get::<Parent>(overlay_a).map(|p| p.0),
        Some(top_root)
    );

    // Measure full > 64-char intrinsic width without truncation.
    let overlay_rect = app.world.get::<ComputedRect>(overlay_a).unwrap().0;
    assert!(
        overlay_rect.w > Fixed::from_int(420),
        "expected full untruncated intrinsic width for >100-char tooltip, got {:?}",
        overlay_rect.w
    );

    // Pointer press immediately hides tooltip!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());
    assert!(app.world.has::<Hidden>(overlay_a));

    // Release and hover btn_b: after delay, reuses the EXACT SAME overlay entity with 0 allocs!
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ra.x + Fixed::from_int(10),
        y: ra.y + Fixed::from_int(10),
    });
    let rb = app.world.get::<ComputedRect>(btn_b).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: rb.x + Fixed::from_int(10),
        y: rb.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(
        app.world
            .resource::<TooltipState>()
            .unwrap()
            .hovered_target(),
        Some(btn_b)
    );
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());

    app.advance_clock_ns(450_000_000);
    // Steady-state transition onto btn_b reuses the single shared overlay with ZERO allocations!
    let allocs = tracked_allocations(|| step_tooltips(&mut app.world));
    assert_eq!(
        allocs, 0,
        "steady-state tooltip switch must perform 0 heap allocations"
    );

    let st = app.world.resource::<TooltipState>().unwrap();
    assert_eq!(st.showing_for(), Some(btn_b));
    assert_eq!(st.overlay_entity(), Some(overlay_a));
    assert!(!app.world.has::<Hidden>(overlay_a));

    // Moving pointer to empty space hides immediately with 0 allocations.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(600),
        y: Fixed::from_int(140),
    });
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());
    assert!(app.world.has::<Hidden>(overlay_a));
}

#[test]
fn tooltip_uses_font_token_fallback_and_inherits_target_typography() {
    use crate::render::font::{
        Font, FontFaceId, FontMetrics, FontProvider, FontStack, FontSurfaceId, FontToken,
        GlyphSurface, RasterGlyph,
    };
    use crate::text::GlyphId;
    use alloc::rc::Rc;
    use core::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

    static CJK_RASTER_CALLS: AtomicUsize = AtomicUsize::new(0);
    static CJK_LAST_PPEM: AtomicU16 = AtomicU16::new(0);
    static SOLID_ALPHA: [u8; 4] = [255, 255, 255, 255];

    struct LatinOnlyFace;
    impl FontProvider for LatinOnlyFace {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(701)
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            ch.is_ascii().then_some(GlyphId::new(ch as u16))
        }
        fn notdef_glyph(&self) -> Option<GlyphId> {
            Some(GlyphId::new(0))
        }
        fn glyph_advance(&self, glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            if glyph == GlyphId::new(0) {
                Some(Fixed::from_int(5))
            } else {
                Some(Fixed::from_int(8))
            }
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            Some(RasterGlyph {
                surface: GlyphSurface::new(
                    &SOLID_ALPHA,
                    2,
                    2,
                    2,
                    mirx::image::SampleLayout::A8,
                    mirx::types::ByteAlignment::ONE,
                    FontSurfaceId::new(701),
                )
                .unwrap(),
                region: Some(mirx::image::Region::new(0, 0, 2, 2).unwrap()),
                representation: mirx::font::FontRepresentation::coverage(8, output_ppem.max(1), 1)
                    .unwrap(),
                offset_x: Fixed::ZERO,
                offset_y: Fixed::ZERO,
            })
        }
        fn metrics(&self, ppem: u16) -> FontMetrics {
            let h = Fixed::from_int(i32::from(ppem));
            FontMetrics {
                ascender: h,
                descender: Fixed::ZERO,
                line_height: h,
            }
        }
    }

    struct CjkFallbackFace;
    impl FontProvider for CjkFallbackFace {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(702)
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            match ch {
                '保' => Some(GlyphId::new(1)),
                '存' => Some(GlyphId::new(2)),
                '文' => Some(GlyphId::new(3)),
                '件' => Some(GlyphId::new(4)),
                _ => None,
            }
        }
        fn glyph_advance(&self, _glyph: GlyphId, ppem: u16) -> Option<Fixed> {
            Some(Fixed::from_int(i32::from(ppem)))
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            CJK_RASTER_CALLS.fetch_add(1, Ordering::Relaxed);
            CJK_LAST_PPEM.store(output_ppem, Ordering::Relaxed);
            Some(RasterGlyph {
                surface: GlyphSurface::new(
                    &SOLID_ALPHA,
                    2,
                    2,
                    2,
                    mirx::image::SampleLayout::A8,
                    mirx::types::ByteAlignment::ONE,
                    FontSurfaceId::new(702),
                )
                .unwrap(),
                region: Some(mirx::image::Region::new(0, 0, 2, 2).unwrap()),
                representation: mirx::font::FontRepresentation::coverage(8, output_ppem.max(1), 1)
                    .unwrap(),
                offset_x: Fixed::ZERO,
                offset_y: Fixed::ZERO,
            })
        }
        fn metrics(&self, ppem: u16) -> FontMetrics {
            let h = Fixed::from_int(i32::from(ppem));
            FontMetrics {
                ascender: h,
                descender: Fixed::ZERO,
                line_height: h,
            }
        }
    }

    CJK_RASTER_CALLS.store(0, Ordering::Relaxed);
    CJK_LAST_PPEM.store(0, Ordering::Relaxed);

    let mut app = App::headless(320, 160);
    app.world.insert_resource(MonoClock::manual(0));
    {
        let fm = app.world.resource::<FontManager>().unwrap();
        fm.add_static(
            "custom-latin",
            Font::from_provider("custom-latin", 16, Rc::new(LatinOnlyFace)),
        );
        fm.add_static(
            FontToken::FALLBACK.cache_key(),
            Font::from_provider("cjk-fallback", 16, Rc::new(CjkFallbackFace)),
        );
    }

    let custom_stack = FontStack::new(FontToken::custom("custom-latin"));
    assert_eq!(
        crate::ui::widgets::cell_helpers::measure_inline_text(
            app.world.resource::<FontManager>(),
            Some(&custom_stack),
            Some(20),
            "保存文件",
            false,
        ),
        Fixed::from_int(80),
        "measure_inline_text must resolve CJK via FontToken::FALLBACK at requested ppem"
    );

    let root = app.spawn_root().id();
    let _top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let mut themed_parent_style = Style::absolute_at(Rect::new(0, 0, 320, 160));
    themed_parent_style.font_stack = Some(custom_stack.clone());
    themed_parent_style.font_size = FontSize::Pixels(20);
    let themed_parent = crate::ui::UiScope::new(&mut app.world, root)
        .spawn(View::build().style(themed_parent_style));

    let target_cjk = crate::ui::UiScope::new(&mut app.world, themed_parent).spawn((
        View::build().style(Style::absolute_at(Rect::new(20, 60, 80, 28))),
        Tooltip::const_new("保存文件").with_delay_ms(0),
    ));
    let target_ascii = crate::ui::UiScope::new(&mut app.world, themed_parent).spawn((
        View::build().style(Style::absolute_at(Rect::new(120, 60, 80, 28))),
        Tooltip::const_new("AB").with_delay_ms(0),
    ));
    app.step();

    // Hover target_cjk -> immediate tooltip on AppLayer::Top inherits parent's 20px font & stack.
    let rcjk = app.world.get::<ComputedRect>(target_cjk).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: rcjk.x + Fixed::from_int(10),
        y: rcjk.y + Fixed::from_int(10),
    });
    app.step();

    let overlay = app
        .world
        .resource::<TooltipState>()
        .unwrap()
        .overlay_entity()
        .expect("shared overlay created");
    let overlay_style = app.world.get::<Style>(overlay).unwrap();
    assert_eq!(overlay_style.font_size, FontSize::Pixels(20));
    assert_eq!(overlay_style.font_stack.as_ref(), Some(&custom_stack));

    // 4 CJK chars * 20px advance + 2 * 8px horizontal padding = 96px (no border_width on Style::default).
    let overlay_rect = app.world.get::<ComputedRect>(overlay).unwrap().0;
    assert_eq!(
        overlay_rect.w,
        Fixed::from_int(96),
        "TooltipOverlay intrinsic width must use FontToken::FALLBACK and inherited 20px size"
    );
    assert!(
        CJK_RASTER_CALLS.load(Ordering::Relaxed) >= 4,
        "TooltipOverlay paint must rasterize CJK glyphs via FontToken::FALLBACK rather than tofu"
    );
    assert_eq!(
        CJK_LAST_PPEM.load(Ordering::Relaxed),
        20,
        "TooltipOverlay paint must use target's inherited 20px font_size"
    );

    // Direct 0ms switch to target_ascii shrinks intrinsic width (2 * 8px + 16px = 32px) cleanly.
    let rasc = app.world.get::<ComputedRect>(target_ascii).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: rasc.x + Fixed::from_int(10),
        y: rasc.y + Fixed::from_int(10),
    });
    app.step();
    let switched_rect = app.world.get::<ComputedRect>(overlay).unwrap().0;
    assert_eq!(switched_rect.w, Fixed::from_int(32));
}

#[test]
fn tooltip_idle_wait_ns_wakes_stationary_hover_and_clears_on_open_leave_press() {
    use crate::app::StepOutcome;

    let mut app = App::headless(320, 120);
    app.world.insert_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let _top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let target = crate::ui::UiScope::new(&mut app.world, root).spawn((
        View::build().style(Style::absolute_at(Rect::new(20, 40, 80, 28))),
        Tooltip::const_new("Save").with_delay_ms(400),
    ));
    app.step();
    assert_eq!(app.idle_wait_ns(), None);

    // Hover target; settle initial frame -> next step is Idle, yet idle_wait_ns reports 400ms.
    let r = app.world.get::<ComputedRect>(target).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
    assert_eq!(app.idle_wait_ns(), Some(400_000_000));

    // With unlimited FPS, tick_wait_ns stays None (never throttles active pacing);
    // with a slower FPS cap (1 FPS = 1000ms), tick_wait_ns clamps to the 400ms tooltip delay.
    app.set_max_fps(None);
    assert_eq!(app.tick_wait_ns(), None);
    app.set_max_fps(Some(1));
    app.step();
    assert_eq!(app.tick_wait_ns(), Some(400_000_000));
    app.set_max_fps(None);

    // Advance 250ms with completely stationary mouse -> still idle, 150ms remaining.
    app.advance_clock_ns(250_000_000);
    assert_eq!(app.idle_wait_ns(), Some(150_000_000));
    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());
    assert_eq!(app.idle_wait_ns(), Some(150_000_000));

    // Advance remaining 150ms with stationary mouse -> wakeup due (Some(0)); stepping opens tooltip!
    app.advance_clock_ns(150_000_000);
    assert_eq!(app.idle_wait_ns(), Some(0));
    assert_eq!(app.try_step().unwrap(), StepOutcome::Presented);
    assert!(app.world.resource::<TooltipState>().unwrap().is_visible());
    assert_eq!(app.idle_wait_ns(), None);

    // Pointer press cancels active tooltip and leaves idle_wait_ns at None.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.idle_wait_ns(), None);

    // Re-hover then leave before delay elapses -> idle_wait_ns clears immediately.
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.idle_wait_ns(), Some(400_000_000));

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(280),
        y: Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.idle_wait_ns(), None);

    // Suspending while a tooltip delay is pending MUST return None from idle_wait_ns()
    // even after delay_ms elapses, preventing a 100% CPU busy spin-loop in event-driven hosts.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.idle_wait_ns(), Some(400_000_000));
    app.suspend();
    app.advance_clock_ns(500_000_000);
    assert_eq!(app.idle_wait_ns(), None);
    // Resume cancels the stale pre-suspend hover rather than reviving a ghost tooltip.
    app.resume();
    assert_eq!(app.idle_wait_ns(), None);
    app.step();
    assert!(!app.world.resource::<TooltipState>().unwrap().is_visible());

    // Hovering again after resume restores the full wakeup cycle.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    assert_eq!(app.idle_wait_ns(), Some(400_000_000));
    app.advance_clock_ns(400_000_000);
    assert_eq!(app.idle_wait_ns(), Some(0));
    assert_eq!(app.try_step().unwrap(), StepOutcome::Presented);
    assert!(app.world.resource::<TooltipState>().unwrap().is_visible());
    assert_eq!(app.idle_wait_ns(), None);
}

#[test]
fn inline_text_fallback_preserves_unregistered_primary_ahead_of_font_token_fallback() {
    use crate::render::font::{
        Font, FontFaceId, FontMetrics, FontProvider, FontStack, FontToken, RasterGlyph,
    };
    use crate::text::GlyphId;
    use alloc::rc::Rc;

    // A CJK+ASCII fallback face (like PingFang/Noto CJK) that also maps ASCII
    // with a distinct advance (13px), registered ONLY under FontToken::FALLBACK.
    struct CjkPlusAsciiFallback;
    impl FontProvider for CjkPlusAsciiFallback {
        fn face_id(&self) -> FontFaceId {
            FontFaceId::new(703)
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            match ch {
                'A' => Some(GlyphId::new(1)),
                '保' => Some(GlyphId::new(2)),
                _ => None,
            }
        }
        fn glyph_advance(&self, glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            if glyph == GlyphId::new(1) {
                Some(Fixed::from_int(13))
            } else {
                Some(Fixed::from_int(20))
            }
        }
        fn raster(&self, _: GlyphId, _: u16, _: u16) -> Option<RasterGlyph<'_>> {
            None
        }
        fn metrics(&self, ppem: u16) -> FontMetrics {
            let h = Fixed::from_int(i32::from(ppem));
            FontMetrics {
                ascender: h,
                descender: Fixed::ZERO,
                line_height: h,
            }
        }
    }

    // Default FontManager has primary Latin font in `fallback_value()` without
    // explicitly registering `FontToken::Default` in the map.
    let app = App::headless(240, 80);
    let fm = app.world.resource::<FontManager>().unwrap();
    let primary_a_adv = fm
        .fallback_value()
        .map_char('A')
        .and_then(|gid| fm.fallback_value().glyph_advance(gid, 16))
        .expect("bundled primary font maps ASCII 'A'");
    assert_ne!(
        primary_a_adv,
        Fixed::from_int(13),
        "test requires distinct ASCII advances between primary and FALLBACK"
    );

    fm.add_static(
        FontToken::FALLBACK.cache_key(),
        Font::from_provider("cjk-plus-ascii", 16, Rc::new(CjkPlusAsciiFallback)),
    );

    let expected = primary_a_adv + Fixed::from_int(20);
    assert_eq!(
        crate::ui::widgets::cell_helpers::measure_inline_text(
            Some(fm),
            None,
            Some(16),
            "A保",
            false,
        ),
        expected,
        "stack=None must resolve primary before FontToken::FALLBACK"
    );
    assert_eq!(
        crate::ui::widgets::cell_helpers::measure_inline_text(
            Some(fm),
            Some(&FontStack::default()),
            Some(16),
            "A保",
            false,
        ),
        expected,
        "FontStack::default() must resolve primary before FontToken::FALLBACK"
    );
}

#[test]
fn tooltip_reactive_ui_dsl_updates_text_and_delay() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let tip = Signal::new("Save");
    let delay = Signal::new(350_u32);
    let mut app = App::headless(240, 100);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let tip_s = tip.clone();
        let delay_s = delay.clone();
        ui! {
            Tooltip (text: ${ tip_s.get() }, delay_ms: ${ delay_s.get() })
        }
    });
    app.render().unwrap();
    assert_eq!(app.world.get::<Tooltip>(entity).unwrap().text, "Save");
    assert_eq!(app.world.get::<Tooltip>(entity).unwrap().delay_ms, 350);

    tip.set("Saved!");
    delay.set(150);
    app.render().unwrap();
    assert_eq!(app.world.get::<Tooltip>(entity).unwrap().text, "Saved!");
    assert_eq!(app.world.get::<Tooltip>(entity).unwrap().delay_ms, 150);
}

#[test]
fn tooltip_reactive_text_and_placement_update_while_already_visible() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let tip = Signal::new("Hi");
    let placement = Signal::new(Placement::TopCenter);
    let mut app = App::headless(320, 140);
    app.world.insert_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let _top = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let target = app.compose(root, |cx| {
        let t = tip.clone();
        let p = placement.clone();
        ui! {
            Tooltip (
                text: ${ t.get() },
                placement: ${ p.get() },
                delay_ms: 0_u32,
                position: Position::Absolute,
                left: 80,
                top: 56,
                width: 80,
                height: 28
            )
        }
    });
    app.step();

    let r = app.world.get::<ComputedRect>(target).unwrap().0;
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: r.x + Fixed::from_int(10),
        y: r.y + Fixed::from_int(10),
    });
    app.step();
    let overlay = app
        .world
        .resource::<TooltipState>()
        .and_then(|s| s.overlay)
        .expect("overlay shown");
    let w_short = app.world.get::<ComputedRect>(overlay).unwrap().0.w;
    assert_eq!(
        app.world.get::<Popover>(overlay).unwrap().placement,
        Placement::TopCenter
    );

    // Mutate tooltip text & placement reactively while already showing.
    tip.set("Much Longer Reactive Tooltip");
    placement.set(Placement::BottomStart);
    app.step();

    let w_long = app.world.get::<ComputedRect>(overlay).unwrap().0.w;
    assert!(
        w_long > w_short,
        "live reactive tooltip text update must re-measure visible overlay ({w_long} > {w_short})"
    );
    assert_eq!(
        app.world.get::<Popover>(overlay).unwrap().placement,
        Placement::BottomStart
    );
}
