use super::script::ShowcasePlayer;
use super::*;
use crate::app::App;
use crate::ecs::MonoClock;
use crate::gallery::demos::assert_text_layouts_fit;
use crate::ui::Theme;
use crate::ui::widgets::text_document::{TextBufferBackend, TextEditError};

#[test]
fn embedded_mirx_fonts_cover_printable_ascii() {
    let font = mono_pixel_font();
    for ch in ' '..='~' {
        assert!(
            font.map_char(ch).is_some(),
            "prompter-pixel.mirx missing printable ASCII glyph {ch:?}"
        );
    }
}

#[test]
fn corpus_generates_100k_lines_with_exact_line_starts() {
    let corpus = generate_corpus();
    assert_eq!(corpus.line_starts.len(), INITIAL_LINE_COUNT);
    assert_eq!(corpus.line_starts[0], 0);
    let mut expected = 0usize;
    for (idx, &start) in corpus.line_starts.iter().enumerate() {
        assert_eq!(start as usize, expected, "line {idx} offset mismatch");
        if let Some(rel) = corpus.source[expected..].find('\n') {
            expected += rel + 1;
        } else {
            assert_eq!(idx + 1, INITIAL_LINE_COUNT);
        }
    }
    assert!(corpus.source.ends_with("} // 100k EOF!"));
}

#[test]
fn piece_table_edits_lookups_and_zero_copy_reset() {
    static SRC: &str = "alpha\nbeta\ngamma\ndelta";
    static STARTS: [u32; 4] = [0, 6, 11, 17];
    let mut pt = PieceTableBackend::from_static(SRC, &STARTS);

    assert_eq!(pt.len(), SRC.len());
    assert_eq!(pt.line_count(), 4);
    assert_eq!(pt.line_range(0), Some(0..6));
    assert_eq!(pt.line_range(2), Some(11..17));
    assert_eq!(pt.line_range(3), Some(17..22));
    assert_eq!(pt.line_range(4), None);
    assert_eq!(pt.byte_to_line(0), 0);
    assert_eq!(pt.byte_to_line(6), 1);
    assert_eq!(pt.byte_to_line(21), 3);

    // Insert a multi-line edit in the middle.
    let change = pt.replace(6..6, "one\ntwo\n").unwrap().unwrap();
    assert_eq!(change.new_line_count, 3);
    assert_eq!(pt.line_count(), 6);
    assert_eq!(pt.line_range(1), Some(6..10));
    assert_eq!(pt.line_range(2), Some(10..14));
    assert_eq!(pt.line_range(3), Some(14..19));

    // Verify chunk_at & chunk_before reconstruct exact text.
    let mut forward = alloc::string::String::new();
    let mut pos = 0;
    while pos < pt.len() {
        let chunk = pt.chunk_at(pos);
        assert!(!chunk.is_empty());
        forward.push_str(chunk);
        pos += chunk.len();
    }
    assert_eq!(forward, "alpha\none\ntwo\nbeta\ngamma\ndelta");

    let mut backward = alloc::vec::Vec::new();
    let mut rpos = pt.len();
    while rpos > 0 {
        let chunk = pt.chunk_before(rpos);
        assert!(!chunk.is_empty());
        backward.push(chunk);
        rpos -= chunk.len();
    }
    backward.reverse();
    assert_eq!(backward.concat(), forward);

    // Invalid ranges/boundaries return explicit errors.
    assert_eq!(
        pt.replace(5..3, ""),
        Err(TextEditError::InvalidRange { start: 5, end: 3 })
    );
    assert_eq!(
        pt.replace(pt.len() + 1..pt.len() + 1, "x"),
        Err(TextEditError::InvalidBoundary {
            offset: pt.len() + 1
        })
    );

    // Fast O(1) reset back to static base pointer.
    let reset = pt.replace(0..pt.len(), SRC).unwrap().unwrap();
    assert_eq!(reset.new_line_count, 4);
    assert_eq!(pt.len(), SRC.len());
    assert_eq!(pt.line_count(), 4);
    assert_eq!(pt.chunk_at(0), SRC);
}

#[test]
fn piece_table_matches_indexed_buffer_on_utf8_empty_and_trailing_newlines() {
    use crate::ui::widgets::text_document::IndexedTextBuffer;

    static BASE: &str = "你好\n🚀rust\n";
    static STARTS: [u32; 3] = [0, 7, 16];

    let mut pt = PieceTableBackend::from_static(BASE, &STARTS);
    let mut idx = IndexedTextBuffer::from_text(BASE);

    let assert_parity = |pt: &PieceTableBackend, idx: &IndexedTextBuffer| {
        assert_eq!(pt.len(), idx.len());
        assert_eq!(pt.line_count(), idx.line_count());
        for b in 0..=idx.len() + 2 {
            assert_eq!(
                pt.is_char_boundary(b),
                idx.is_char_boundary(b),
                "boundary {b}"
            );
            if b <= idx.len() && idx.is_char_boundary(b) {
                assert_eq!(pt.byte_to_line(b), idx.byte_to_line(b), "byte_to_line {b}");
            }
        }
        for l in 0..=idx.line_count() + 1 {
            assert_eq!(pt.line_range(l), idx.line_range(l), "line_range {l}");
        }
        let mut pt_text = alloc::string::String::new();
        let mut pos = 0;
        while pos < pt.len() {
            let chunk = pt.chunk_at(pos);
            assert!(!chunk.is_empty());
            pt_text.push_str(chunk);
            pos += chunk.len();
        }
        let mut idx_text = alloc::string::String::new();
        pos = 0;
        while pos < idx.len() {
            let chunk = idx.chunk_at(pos);
            idx_text.push_str(chunk);
            pos += chunk.len();
        }
        assert_eq!(pt_text, idx_text);
    };

    assert_parity(&pt, &idx);

    // Mid-UTF-8 boundary must fail identically on both backends.
    assert_eq!(
        pt.replace(1..1, "x"),
        Err(TextEditError::InvalidBoundary { offset: 1 })
    );
    assert_eq!(
        pt.replace(0..8, "x"),
        Err(TextEditError::InvalidBoundary { offset: 8 })
    );

    // Sequence of inserts and splits across base/added pieces.
    for (r, s) in [(7..7, "⚡\n"), (0..6, "世界")] {
        assert_eq!(pt.replace(r.clone(), s), idx.replace(r, s));
        assert_parity(&pt, &idx);
    }

    // Delete entire buffer down to empty and verify empty-buffer invariants.
    let full = 0..pt.len();
    assert_eq!(pt.replace(full.clone(), ""), idx.replace(full, ""));
    assert_eq!(pt.len(), 0);
    assert_eq!(pt.line_count(), 1);
    assert_parity(&pt, &idx);

    // Re-insert multi-line UTF-8 text into empty piece table.
    assert_eq!(
        pt.replace(0..0, "alpha\n🚀\nomega"),
        idx.replace(0..0, "alpha\n🚀\nomega")
    );
    assert_parity(&pt, &idx);

    // Empty static base construction.
    static EMPTY: &str = "";
    static EMPTY_STARTS: [u32; 1] = [0];
    let mut empty_pt = PieceTableBackend::from_static(EMPTY, &EMPTY_STARTS);
    let mut empty_idx = IndexedTextBuffer::from_text(EMPTY);
    assert_parity(&empty_pt, &empty_idx);
    assert_eq!(
        empty_pt.replace(0..0, "hi\n"),
        empty_idx.replace(0..0, "hi\n")
    );
    assert_parity(&empty_pt, &empty_idx);
}

#[test]
fn motion_curves_stay_bounded_and_symmetric() {
    assert_eq!(smootherstep_q16(0, 88), 0);
    assert_eq!(smootherstep_q16(88, 88), 65_536);
    assert_eq!(smootherstep_q16(44, 88), 32_768);
    let mut prev = 0;
    for step in 1..=88 {
        let cur = smootherstep_q16(step, 88);
        assert!(cur >= prev, "non-monotonic smootherstep at {step}");
        prev = cur;
    }

    assert_eq!(bell_curve_px(0, 91, 2, 18), 2);
    assert_eq!(bell_curve_px(90, 91, 2, 18), 2);
    assert_eq!(bell_curve_px(45, 91, 2, 18), 18);
    for frame in 0..91 {
        let px = bell_curve_px(frame, 91, 2, 18);
        assert!((2..=18).contains(&px));
    }
}

#[test]
fn desktop_layout_fits_across_viewports_and_themes() {
    for (w, h) in [(320, 568), (480, 320), (640, 400), (1024, 640)] {
        for theme in [Theme::dark(), Theme::light()] {
            let mut app = App::headless(w, h);
            let root = app.spawn_root().id();
            install(&mut app, root, false);
            app.set_root(root);
            app.set_theme(theme).unwrap();
            app.prepare_text_layout().unwrap();
            app.try_step().unwrap();
            assert_text_layouts_fit(&app.world);
        }
    }
}

fn tap_button<B: crate::surface::Surface, F: crate::app::RendererFactory<B>>(
    app: &mut App<B, F>,
    id: &'static str,
) {
    let entity = app.world.find_by_id(id).expect("toolbar button id");
    crate::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &crate::input::event::gesture::GestureEvent::Tap {
            x: crate::types::Fixed::ZERO,
            y: crate::types::Fixed::ZERO,
            target: entity,
        },
        0,
    )
    .unwrap();
    crate::__macro_support::flush_entity_events(&mut app.world).unwrap();
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    app.try_step().unwrap();
}

#[test]
fn desktop_split_view_shares_document_and_uses_divider_and_both_scrollbars() {
    use crate::ui::ComputedRect;
    use crate::ui::widgets::code_editor::CodeEditorCommand;
    use crate::ui::widgets::{CodeEditor, Divider, Scrollbar, ScrollbarAxes};

    let mut app = App::headless(640, 400);
    let root = app.spawn_root().id();
    install(&mut app, root, false);
    app.set_root(root);
    app.prepare_text_layout().unwrap();
    app.try_step().unwrap();

    // Verify Divider replaced manual 1px Views and primary editor uses Scrollbar::both().
    assert!(
        app.world.query::<Divider>().collect().len() >= 3,
        "desktop code_editor must use built-in Divider rules"
    );
    let primary = app.world.find_by_id("code_editor_view").unwrap();
    let split = app.world.find_by_id("code_editor_split_view").unwrap();
    assert_eq!(
        app.world.get::<Scrollbar>(primary).map(|s| s.axes),
        Some(ScrollbarAxes::Both)
    );
    assert!(crate::ui::branch::is_authored_hidden(&app.world, split));
    let full_w = app.world.get::<ComputedRect>(primary).unwrap().0.w;

    // Toggle Split on -> both panes become visible side-by-side.
    tap_button(&mut app, "code_editor_split");
    assert!(!crate::ui::branch::is_authored_hidden(&app.world, split));
    let left_rect = app.world.get::<ComputedRect>(primary).unwrap().0;
    let right_rect = app.world.get::<ComputedRect>(split).unwrap().0;
    assert!(
        left_rect.w < full_w && right_rect.w > crate::types::Fixed::ZERO,
        "split panes should share horizontal space: full={full_w}, left={left_rect:?}, right={right_rect:?}"
    );
    assert!(right_rect.x > left_rect.x);
    assert_text_layouts_fit(&app.world);

    // Editing through the primary editor updates the shared document seen by the split editor.
    crate::ui::widgets::code_editor::config::apply_command_in_world(
        &mut app.world,
        primary,
        CodeEditorCommand::InsertText(alloc::string::String::from("// split sync\n")),
    );
    app.try_step().unwrap();
    let left_lines = app
        .world
        .get::<CodeEditor>(primary)
        .unwrap()
        .read(|d| d.line_count());
    let right_lines = app
        .world
        .get::<CodeEditor>(split)
        .unwrap()
        .read(|d| d.line_count());
    assert_eq!(left_lines, INITIAL_LINE_COUNT + 1);
    assert_eq!(right_lines, INITIAL_LINE_COUNT + 1);
}

#[test]
fn desktop_caret_popover_anchors_and_dismisses_cleanly() {
    use crate::input::event::input::{InputEvent, KEY_ESCAPE, KeyModifiers, PhysicalKey};
    use crate::ui::ComputedRect;
    use crate::ui::text_input::TextInputCaret;
    use crate::ui::widgets::{AnchorTarget, Popover};

    let mut app = App::headless(640, 400);
    let root = app.spawn_root().id();
    install(&mut app, root, false);
    app.set_root(root);
    app.prepare_text_layout().unwrap();
    app.try_step().unwrap();
    app.try_step().unwrap();

    let editor = app.world.find_by_id("code_editor_view").unwrap();
    let popover = app.world.find_by_id("code_editor_caret_popover").unwrap();
    assert!(crate::ui::branch::is_authored_hidden(&app.world, popover));
    assert_eq!(
        app.world.get::<Popover>(popover).map(|p| p.anchor),
        Some(AnchorTarget::Caret(editor))
    );

    // Open popover via Info button and render so CodeEditor publishes TextInputCaret.rect
    // and Popover::at_caret anchors beneath it.
    tap_button(&mut app, "code_editor_info");
    app.try_step().unwrap();
    app.render().unwrap();
    app.try_step().unwrap();
    app.render().unwrap();
    assert!(!crate::ui::branch::is_authored_hidden(&app.world, popover));
    let caret_rect = app
        .world
        .get::<TextInputCaret>(editor)
        .and_then(|c| c.rect)
        .expect("primary editor must publish caret rect");
    let pop_rect = app.world.get::<ComputedRect>(popover).unwrap().0;
    assert!(
        pop_rect.w > crate::types::Fixed::ZERO && pop_rect.h > crate::types::Fixed::ZERO,
        "caret popover must have non-empty layout: {pop_rect:?} (caret={caret_rect:?})"
    );
    assert!(
        pop_rect.y >= caret_rect.y + caret_rect.h - crate::types::Fixed::ONE,
        "Popover::at_caret should anchor below caret: caret={caret_rect:?}, pop={pop_rect:?}"
    );
    assert_text_layouts_fit(&app.world);

    // Pressing Escape dismisses the popover cleanly.
    app.send_input(InputEvent::Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
    app.try_step().unwrap();
    app.render().unwrap();
    assert!(
        crate::ui::branch::is_authored_hidden(&app.world, popover),
        "Escape must dismiss the caret popover"
    );
}

#[test]
fn desktop_language_cycle_and_read_only_toggle() {
    use crate::ui::Children;
    use crate::ui::widgets::code_editor::{CodeEditorCommand, EditorInputMode};
    use crate::ui::widgets::{CodeEditor, Text};

    let mut app = App::headless(640, 400);
    let root = app.spawn_root().id();
    install(&mut app, root, false);
    app.set_root(root);
    app.prepare_text_layout().unwrap();
    app.try_step().unwrap();

    let lang_btn = app.world.find_by_id("code_editor_lang").unwrap();
    let lang_text = app.world.get::<Children>(lang_btn).unwrap().0[0];
    let read_lang = |app: &App<_, _>| {
        app.world
            .get::<Text>(lang_text)
            .unwrap()
            .resolve(app.world.resource())
            .into_owned()
    };

    assert_eq!(read_lang(&app), "Rust");
    for expected in ["Py", "JSON", "TOML", "MD", "Diff", "Rust"] {
        tap_button(&mut app, "code_editor_lang");
        assert_eq!(read_lang(&app), expected);
    }

    // Toggle ReadOnly on -> CodeEditor switches to EditorInputMode::ReadOnly and rejects edits.
    let editor = app.world.find_by_id("code_editor_view").unwrap();
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .config
            .input_mode,
        EditorInputMode::Standard
    );
    tap_button(&mut app, "code_editor_ro");
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .config
            .input_mode,
        EditorInputMode::ReadOnly
    );
    let before_len = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .read(|d| d.len());
    crate::ui::widgets::code_editor::config::apply_command_in_world(
        &mut app.world,
        editor,
        CodeEditorCommand::InsertText(alloc::string::String::from("blocked")),
    );
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read(|d| d.len()),
        before_len,
        "ReadOnly mode must block text insertion"
    );

    // Toggle ReadOnly back off -> returns to Standard.
    tap_button(&mut app, "code_editor_ro");
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .config
            .input_mode,
        EditorInputMode::Standard
    );
}

#[test]
fn desktop_split_view_inherits_live_hud_settings() {
    use crate::ui::widgets::code_editor::{EditorInputMode, LineNumberMode};
    use crate::ui::widgets::{CodeEditor, CodeWrap};

    let mut app = App::headless(640, 400);
    let root = app.spawn_root().id();
    install(&mut app, root, false);
    app.set_root(root);
    app.prepare_text_layout().unwrap();
    app.try_step().unwrap();

    // Mutate language, wrap, line numbers, and ReadOnly BEFORE opening split view.
    tap_button(&mut app, "code_editor_lang"); // Rust -> Python
    tap_button(&mut app, "code_editor_wrap"); // None -> Viewport
    tap_button(&mut app, "code_editor_lines"); // Absolute -> Hybrid
    tap_button(&mut app, "code_editor_ro"); // Standard -> ReadOnly

    // Now open split view -> newly mounted pane must inherit all active settings.
    tap_button(&mut app, "code_editor_split");
    let split = app.world.find_by_id("code_editor_split_view").unwrap();
    let cfg = app.world.get::<CodeEditor>(split).unwrap().config;
    assert_eq!(cfg.wrap, CodeWrap::Viewport);
    assert_eq!(cfg.gutter.line_numbers, LineNumberMode::Hybrid);
    assert_eq!(cfg.input_mode, EditorInputMode::ReadOnly);
}

#[test]
fn compact_128x128_layout_fits_in_both_themes() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut app = App::headless(128, 128);
        let root = app.spawn_root().id();
        install_compact(&mut app, root, false);
        app.set_root(root);
        app.set_theme(theme).unwrap();
        app.prepare_text_layout().unwrap();
        app.try_step().unwrap();
        assert_text_layouts_fit(&app.world);
    }
}

#[test]
fn showcase_completes_full_9_act_100k_cycle_cleanly() {
    use core::sync::atomic::{AtomicU64, Ordering};

    static CLOCK_NS: AtomicU64 = AtomicU64::new(0);
    CLOCK_NS.store(0, Ordering::Relaxed);

    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::new(|| CLOCK_NS.load(Ordering::Relaxed)));
    let root = app.spawn_root().id();
    install_compact(&mut app, root, true);
    app.set_root(root);
    app.prepare_text_layout().unwrap();

    let mut max_scroll_px = 0i32;
    let mut reached_bottom = false;
    let mut saw_multi_cursor = false;
    let mut saw_edit_over_100k = false;

    for frame in 0..3_200u64 {
        CLOCK_NS.store(frame * 16_666_667, Ordering::Relaxed);
        app.try_step().unwrap();

        if let Some(editor) = app.world.find_by_id("code_editor_view") {
            if let Some(offset) = app
                .world
                .get::<crate::input::event::scroll::ScrollOffset>(editor)
            {
                let y = offset.y.to_int();
                max_scroll_px = max_scroll_px.max(y);
                if y >= 990_000 {
                    reached_bottom = true;
                }
            }
            if let Some(ce) = app.world.get::<crate::ui::widgets::CodeEditor>(editor) {
                if ce.selections().len() >= 2 {
                    saw_multi_cursor = true;
                }
                if ce.read(|doc| doc.line_count()) > INITIAL_LINE_COUNT {
                    saw_edit_over_100k = true;
                }
            }
        }

        if app
            .world
            .resource::<ShowcasePlayer>()
            .is_some_and(|p| p.completed_cycles() >= 1)
        {
            break;
        }
    }

    assert!(
        app.world
            .resource::<ShowcasePlayer>()
            .is_some_and(|p| p.completed_cycles() >= 1),
        "9-act showcase did not complete one full cycle within 3,200 frames"
    );
    assert!(
        reached_bottom,
        "expected warp scroll near 100k lines, max_scroll_px={max_scroll_px}"
    );
    assert!(saw_edit_over_100k, "expected live edit above 100,000 lines");
    assert!(saw_multi_cursor, "expected dual-cursor selection act");

    // Verify final post-reset state returned cleanly to 100,000 lines at top.
    CLOCK_NS.fetch_add(16_666_667, Ordering::Relaxed);
    app.try_step().unwrap();
    let editor = app.world.find_by_id("code_editor_view").unwrap();
    let ce = app
        .world
        .get::<crate::ui::widgets::CodeEditor>(editor)
        .unwrap();
    assert_eq!(ce.read(|doc| doc.line_count()), INITIAL_LINE_COUNT);
    assert_eq!(ce.selections().len(), 1);
}
