use mirui::app::AppLayer;
use mirui::input::event::focus::focus_entity;
use mirui::input::event::input::{
    InputEvent, KEY_BACKSPACE, KEY_RETURN, KeyModifiers, PhysicalKey,
};
use mirui::input::event::scroll::{ScrollBounds, ScrollOffset};
use mirui::prelude::*;
#[cfg(feature = "tui")]
use mirui::surface::MemoryTuiSurface;
use mirui::ui::text_input::TextInputCaret;
use mirui::ui::widgets::TextDocument;
use mirui::ui::widgets::code_editor::{
    Changed as CodeEditorChanged, CursorMoved, EditorCursor, SearchQuery, SelectionSet,
};
use mirui::ui::{ComputedRect, HitTarget, InteractionFeedback, InteractionState};
use mirui_test_support::alloc_track::tracked_allocations;

fn press_key<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    code: u32,
    physical: Option<PhysicalKey>,
    modifiers: KeyModifiers,
) {
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: true,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: false,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
}

fn commit_text<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, text: &'static str) {
    app.send_input(InputEvent::TextCommitted(TextCommitted::new(text)));
}

fn sized(w: i32, h: i32) -> Style {
    Style {
        layout: LayoutStyle {
            width: Dimension::Px(Fixed::from_int(w)),
            height: Dimension::Px(Fixed::from_int(h)),
            ..LayoutStyle::default()
        },
        ..Style::default()
    }
}

#[model]
struct EditorEventLog {
    #[observe]
    changed_count: u32,
    #[observe]
    last_line: u32,
}

#[model]
impl EditorEventLog {
    fn on_changed(&mut self) {
        self.changed_count += 1;
    }

    fn on_cursor(&mut self, line: u32) {
        self.last_line = line;
    }
}

#[event]
fn record_changed(log: model!(EditorEventLog), _ev: event!(CodeEditorChanged)) {
    log.on_changed();
}

#[event]
fn record_cursor(log: model!(EditorEventLog), ev: event!(CursorMoved)) {
    log.on_cursor(ev.line);
}

#[test]
fn code_editor_gui_render_typing_auto_indent_undo_redo_and_events() {
    let mut app = App::headless(320, 180);
    let root = app.spawn_root().id();
    let log = app
        .add_model(EditorEventLog {
            changed_count: 0,
            last_line: 0,
        })
        .finish();

    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text("fn main() {\n    let x = 1;\n}\n")
                .syntax(SyntaxLanguage::Rust)
                .diagnostics(vec![CodeDiagnostic::new(
                    16..21,
                    DiagnosticSeverity::Warning,
                    "unused",
                )])
                .gutter_marks(vec![GutterMark::new(1, GutterMarkKind::Modified)])
                .style(sized(300, 160))
                .on_event(CodeEditor::Changed, record_changed::callback(log.clone()))
                .on_event(
                    CodeEditor::CursorMoved,
                    record_cursor::callback(log.clone()),
                ),
        )
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();

    // Move to end of line 1 (`    let x = 1;`) and press Enter -> auto-indents 4 spaces!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        KeyModifiers::default(),
    );
    press_key(&mut app, 0, Some(PhysicalKey::End), KeyModifiers::default());
    app.step();
    assert_eq!(log.last_line(), 1);

    press_key(
        &mut app,
        KEY_RETURN,
        Some(PhysicalKey::Enter),
        KeyModifiers::default(),
    );
    commit_text(&mut app, "let y = 2;");
    app.step();
    app.render().unwrap();

    let text_after = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .read_str(|s| String::from(s));
    assert!(
        text_after.contains("    let x = 1;\n    let y = 2;\n"),
        "expected auto-indented line, got:\n{text_after}"
    );
    assert!(log.changed_count() >= 2);
    assert_eq!(log.last_line(), 2);

    // Backspace deletes last char, Ctrl+Z undoes cleanly!
    press_key(
        &mut app,
        KEY_BACKSPACE,
        Some(PhysicalKey::Backspace),
        KeyModifiers::default(),
    );
    app.step();
    assert!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read_str(|s| s.contains("    let y = 2\n"))
    );

    let ctrl = KeyModifiers {
        control: true,
        ..KeyModifiers::default()
    };
    press_key(&mut app, 0, Some(PhysicalKey::KeyZ), ctrl);
    app.step();
    app.render().unwrap();
    assert!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read_str(|s| s.contains("    let y = 2;\n"))
    );
}

#[cfg(feature = "tui")]
#[test]
fn code_editor_tui_gutter_soft_wrap_continuation_rows_and_visual_nav() {
    let mut app = App::new(MemoryTuiSurface::new(36, 10));
    let root = app.spawn_root().id();

    let long_src = "fn wrap_demo(alpha: usize, beta: usize) -> usize {\n    alpha + beta\n}\n";
    let editor = app.compose(root, |cx| {
        cx.spawn((
            CodeEditor::build()
                .text(long_src)
                .syntax(SyntaxLanguage::Rust)
                .soft_wrap(CodeWrap::Viewport)
                .diagnostics(vec![CodeDiagnostic::new(
                    0..2,
                    DiagnosticSeverity::Error,
                    "err",
                )])
                .gutter_marks(vec![GutterMark::new(0, GutterMarkKind::Added)])
                .style(sized(36, 10)),
            Scrollbar::both(),
        ))
    });

    app.step();
    app.render().unwrap();

    // Line 0 wraps across >= 2 visual rows inside a 36-col viewport (with ~7-col gutter).
    let vrows = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .visual_row_count();
    assert!(
        vrows >= 4,
        "expected wrapped visual rows >= 4 for long line + 2 short lines, got {vrows}"
    );

    // Horizontal ScrollBounds must be suppressed under CodeWrap::Viewport!
    let bounds = app.world.get::<ScrollBounds>(editor).unwrap();
    assert_eq!(
        bounds.max_x,
        Fixed::ZERO,
        "CodeWrap::Viewport must suppress horizontal overflow"
    );

    // Inspect the rendered TUI grid: row 0 shows line number '1' + 'E', while row 1
    // (wrapped continuation of line 0) leaves line number blank & keeps diff marker continuous!
    let row0 = app.backend.row_text(0);
    let row1 = app.backend.row_text(1);
    assert!(
        row0.contains('1') && row0.contains('E'),
        "row 0 should show gutter line number '1' and Error sign 'E': {row0:?}"
    );
    assert!(
        row0.contains("fn wrap_demo("),
        "multi-token syntax spans must preserve horizontal offsets: {row0:?}"
    );
    let divider_col = row0.find('│').expect("gutter divider │ must render in TUI");
    let row1_gutter: String = row1.chars().take(divider_col).collect();
    assert!(
        !row1_gutter.chars().any(|c| c.is_ascii_digit()),
        "wrapped continuation sub-row must leave line number blank, got gutter: {row1_gutter:?}"
    );
    assert!(
        row1_gutter.contains('▎'),
        "diff bar must stay continuous across wrapped continuation rows: {row1_gutter:?}"
    );

    // Visual ArrowDown stays on logical line 0 (moving into sub-row 1) before jumping to line 1!
    focus_entity(&mut app.world, editor);
    app.step();
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .primary_line_col()
            .0,
        0
    );
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        KeyModifiers::default(),
    );
    app.step();
    let (line_after_one_down, col_after_one_down) = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .primary_line_col();
    assert_eq!(
        line_after_one_down, 0,
        "first visual ArrowDown on wrapped line 0 must move to continuation sub-row of line 0"
    );
    assert!(
        col_after_one_down > 0,
        "moving to wrapped sub-row 1 must advance byte column within line 0"
    );
}

#[test]
fn code_editor_split_pane_shared_document_sync_undo_and_is_clean() {
    let mut app = App::headless(360, 180);
    let root = app.spawn_root().id();

    let mut raw_doc = TextDocument::indexed_from("let a = 1;\nlet b = 2;\n");
    raw_doc.enable_history(mirui::core::history::HistoryLimits::EDITOR_DEFAULT);
    raw_doc.mark_saved();
    let doc = app.add_model(raw_doc).finish();
    assert!(doc.history_summary().is_clean);

    let pane = app.compose(root, |cx| {
        ui! {
            SplitPane (width: 360, height: 180)
        }
    });
    let (left_ed, right_ed) = app.compose(pane, |sub| {
        let left = sub.spawn(
            CodeEditor::build_with(doc.clone())
                .syntax(SyntaxLanguage::Rust)
                .style(sized(170, 180)),
        );
        let right = sub.spawn(
            CodeEditor::build_with(doc.clone())
                .syntax(SyntaxLanguage::Rust)
                .soft_wrap(CodeWrap::Viewport)
                .style(sized(170, 180)),
        );
        (left, right)
    });

    app.step();
    app.render().unwrap();

    // Edit in left pane -> right pane immediately sees the same text, and doc is dirty!
    focus_entity(&mut app.world, left_ed);
    app.step();
    commit_text(&mut app, "// shared\n");
    app.step();
    app.render().unwrap();

    assert!(
        app.world
            .get::<CodeEditor>(right_ed)
            .unwrap()
            .read_str(|s| s.starts_with("// shared\nlet a = 1;"))
    );
    assert!(!doc.history_summary().is_clean);

    // Undo from right pane -> reverts left pane's edit and restores `is_clean`!
    app.world
        .get_mut::<CodeEditor>(right_ed)
        .unwrap()
        .execute_command(CodeEditorCommand::Undo)
        .unwrap();
    app.step();
    app.render().unwrap();

    assert!(
        app.world
            .get::<CodeEditor>(left_ed)
            .unwrap()
            .read_str(|s| s == "let a = 1;\nlet b = 2;\n")
    );
    assert!(doc.history_summary().is_clean);
}

#[test]
fn code_editor_scrollbar_and_popover_caret_anchoring() {
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();

    let mut big_src = String::new();
    for i in 0..80 {
        big_src.push_str(&format!("let line_{i:02} = {i};\n"));
    }

    let editor = app.compose(root, |cx| {
        cx.spawn((
            CodeEditor::build()
                .text(&big_src)
                .syntax(SyntaxLanguage::Rust)
                .style(sized(280, 140)),
            Scrollbar::both(),
        ))
    });

    let top = app.spawn_layer(AppLayer::Top).id();
    let popup = app.compose(top, |cx| {
        ui! {
            View (width: 100, height: 32) [
                Popover::at_caret(editor).with_placement(Placement::BottomStart),
            ] {
                Text ("autocomplete")
            }
        }
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();
    app.render().unwrap();
    // Second render propagates newly synced `TextInputCaret.rect` into Popover layout.
    app.step();
    app.render().unwrap();

    // Virtualized scroll bounds exceed viewport height (80 lines >> 140px).
    let bounds = app.world.get::<ScrollBounds>(editor).unwrap();
    assert!(
        bounds.max_y > Fixed::from_int(200),
        "expected large virtual vertical ScrollBounds, got max_y={}",
        bounds.max_y
    );

    // `TextInputCaret.rect` is populated in surface space, and Popover anchored near it!
    let caret_rect = app
        .world
        .get::<TextInputCaret>(editor)
        .and_then(|c| c.rect)
        .expect("CodeEditor must publish TextInputCaret.rect");
    let popup_rect = app.world.get::<ComputedRect>(popup).unwrap().0;
    assert!(
        popup_rect.y >= caret_rect.y + caret_rect.h - Fixed::ONE,
        "Popover::at_caret must place popup below caret: caret={caret_rect:?}, popup={popup_rect:?}"
    );
    assert!(
        (popup_rect.x - caret_rect.x).abs() <= Fixed::from_int(8),
        "Popover::at_caret x should track caret x: caret={caret_rect:?}, popup={popup_rect:?}"
    );
}

#[event]
fn dispatch_vim_chord(
    ev: event!(KeymapTriggered),
    editors: query!(Entity, CodeEditor),
    commands: commands!(),
) {
    let Some((editor, _)) = editors.into_iter().next() else {
        return;
    };
    match ev.action {
        "editor.top" => commands.code_editor(editor, CodeEditorCommand::JumpToLine(0)),
        "editor.comment" => commands.code_editor(editor, CodeEditorCommand::ToggleLineComment),
        _ => {}
    }
}

#[test]
fn code_editor_custom_mode_with_keymap_plugin_and_commands() {
    let mut app = App::headless(280, 140);
    app.world.insert_resource(MonoClock::manual(100_000_000));
    app.add_plugin(
        KeymapPlugin::new()
            .with_timeout_ms(500)
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyG),
                ),
                "editor.top",
                "Top",
            ))
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::Slash)),
                "editor.comment",
                "Comment",
            )),
    );
    app.on_event(KeymapTriggered::EVENT, dispatch_vim_chord::callback());

    let root = app.spawn_root().id();
    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text("fn a() {}\nfn b() {}\nfn c() {}\n")
                .syntax(SyntaxLanguage::Rust)
                .input_mode(EditorInputMode::Custom)
                .style(sized(260, 120)),
        )
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();

    // Jump to line 2 first.
    app.world
        .get_mut::<CodeEditor>(editor)
        .unwrap()
        .execute_command(CodeEditorCommand::JumpToLine(2))
        .unwrap();
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .primary_line_col()
            .0,
        2
    );

    // Direct typing is ignored in EditorInputMode::Custom!
    commit_text(&mut app, "IGNORED");
    app.step();
    assert!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read_str(|s| !s.contains("IGNORED"))
    );

    // Keymap chord `g g` dispatches CodeEditorCommand::JumpToLine(0) cleanly!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    app.step();
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    app.step();
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .primary_line_col()
            .0,
        0
    );

    // `Ctrl+/` dispatches CodeEditorCommand::ToggleLineComment!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::Slash),
        KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
    );
    app.step();
    assert!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read_str(|s| s.starts_with("// fn a() {}"))
    );
}

#[test]
fn code_editor_steady_state_zero_heap_allocations_unwrapped_and_wrapped() {
    for wrap in [CodeWrap::None, CodeWrap::Viewport] {
        let mut app = App::headless(280, 140);
        let root = app.spawn_root().id();

        let mut src = String::new();
        for i in 0..120 {
            src.push_str(&format!(
                "pub fn compute_{i:03}(value: usize) -> usize {{ value.wrapping_mul({i}) + 1 }}\n"
            ));
        }

        let editor = app.compose(root, |cx| {
            let ed = CodeEditor::build()
                .text(&src)
                .syntax(SyntaxLanguage::Rust)
                .soft_wrap(wrap)
                .diagnostics(vec![CodeDiagnostic::new(
                    7..18,
                    DiagnosticSeverity::Warning,
                    "hint",
                )])
                .gutter_marks(vec![GutterMark::new(0, GutterMarkKind::Added)])
                .style(sized(260, 120));
            cx.spawn(ed)
        });
        app.world
            .get_mut::<CodeEditor>(editor)
            .unwrap()
            .set_search(SearchQuery::new("Ü"));

        // Warmup frames populate LineCache slots and layout/paint buffers.
        for _ in 0..3 {
            app.step();
            app.render().unwrap();
        }

        // Steady-state repaint on visual dirty MUST perform 0 heap allocations!
        let allocs = tracked_allocations(|| {
            app.world.insert(editor, mirui::ui::dirty::Dirty);
            app.render().unwrap();
        });
        assert_eq!(
            allocs, 0,
            "steady-state repaint under {wrap:?} must allocate 0 heap blocks, got {allocs}"
        );

        // Steady-state smooth scroll within warmed cache window MUST also allocate 0!
        // First warm a scroll offset so the slot pool has full capacity for visible lines.
        app.world.get_mut::<ScrollOffset>(editor).unwrap().y = Fixed::from_int(32);
        app.world.insert(editor, mirui::ui::dirty::Dirty);
        app.render().unwrap();

        let scroll_allocs = tracked_allocations(|| {
            app.world.get_mut::<ScrollOffset>(editor).unwrap().y = Fixed::from_int(48);
            app.world.insert(editor, mirui::ui::dirty::Dirty);
            app.render().unwrap();
        });
        assert_eq!(
            scroll_allocs, 0,
            "steady-state scroll under {wrap:?} must allocate 0 heap blocks, got {scroll_allocs}"
        );
    }
}

#[test]
fn code_editor_typing_emoji_cjk_zwj_home_end_and_backspace_never_panics() {
    let mut app = App::headless(320, 160);
    let root = app.spawn_root().id();
    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text("fn f() {}")
                .syntax(SyntaxLanguage::Rust)
                .soft_wrap(CodeWrap::Viewport)
                .style(sized(300, 140)),
        )
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();

    // Commit multi-byte emojis (4B rocket, 8B skin-tone thumbs-up, ZWJ family, CJK) and render
    // after each commit (triggering `find_matching_bracket` right after each emoji).
    for token in ["🚀", "👍🏽", "👨‍👩‍👧‍👦", "你好"] {
        commit_text(&mut app, token);
        app.step();
        app.render().unwrap();
    }

    // Move to EOF (line without trailing '\n' ending in ASCII/emoji), commit emoji at EOF,
    // press End/Home (exercises UTF-8-safe CRLF/LF trimming in `move_home_end`), then Backspace.
    press_key(&mut app, 0, Some(PhysicalKey::End), KeyModifiers::default());
    app.step();
    commit_text(&mut app, "🎉");
    app.step();
    app.render().unwrap();

    press_key(&mut app, 0, Some(PhysicalKey::End), KeyModifiers::default());
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::Home),
        KeyModifiers::default(),
    );
    press_key(&mut app, 0, Some(PhysicalKey::End), KeyModifiers::default());
    press_key(
        &mut app,
        KEY_BACKSPACE,
        Some(PhysicalKey::Backspace),
        KeyModifiers::default(),
    );
    app.step();
    app.render().unwrap();

    let final_text = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .read_str(|s| String::from(s));
    assert_eq!(final_text, "🚀👍🏽👨‍👩‍👧‍👦你好fn f() {}");
}

#[test]
fn code_editor_has_no_hover_highlight_or_interaction_feedback() {
    let mut app = App::headless(300, 160);
    let root = app.spawn_root().id();
    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text("fn main() {}\n")
                .syntax(SyntaxLanguage::Rust)
                .style(sized(280, 140)),
        )
    });

    app.step();
    app.render().unwrap();

    assert!(app.world.has::<HitTarget>(editor));
    assert!(
        !app.world.has::<InteractionFeedback>(editor),
        "CodeEditor must not attach InteractionFeedback (pointer hover must not brighten editor)"
    );

    // Hover over the editor center -> no Hovered InteractionState and no spurious Dirty repaint!
    app.send_input(InputEvent::PointerMove {
        kind: mirui::input::event::input::PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(100),
        y: Fixed::from_int(60),
    });
    app.step();
    assert!(!app.world.has::<InteractionState>(editor));
    assert!(!app.world.has::<mirui::ui::dirty::Dirty>(editor));
}

#[cfg(feature = "tui")]
#[test]
fn code_editor_soft_wrap_arrow_up_never_traps_and_tui_secondary_cursor_preserves_glyph() {
    let mut app = App::new(MemoryTuiSurface::new(36, 10));
    let root = app.spawn_root().id();

    let src = "fn alpha_beta_gamma_delta(x: usize) -> usize {\n    return x;\n}\n";
    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text(src)
                .syntax(SyntaxLanguage::Rust)
                .soft_wrap(CodeWrap::Viewport)
                .style(sized(36, 10)),
        )
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();

    // Move to end of line 0 (which sits on wrapped sub-row >= 1), then press ArrowUp!
    press_key(&mut app, 0, Some(PhysicalKey::End), KeyModifiers::default());
    app.step();
    let (l_end, col_end) = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .primary_line_col();
    assert_eq!(l_end, 0);
    assert!(col_end > 20);

    press_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowUp),
        KeyModifiers::default(),
    );
    app.step();
    let (l_up, col_up) = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .primary_line_col();
    assert_eq!(l_up, 0);
    assert!(
        col_up < col_end,
        "ArrowUp from wrapped continuation row must step onto sub-row 0 without trapping: {col_up} vs {col_end}"
    );

    // Add secondary cursor on line 1 and render TUI: underlying character on line 1 must stay visible!
    app.world
        .get_mut::<CodeEditor>(editor)
        .unwrap()
        .execute_command(CodeEditorCommand::JumpToLine(0))
        .unwrap();
    app.world
        .get_mut::<CodeEditor>(editor)
        .unwrap()
        .execute_command(CodeEditorCommand::AddCursorBelow)
        .unwrap();
    app.step();
    app.render().unwrap();

    let plain = app.backend.to_plain_text();
    assert!(
        plain.contains("return x;"),
        "TUI secondary cursor must tint cell background without erasing underlying text:\n{plain}"
    );
}

#[test]
fn code_editor_overlapping_multicursor_backspace_select_all_and_custom_mode_arrows() {
    let mut app = App::headless(300, 140);
    let root = app.spawn_root().id();
    let editor = app.compose(root, |cx| {
        cx.spawn(
            CodeEditor::build()
                .text("hello\nworld\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n")
                .style(sized(280, 60)),
        )
    });

    app.step();
    app.render().unwrap();
    focus_entity(&mut app.world, editor);
    app.step();

    // Place two overlapping word-backspace cursors at offsets 2 and 5 in `"hello"`, then Ctrl+Backspace.
    let mut sel = SelectionSet::single(EditorCursor::caret(2));
    sel.add(EditorCursor::caret(5));
    app.world
        .get_mut::<CodeEditor>(editor)
        .unwrap()
        .set_selections(sel);
    press_key(
        &mut app,
        KEY_BACKSPACE,
        Some(PhysicalKey::Backspace),
        KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
    );
    app.step();
    assert!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .read_str(|s| s.starts_with("\nworld\n")),
        "overlapping Ctrl+Backspace across multi-cursors must merge cleanly and delete `hello`"
    );

    // In EditorInputMode::Custom, ArrowDown must NOT be stolen by Scroll's `scroll_key`.
    app.world
        .get_mut::<CodeEditor>(editor)
        .unwrap()
        .execute_command(CodeEditorCommand::SetInputMode(EditorInputMode::Custom))
        .unwrap();
    app.world.get_mut::<ScrollOffset>(editor).unwrap().y = Fixed::ZERO;
    app.step();
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        KeyModifiers::default(),
    );
    app.step();
    assert_eq!(
        app.world.get::<ScrollOffset>(editor).unwrap().y,
        Fixed::ZERO,
        "scroll_key must not hijack ArrowDown when CodeEditor is in Custom mode"
    );

    // `Ctrl+A` in Custom mode (where CodeEditor::key returns false) routes through
    // `delivery.rs` -> `Shortcut::SelectAll` -> `CodeEditor`'s `SelectAll` EntityRequest handler!
    press_key(
        &mut app,
        mirui::input::event::input::KEY_A,
        None,
        KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
    );
    app.step();
    let doc_len = app
        .world
        .get::<CodeEditor>(editor)
        .unwrap()
        .read(|d| d.len());
    assert_eq!(
        app.world
            .get::<CodeEditor>(editor)
            .unwrap()
            .selections()
            .primary()
            .range(),
        0..doc_len
    );
}

#[test]
fn code_editor_ui_macro_dsl_binds_document_syntax_wrap_and_esc_blur() {
    use mirui::app::plugins::KeyboardFocusPlugin;
    use mirui::input::event::focus::FocusState;
    use mirui::input::event::input::{KEY_ESCAPE, KEY_TAB};

    #[compose]
    fn editor_view(doc: model!(TextDocument)) -> Entity {
        ui! {
            CodeEditor (
                id: "dsl_editor",
                width: 320,
                height: 160,
                document: doc,
                syntax: SyntaxLanguage::Rust,
                soft_wrap: CodeWrap::Viewport,
                diagnostics: vec![CodeDiagnostic::error(0..2, "err")],
                gutter_marks: vec![GutterMark::new(0, GutterMarkKind::Added)]
            ) [
                Scrollbar::both(),
            ]
        }
    }

    let mut app = App::headless(360, 200);
    app.add_plugin(KeyboardFocusPlugin::new().with_escape_blur(true));
    let doc = app
        .add_model(TextDocument::indexed_from("fn main() {}\n"))
        .finish();
    let root = app.spawn_root().id();
    let editor = app.compose(root, editor_view(doc.clone()));
    app.step();

    assert_eq!(app.world.find_by_id("dsl_editor"), Some(editor));
    let ed = app
        .world
        .get::<CodeEditor>(editor)
        .expect("CodeEditor attached");
    assert_eq!(ed.config.wrap, CodeWrap::Viewport);
    ed.read_str(|s| assert_eq!(s, "fn main() {}\n"));

    // Focus editor: Tab indents, Esc blurs via KeyboardFocusPlugin.
    focus_entity(&mut app.world, editor);
    app.step();
    press_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        KeyModifiers::default(),
    );
    app.step();
    app.world
        .get::<CodeEditor>(editor)
        .unwrap()
        .read_str(|s| assert!(s.starts_with("    fn main()"), "Tab must indent: {s:?}"));

    press_key(
        &mut app,
        KEY_ESCAPE,
        Some(PhysicalKey::Escape),
        KeyModifiers::default(),
    );
    app.step();
    assert_eq!(
        app.world.resource::<FocusState>().and_then(|f| f.focused),
        None,
        "Esc must blur CodeEditor when KeyboardFocusPlugin has escape_blur enabled"
    );
}
