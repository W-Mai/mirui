use alloc::vec::Vec;

use super::data::{
    FILES, INITIAL_FILE, ProjectTree, TREE_NODE_COUNT, analyze_diagnostics,
    byte_to_line_col_1based, find_all_matches_into,
};
use crate::prelude::{TreeProjection, TreeSource};

#[test]
fn project_tree_diagnostics_and_search_helpers_work() {
    let mut expanded = [false; TREE_NODE_COUNT];
    expanded[0] = true;
    expanded[1] = true;
    expanded[3] = true;
    expanded[6] = true;
    let tree = ProjectTree { expanded };
    assert_eq!(tree.root_count(), 1);

    let mut projection = TreeProjection::with_capacity(TREE_NODE_COUNT);
    projection.rebuild(&tree);
    assert_eq!(projection.len(), TREE_NODE_COUNT);

    let (diags, errs, warns) = analyze_diagnostics(FILES[INITIAL_FILE].source);
    assert_eq!(errs, 0);
    assert_eq!(warns, 1);
    assert_eq!(diags.len(), 1);

    let (_, theme_errs, theme_warns) = analyze_diagnostics(FILES[4].source);
    assert_eq!(theme_errs, 1);
    assert_eq!(theme_warns, 1);

    let mut matches = Vec::new();
    find_all_matches_into(FILES[INITIAL_FILE].source, "grid", &mut matches);
    assert!(matches.len() >= 2, "expected multiple matches for `grid`");

    let (line, col) = byte_to_line_col_1based("alpha\nbeta", 8);
    assert_eq!((line, col), (2, 3));
}

#[cfg(feature = "tui")]
mod tui_tests {
    use super::super::setup_app;
    use super::TREE_NODE_COUNT;
    use crate::app::{App, RendererFactory};
    use crate::ecs::MonoClock;
    use crate::gallery::demos::assert_text_layouts_fit;
    use crate::input::event::focus::focus_entity;
    use crate::input::event::input::{
        InputEvent, KeyModifiers, PhysicalKey, PointerButton, PointerKind, TextCommitted,
    };
    use crate::prelude::{CodeEditor, Color, CursorShape, Fixed, Surface, TextInputCaret, Theme};
    use crate::surface::MemoryTuiSurface;
    use crate::ui::widgets::LazyList;

    fn is_visible<B: Surface, F: RendererFactory<B>>(app: &App<B, F>, id: &str) -> bool {
        app.find_by_id(id)
            .is_some_and(|e| !crate::ui::branch::is_hidden_in_tree(&app.world, e))
    }

    fn press_key<B: Surface, F: RendererFactory<B>>(
        app: &mut App<B, F>,
        physical: PhysicalKey,
        modifiers: KeyModifiers,
    ) {
        let code = match physical {
            PhysicalKey::Escape => crate::input::event::input::KEY_ESCAPE,
            PhysicalKey::Enter => crate::input::event::input::KEY_RETURN,
            PhysicalKey::ArrowLeft => crate::input::event::input::KEY_LEFT,
            PhysicalKey::ArrowRight => crate::input::event::input::KEY_RIGHT,
            _ => 0,
        };
        app.send_input(InputEvent::Key {
            code,
            physical: Some(physical),
            pressed: true,
            repeat: Some(false),
            modifiers: Some(modifiers),
        });
        app.send_input(InputEvent::Key {
            code,
            physical: Some(physical),
            pressed: false,
            repeat: Some(false),
            modifiers: Some(modifiers),
        });
    }

    fn click_point<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, x: Fixed, y: Fixed) {
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x,
            y,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x,
            y,
        });
    }

    fn click_entity<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, id: &str) {
        let entity = app
            .find_by_id(id)
            .unwrap_or_else(|| panic!("expected widget id `{id}`"));
        let rect = app
            .rect_of(entity)
            .unwrap_or_else(|| panic!("expected layout rect for `{id}`"));
        let cx = rect.x + rect.w / Fixed::from_int(2);
        let cy = rect.y + rect.h / Fixed::from_int(2);
        click_point(app, cx, cy);
    }

    fn mount_studio(
        cols: u16,
        rows: u16,
    ) -> App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory> {
        let mut app = App::new(MemoryTuiSurface::new(cols, rows));
        app.add_resource(MonoClock::manual(100_000_000));
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.set_root(root);
        app.try_step().unwrap();
        app.try_step().unwrap();
        app
    }

    fn sample_bg_colors(
        app: &App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory>,
    ) -> (Color, Color) {
        let grid = app.backend.grid();
        let header_bg = grid.get(0, 0).expect("header cell").bg();
        let body_bg = grid
            .get(grid.cols() / 2, grid.rows() / 2)
            .expect("body cell")
            .bg();
        (header_bg, body_bg)
    }

    #[test]
    fn renders_cleanly_across_viewports_and_themes() {
        for (cols, rows) in [(80, 24), (100, 30), (120, 36)] {
            let mut dark_app = mount_studio(cols, rows);
            dark_app.set_theme(Theme::dark()).unwrap();
            dark_app.try_step().unwrap();
            assert_text_layouts_fit(&dark_app.world);

            let dark_plain = dark_app.backend.to_plain_text();
            assert!(
                dark_plain.contains("mirui-studio"),
                "missing brand at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("EXPLORER"),
                "missing explorer at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("ansi_diff.rs"),
                "missing active file at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("EDIT"),
                "missing EDIT badge at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("UTF-8") && dark_plain.contains("Rust"),
                "missing status metadata at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                !dark_plain.contains('\u{00b7}'),
                "middot must never appear in UI copy at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                !dark_plain.contains("LIVE"),
                "fake LIVE pill must never appear at {cols}x{rows}:\n{dark_plain}"
            );

            let mut light_app = mount_studio(cols, rows);
            light_app.set_theme(Theme::light()).unwrap();
            light_app.try_step().unwrap();
            assert_text_layouts_fit(&light_app.world);

            assert_ne!(
                sample_bg_colors(&dark_app),
                sample_bg_colors(&light_app),
                "Theme::dark() and Theme::light() must render distinct TUI grids at {cols}x{rows}"
            );
        }
    }

    #[test]
    fn quiet_frame_emits_zero_ansi_diff() {
        let mut app = mount_studio(100, 30);
        app.backend.clear_ansi_output();

        app.try_step().unwrap();
        assert!(
            app.backend.ansi_output().is_empty(),
            "quiet frame emitted {} B ANSI diff",
            app.backend.ansi_output().len()
        );
        assert!(app.backend.last_ansi_frame().is_empty());

        // Even after clock advances, steady-state quiet frame emits 0 B ANSI diff.
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(1_500);
        app.try_step().unwrap();
        assert!(
            app.backend.ansi_output().is_empty(),
            "post-clock quiet frame emitted {} B ANSI diff",
            app.backend.ansi_output().len()
        );
    }

    #[test]
    fn switching_files_updates_buffer_and_preserves_edits() {
        let mut app = mount_studio(100, 30);
        let code_entity = app.find_by_id("tui_editor_code").expect("code editor");

        // Edit the initial active file (`ansi_diff.rs`).
        assert!(focus_entity(&mut app.world, code_entity));
        app.send_input(InputEvent::TextCommitted(TextCommitted::new(
            "// studio edit\n",
        )));
        app.try_step().unwrap();

        let edited_src = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .read_str(|s| alloc::string::String::from(s));
        assert!(edited_src.contains("// studio edit"));
        assert!(
            app.backend.to_plain_text().contains("modified*"),
            "statusline should report modified*"
        );

        // Switch to `lib.rs` via top tab.
        click_entity(&mut app, "tui_editor_tab_0");
        app.try_step().unwrap();
        let lib_src = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .read_str(|s| alloc::string::String::from(s));
        assert!(lib_src.contains("ENGINE_TAG"));
        assert!(!lib_src.contains("// studio edit"));
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_diag_badge").unwrap())
                .as_deref(),
            Some("clean")
        );

        // Switch via Project Explorer tree click on `theme.rs` (visible row 8).
        let tree = app.find_by_id("tui_editor_tree").expect("explorer tree");
        assert_eq!(
            app.world.get::<LazyList>(tree).unwrap().items.len(),
            TREE_NODE_COUNT
        );
        let tree_rect = app.rect_of(tree).expect("tree rect");
        click_point(
            &mut app,
            tree_rect.x + Fixed::from_int(6),
            tree_rect.y + Fixed::from_int(8),
        );
        app.try_step().unwrap();
        let theme_src = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .read_str(|s| alloc::string::String::from(s));
        assert!(theme_src.contains("resolve_token"));
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_diag_badge").unwrap())
                .as_deref(),
            Some("1E 1W")
        );

        // Switch back to `ansi_diff.rs` via top tab and confirm our earlier edit persisted.
        click_entity(&mut app, "tui_editor_tab_1");
        app.try_step().unwrap();
        let restored_src = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .read_str(|s| alloc::string::String::from(s));
        assert!(
            restored_src.contains("// studio edit"),
            "switching back must preserve edits to previous buffer"
        );
        assert!(app.backend.to_plain_text().contains("modified*"));

        // Ctrl+S marks the active buffer saved.
        press_key(
            &mut app,
            PhysicalKey::KeyS,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        );
        app.try_step().unwrap();
        assert!(app.backend.to_plain_text().contains("ansi_diff.rs saved"));
    }

    #[test]
    fn find_mode_has_zero_vertical_shift_and_finds_matches() {
        let mut app = mount_studio(100, 30);
        let code_entity = app.find_by_id("tui_editor_code").expect("code editor");
        let code_rect_before = app.rect_of(code_entity).expect("initial code rect");

        assert!(is_visible(&app, "tui_editor_file_bar"));
        assert!(!is_visible(&app, "tui_editor_find_bar"));

        // Open Find via Ctrl+F -> swaps in-place with exact 0-row shift on CodeEditor!
        press_key(
            &mut app,
            PhysicalKey::KeyF,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        );
        app.try_step().unwrap();
        assert!(!is_visible(&app, "tui_editor_file_bar"));
        assert!(is_visible(&app, "tui_editor_find_bar"));
        assert_eq!(
            app.rect_of(code_entity),
            Some(code_rect_before),
            "opening Find mode must cause 0-row vertical shift on CodeEditor"
        );
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_mode_badge").unwrap())
                .as_deref(),
            Some("FIND")
        );
        assert_eq!(
            app.focused(),
            app.find_by_id("tui_editor_find_input"),
            "Ctrl+F must focus the inline Find input"
        );

        // Type query into the focused inline Find input and verify real matches in `ansi_diff.rs`.
        app.send_input(InputEvent::TextCommitted(TextCommitted::new("grid")));
        app.try_step().unwrap();
        let count_first = app
            .text_of(app.find_by_id("tui_editor_match_count").unwrap())
            .expect("match count")
            .into_owned();
        assert!(
            count_first.starts_with("1/"),
            "expected match badge starting with `1/`, got `{count_first}`"
        );
        let first_sel = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .selections()
            .primary()
            .range();
        assert!(!first_sel.is_empty(), "first match must be selected");

        // Click Next -> advances selection to match 2.
        click_entity(&mut app, "tui_editor_find_next");
        app.try_step().unwrap();
        let count_second = app
            .text_of(app.find_by_id("tui_editor_match_count").unwrap())
            .expect("match count")
            .into_owned();
        assert!(
            count_second.starts_with("2/"),
            "expected match badge starting with `2/`, got `{count_second}`"
        );
        let second_sel = app
            .world
            .get::<CodeEditor>(code_entity)
            .expect("code editor")
            .selections()
            .primary()
            .range();
        assert_ne!(first_sel, second_sel, "Next must jump to a distinct match");

        // Click Prev -> returns to match 1.
        click_entity(&mut app, "tui_editor_find_prev");
        app.try_step().unwrap();
        assert_eq!(
            app.world
                .get::<CodeEditor>(code_entity)
                .expect("code editor")
                .selections()
                .primary()
                .range(),
            first_sel
        );

        // Escape closes Find mode with 0-row shift and restores EDIT mode.
        press_key(&mut app, PhysicalKey::Escape, KeyModifiers::default());
        app.try_step().unwrap();
        assert!(is_visible(&app, "tui_editor_file_bar"));
        assert!(!is_visible(&app, "tui_editor_find_bar"));
        assert_eq!(
            app.rect_of(code_entity),
            Some(code_rect_before),
            "closing Find mode must keep 0-row vertical shift on CodeEditor"
        );
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_mode_badge").unwrap())
                .as_deref(),
            Some("EDIT")
        );
        assert_eq!(
            app.focused(),
            Some(code_entity),
            "Escape must return focus to CodeEditor"
        );
    }

    #[test]
    fn toggling_caret_switches_bar_and_block() {
        let mut app = mount_studio(100, 30);
        let code_entity = app.find_by_id("tui_editor_code").expect("code editor");

        assert_eq!(
            app.world
                .get::<TextInputCaret>(code_entity)
                .expect("code editor caret")
                .shape,
            CursorShape::Bar
        );
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_caret_badge").unwrap())
                .as_deref(),
            Some("BAR")
        );

        click_entity(&mut app, "tui_editor_btn_caret");
        app.try_step().unwrap();
        assert_eq!(
            app.world
                .get::<TextInputCaret>(code_entity)
                .expect("code editor caret")
                .shape,
            CursorShape::Block
        );
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_caret_badge").unwrap())
                .as_deref(),
            Some("BLK")
        );
        assert_eq!(app.backend.cursor_shape(), Some(CursorShape::Block));

        click_entity(&mut app, "tui_editor_btn_caret");
        app.try_step().unwrap();
        assert_eq!(
            app.world
                .get::<TextInputCaret>(code_entity)
                .expect("code editor caret")
                .shape,
            CursorShape::Bar
        );
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_caret_badge").unwrap())
                .as_deref(),
            Some("BAR")
        );
        assert_eq!(app.backend.cursor_shape(), Some(CursorShape::Bar));
    }

    #[test]
    fn explorer_toggle_and_toolbar_controls_work() {
        let mut app = mount_studio(100, 30);
        let code_entity = app.find_by_id("tui_editor_code").expect("code editor");
        let width_with_explorer = app.rect_of(code_entity).expect("code rect").w;

        // Ctrl+B collapses the explorer pane and expands CodeEditor to full width.
        press_key(
            &mut app,
            PhysicalKey::KeyB,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        );
        app.try_step().unwrap();
        assert!(!is_visible(&app, "tui_editor_explorer"));
        assert!(app.rect_of(code_entity).expect("expanded rect").w > width_with_explorer);
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_ratio_badge").unwrap())
                .as_deref(),
            Some("FULL")
        );

        // Ctrl+B restores explorer pane.
        press_key(
            &mut app,
            PhysicalKey::KeyB,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        );
        app.try_step().unwrap();
        assert!(is_visible(&app, "tui_editor_explorer"));
        assert_eq!(
            app.rect_of(code_entity).expect("restored rect").w,
            width_with_explorer
        );

        // Toggle Wrap and cycle Line# via top toolbar buttons.
        click_entity(&mut app, "tui_editor_btn_wrap");
        app.try_step().unwrap();
        assert_eq!(
            app.text_of(app.find_by_id("tui_editor_wrap_badge").unwrap())
                .as_deref(),
            Some("Wrap")
        );
        assert_eq!(
            app.world
                .get::<CodeEditor>(code_entity)
                .unwrap()
                .config
                .wrap,
            crate::prelude::CodeWrap::Viewport
        );

        click_entity(&mut app, "tui_editor_btn_lines");
        app.try_step().unwrap();
        assert_eq!(
            app.world
                .get::<CodeEditor>(code_entity)
                .unwrap()
                .config
                .gutter
                .line_numbers,
            crate::prelude::LineNumberMode::Relative
        );
        click_entity(&mut app, "tui_editor_btn_lines");
        app.try_step().unwrap();
        assert_eq!(
            app.world
                .get::<CodeEditor>(code_entity)
                .unwrap()
                .config
                .gutter
                .line_numbers,
            crate::prelude::LineNumberMode::None
        );
    }
}
