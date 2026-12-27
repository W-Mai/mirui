#[cfg(feature = "tui")]
mod tui_tests {
    use super::super::setup_app;
    use crate::app::{App, StepOutcome};
    use crate::ecs::MonoClock;
    use crate::input::event::focus::focus_entity;
    use crate::input::event::input::{
        InputEvent, KEY_ESCAPE, KEY_RETURN, KEY_TAB, KeyModifiers, PhysicalKey, PointerButton,
        PointerKind, TextCommitted,
    };
    use crate::prelude::Spinner;
    use crate::surface::{MemoryTuiSurface, TuiColor, TuiSurfaceBuilder};
    use crate::types::Fixed;
    use crate::ui::Theme;
    use crate::ui::widgets::TextEditing;

    fn mount_tui_agent(
        cols: u16,
        rows: u16,
    ) -> App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory> {
        let surface = MemoryTuiSurface::builder(cols, rows)
            .color(TuiColor::TrueColor)
            .build();
        let mut app = App::builder(surface).build();
        app.add_resource(MonoClock::manual(100_000_000));
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.set_root(root);
        app.try_step().unwrap();
        app
    }

    fn is_visible(
        app: &App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory>,
        id: &str,
    ) -> bool {
        app.find_by_id(id)
            .is_some_and(|e| !crate::ui::branch::is_hidden_in_tree(&app.world, e))
    }

    fn click_entity(
        app: &mut App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory>,
        id: &str,
    ) {
        let entity = app
            .find_by_id(id)
            .unwrap_or_else(|| panic!("expected widget id `{id}`"));
        let rect = app
            .rect_of(entity)
            .unwrap_or_else(|| panic!("expected layout rect for `{id}`"));
        let cx = rect.x + rect.w / Fixed::from_int(2);
        let cy = rect.y + rect.h / Fixed::from_int(2);
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: cx,
            y: cy,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: cx,
            y: cy,
        });
    }

    fn press_key(
        app: &mut App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory>,
        physical: PhysicalKey,
        modifiers: KeyModifiers,
    ) {
        let code = match physical {
            PhysicalKey::Escape => KEY_ESCAPE,
            PhysicalKey::Enter => KEY_RETURN,
            PhysicalKey::Tab => KEY_TAB,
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

    fn advance_steps(
        app: &mut App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory>,
        steps: usize,
        step_ms: u32,
    ) {
        for _ in 0..steps {
            app.world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(step_ms);
            app.try_step().unwrap();
        }
    }

    #[test]
    fn tui_agent_renders_across_viewports_and_dark_light_themes() {
        for (cols, rows) in [(80, 24), (100, 30), (120, 36)] {
            let mut dark_app = mount_tui_agent(cols, rows);
            dark_app.set_theme(Theme::dark()).unwrap();
            dark_app.render().unwrap();
            let dark_plain = dark_app.backend.to_plain_text();
            let dark_ansi = dark_app.backend.last_ansi_frame().to_vec();
            let dark_bg = dark_app.backend.grid().get(0, 0).unwrap().bg();

            assert!(!dark_ansi.is_empty(), "dark ANSI frame must not be empty");
            assert!(
                dark_plain.contains("mirui-agent"),
                "missing header brand at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("W-Mai/mirui"),
                "missing repo label at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("mirui-coder"),
                "missing model pill at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("4.2k tok"),
                "missing token readout at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                dark_plain.contains("20 passed  0 failed  0 B idle"),
                "missing starter test summary at {cols}x{rows}:\n{dark_plain}"
            );
            assert!(
                !dark_plain.contains('·'),
                "UI copy must not contain middots at {cols}x{rows}:\n{dark_plain}"
            );

            // Fixed 1-row header and 1-row footer (zero layout shift).
            let hdr_rect = dark_app
                .rect_of(dark_app.find_by_id("agent_header").unwrap())
                .unwrap();
            let ftr_rect = dark_app
                .rect_of(dark_app.find_by_id("agent_footer").unwrap())
                .unwrap();
            assert_eq!(hdr_rect.h, Fixed::ONE);
            assert_eq!(ftr_rect.h, Fixed::ONE);

            let mut light_app = mount_tui_agent(cols, rows);
            light_app.set_theme(Theme::light()).unwrap();
            light_app.render().unwrap();
            let light_ansi = light_app.backend.last_ansi_frame().to_vec();
            let light_bg = light_app.backend.grid().get(0, 0).unwrap().bg();
            assert_ne!(
                dark_ansi, light_ansi,
                "dark and light ANSI output must differ at {cols}x{rows}"
            );
            assert_ne!(
                dark_bg, light_bg,
                "dark and light header background cells must differ at {cols}x{rows}"
            );
        }
    }

    #[test]
    fn tui_agent_idle_frames_emit_zero_ansi_bytes() {
        let mut app = mount_tui_agent(100, 30);
        // Settle once, then verify both adaptive stepping and a full re-render emit 0 B ANSI.
        app.try_step().unwrap();
        app.backend.clear_ansi_output();
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(600);
        assert_eq!(
            app.try_step().unwrap(),
            StepOutcome::Idle,
            "idle step must produce zero dirty work"
        );
        assert!(
            app.backend.ansi_output().is_empty(),
            "idle adaptive step must write 0 B ANSI, got {} B",
            app.backend.ansi_output().len()
        );
        app.render().unwrap();
        assert!(
            app.backend.last_ansi_frame().is_empty(),
            "idle forced render must emit 0 B ANSI diff, got {} B",
            app.backend.last_ansi_frame().len()
        );
        let spinner = app.find_by_id("agent_spinner").unwrap();
        assert!(
            !app.world.get::<Spinner>(spinner).unwrap().active,
            "spinner must remain inactive while idle"
        );
    }

    #[test]
    fn tui_agent_tool_cards_expand_and_collapse_on_tap() {
        let mut app = mount_tui_agent(100, 30);

        // Starter Read card (`agent_entry_1`) begins collapsed; clicking expands its 4-line excerpt.
        let before_read = app.backend.to_plain_text();
        assert!(
            !before_read.contains("any_cell_changed"),
            "Read card detail should start collapsed:\n{before_read}"
        );
        click_entity(&mut app, "agent_entry_1");
        app.try_step().unwrap();
        let after_read = app.backend.to_plain_text();
        assert!(
            after_read.contains("any_cell_changed"),
            "clicking Read card header must expand code excerpt:\n{after_read}"
        );

        // Clicking Read card again collapses it back cleanly.
        click_entity(&mut app, "agent_entry_1");
        app.try_step().unwrap();
        assert!(
            !app.backend.to_plain_text().contains("any_cell_changed"),
            "second click on Read card must collapse code excerpt"
        );

        // Starter Edit card (`agent_entry_2`) begins expanded; clicking collapses its unified diff.
        assert!(
            app.backend.to_plain_text().contains("record_ansi_log"),
            "Edit card diff should start expanded"
        );
        click_entity(&mut app, "agent_entry_2");
        app.try_step().unwrap();
        assert!(
            !app.backend.to_plain_text().contains("record_ansi_log"),
            "clicking Edit card header must collapse unified diff"
        );
    }

    #[test]
    fn tui_agent_submitting_slash_and_custom_prompts_streams_and_settles_to_idle() {
        let mut app = mount_tui_agent(100, 30);
        let spinner = app.find_by_id("agent_spinner").unwrap();
        assert!(!is_visible(&app, "agent_spinner"));

        // 1. Click quick `/test` button -> starts streaming immediately.
        click_entity(&mut app, "agent_btn_test");
        app.try_step().unwrap();
        assert!(
            is_visible(&app, "agent_spinner") && app.world.get::<Spinner>(spinner).unwrap().active,
            "spinner must spin while /test response is streaming"
        );

        // Advance ~1.6s in deterministic 40ms steps -> completes and returns to idle.
        advance_steps(&mut app, 40, 40);
        let after_test = app.backend.to_plain_text();
        assert!(
            !is_visible(&app, "agent_spinner"),
            "spinner must hide after stream finishes; text=\n{after_test}"
        );
        assert!(
            after_test.contains("All 20 tui_backend tests passed cleanly."),
            "expected completed /test assistant reply:\n{after_test}"
        );

        // 2. Submit a custom prompt via composer + Enter -> streams context-aware reply & settles.
        let composer = app.find_by_id("agent_composer").unwrap();
        assert!(focus_entity(&mut app.world, composer));
        app.send_input(InputEvent::TextCommitted(TextCommitted::new(
            "Check scrollbar gutter",
        )));
        app.try_step().unwrap();
        press_key(&mut app, PhysicalKey::Enter, KeyModifiers::default());
        app.try_step().unwrap();
        assert!(
            app.world.get::<TextEditing>(composer).unwrap().is_empty(),
            "composer must clear after Enter submit"
        );
        assert!(
            is_visible(&app, "agent_spinner") && app.world.get::<Spinner>(spinner).unwrap().active,
            "spinner must spin while custom prompt streams"
        );

        advance_steps(&mut app, 40, 40);
        assert!(
            !is_visible(&app, "agent_spinner"),
            "spinner must settle back to idle after custom prompt"
        );
        let after_custom = app.backend.to_plain_text();
        assert!(
            after_custom.contains("Check scrollbar gutter"),
            "assistant reply must mention custom prompt:\n{after_custom}"
        );

        // 3. Cycle model via Ctrl+M and verify header model pill updates.
        press_key(
            &mut app,
            PhysicalKey::KeyM,
            KeyModifiers {
                control: true,
                ..Default::default()
            },
        );
        app.try_step().unwrap();
        assert!(
            app.backend.to_plain_text().contains("sonnet-4"),
            "Ctrl+M must cycle active model to sonnet-4"
        );

        // 4. Verify idle frame after settling (and unfocusing) emits 0 B ANSI.
        crate::input::event::focus::blur_focus(&mut app.world);
        app.try_step().unwrap();
        app.backend.clear_ansi_output();
        assert_eq!(
            app.try_step().unwrap(),
            StepOutcome::Idle,
            "post-stream idle step must have zero dirty work"
        );
        assert!(app.backend.ansi_output().is_empty());
        app.render().unwrap();
        assert!(
            app.backend.last_ansi_frame().is_empty(),
            "post-stream idle render must emit 0 B ANSI diff"
        );

        // 5. Clicking Clear resets both the transcript and any unsent composer draft cleanly.
        assert!(focus_entity(&mut app.world, composer));
        app.send_input(InputEvent::TextCommitted(TextCommitted::new(
            "unsent draft",
        )));
        app.try_step().unwrap();
        assert!(!app.world.get::<TextEditing>(composer).unwrap().is_empty());

        click_entity(&mut app, "agent_btn_clear");
        app.try_step().unwrap();
        assert!(
            app.world.get::<TextEditing>(composer).unwrap().is_empty(),
            "Clear button must clear unsent composer draft just like Ctrl+L"
        );
        assert!(
            app.backend.to_plain_text().contains("Session cleared."),
            "Clear button must reset transcript to welcome state"
        );
    }

    #[test]
    fn tui_agent_slash_popover_opens_navigates_and_closes_on_escape() {
        let mut app = mount_tui_agent(100, 30);
        assert!(!is_visible(&app, "agent_slash_popover"));

        let composer = app.find_by_id("agent_composer").unwrap();
        assert!(focus_entity(&mut app.world, composer));
        app.send_input(InputEvent::TextCommitted(TextCommitted::new("/")));
        app.try_step().unwrap();
        assert!(
            is_visible(&app, "agent_slash_popover"),
            "typing `/` must open the slash-command popover"
        );
        let pop_text = app.backend.to_plain_text();
        assert!(
            pop_text.contains("Slash Commands") && pop_text.contains("/bench"),
            "popover must list slash commands:\n{pop_text}"
        );

        // Navigate down once (`/diff` -> `/test`) and press Tab to fill composer.
        press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
        app.try_step().unwrap();
        press_key(&mut app, PhysicalKey::Tab, KeyModifiers::default());
        app.try_step().unwrap();
        let filled = app
            .world
            .get::<TextEditing>(composer)
            .unwrap()
            .read_str(|s| alloc::string::String::from(s));
        assert_eq!(filled, "/test", "Tab must fill highlighted slash command");

        // Pressing Escape must close the slash popover cleanly.
        press_key(&mut app, PhysicalKey::Escape, KeyModifiers::default());
        app.try_step().unwrap();
        assert!(
            !is_visible(&app, "agent_slash_popover"),
            "Escape must dismiss the slash-command popover"
        );
    }
}
