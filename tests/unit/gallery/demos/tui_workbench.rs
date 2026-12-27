#[cfg(feature = "tui")]
mod tui_tests {
    use super::super::setup_app;
    use crate::app::{App, StepOutcome};
    use crate::ecs::MonoClock;
    use crate::input::event::input::{
        InputEvent, KeyModifiers, PhysicalKey, PointerButton, PointerKind,
    };
    use crate::surface::{MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};
    use crate::types::Fixed;
    use crate::ui::Theme;

    fn mount_tui_workbench(
        cols: u16,
        rows: u16,
        graphics: TuiGraphics,
    ) -> App<MemoryTuiSurface, crate::render::backends::tui::TuiRendererFactory> {
        let surface = MemoryTuiSurface::builder(cols, rows)
            .color(TuiColor::TrueColor)
            .graphics(graphics)
            .build();
        let mut app = App::builder(surface).build();
        app.add_resource(MonoClock::manual(100_000_000));
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.set_root(root);
        app.try_step().unwrap();
        app
    }

    #[test]
    fn tui_workbench_renders_across_sizes_themes_and_graphics_modes() {
        for (cols, rows) in [(80, 24), (100, 30), (120, 36)] {
            let mut dark_app = mount_tui_workbench(cols, rows, TuiGraphics::HalfBlock);
            dark_app.set_theme(Theme::dark()).unwrap();
            dark_app.render().unwrap();
            let dark_ansi = dark_app.backend.last_ansi_frame().to_vec();
            assert!(!dark_ansi.is_empty(), "dark ANSI must not be empty");
            assert!(
                dark_app.backend.to_plain_text().contains("Telemetry"),
                "expected Telemetry tab in {cols}x{rows}"
            );

            let mut light_app = mount_tui_workbench(cols, rows, TuiGraphics::Braille);
            light_app.set_theme(Theme::light()).unwrap();
            light_app.render().unwrap();
            let light_ansi = light_app.backend.last_ansi_frame().to_vec();
            assert_ne!(dark_ansi, light_ansi, "dark and light ANSI must differ");
        }
    }

    #[test]
    fn tui_workbench_tab_shortcuts_switch_tabs_and_open_palette() {
        let mut app = mount_tui_workbench(100, 30, TuiGraphics::HalfBlock);
        app.send_input(InputEvent::Key {
            code: u32::from('2'),
            physical: Some(PhysicalKey::Digit2),
            pressed: true,
            modifiers: Some(KeyModifiers::default()),
            repeat: Some(false),
        });
        app.try_step().unwrap();
        let tab2 = app.backend.to_plain_text();
        assert!(
            tab2.contains("Rust+LSP"),
            "pressing 2 must switch to Code & LSP tab: {tab2}"
        );

        app.send_input(InputEvent::Key {
            code: u32::from('3'),
            physical: Some(PhysicalKey::Digit3),
            pressed: true,
            modifiers: Some(KeyModifiers::default()),
            repeat: Some(false),
        });
        app.try_step().unwrap();
        let tab3 = app.backend.to_plain_text();
        assert!(
            tab3.contains("Services Table"),
            "pressing 3 must switch to Tasks & Logs tab: {tab3}"
        );

        app.send_input(InputEvent::Key {
            code: u32::from('p'),
            physical: Some(PhysicalKey::KeyP),
            pressed: true,
            modifiers: Some(KeyModifiers::default()),
            repeat: Some(false),
        });
        app.try_step().unwrap();
        let modal = app.backend.to_plain_text();
        assert!(
            modal.contains("Command Palette"),
            "pressing p must open Command Palette modal: {modal}"
        );

        let find_cell = |screen: &str, needle: &str| {
            screen
                .lines()
                .enumerate()
                .filter_map(|(row, line)| {
                    let byte_col = line.rfind(needle)?;
                    let char_col = line[..byte_col].chars().count();
                    Some((char_col + 1, row))
                })
                .last()
                .unwrap_or_else(|| panic!("expected `{needle}` in rendered TUI screen:\n{screen}"))
        };

        // Clicking Close dismisses the Command Palette modal while keeping the app running.
        let close_pos = find_cell(&modal, "Close");
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(close_pos.0 as i32),
            y: Fixed::from_int(close_pos.1 as i32),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(close_pos.0 as i32),
            y: Fixed::from_int(close_pos.1 as i32),
        });
        assert_ne!(app.try_step().unwrap(), StepOutcome::Quit);
        let after_close = app.backend.to_plain_text();
        assert!(
            !after_close.contains("FocusScope::modal")
                && after_close.contains("Closed Command Palette"),
            "Close button at {close_pos:?} must dismiss Command Palette modal cleanly.\nafter:\n{after_close}"
        );

        // Reopen modal and click Quit -> cleanly emits StepOutcome::Quit for native and web hosts.
        app.send_input(InputEvent::Key {
            code: u32::from('p'),
            physical: Some(PhysicalKey::KeyP),
            pressed: true,
            modifiers: Some(KeyModifiers::default()),
            repeat: Some(false),
        });
        app.try_step().unwrap();
        let modal2 = app.backend.to_plain_text();
        let quit_pos = find_cell(&modal2, "Quit");
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(quit_pos.0 as i32),
            y: Fixed::from_int(quit_pos.1 as i32),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(quit_pos.0 as i32),
            y: Fixed::from_int(quit_pos.1 as i32),
        });
        assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    }
}
