//! Interactive `mirui` Crossterm TUI Workbench: Real-Time Charts, Code Viewer & Task/Log Console.
//!
//! Exercises `mirui`'s full high-level widget & reactive stack on a live terminal with zero raw
//! `World` manipulation:
//! - Multi-tab navigation (`TabBar` + animated indicator + `TabContent` + keys `1`/`2`/`3`)
//! - Real-time animated `Canvas` charts (`view_box` isotropic across HalfBlock, Braille & GUI):
//!   multi-series scrolling waveform + interactive threshold line, dual circular `arc` donut
//!   gauges, and 8-bin latency bar histogram
//! - Interactive controls: `Slider` (freq & threshold), `ProgressBar` (clickable/draggable per-core
//!   load & completion), `Switch` (live stream & `TabKey`), `Checkbox` (grid/net toggles & tasks),
//!   `Button`, `Scroll` live event log, reactive `walk` over `ModelList`, `CodeEditor` with live
//!   Rust mini-analyzer (symbol extraction, unresolved calls, unused vars, delimiter balance,
//!   live diff gutter bars, caret-anchored autocomplete & hover `Popover`), `TextInput` with shared
//!   `TextDocument` + `TextInputCaret` (Bar/Block) + CJK/Emoji, and `AppLayer::Top`
//!   `FocusScope::modal()` Command Palette.
//!
//! Run live in your terminal:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase
//! ```
//! Or with 2×4 Braille subcell graphics, Kitty Graphics, or Sixel:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --braille
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --kitty
//! ```
//! Or jump directly to a tab (`--tab 0|1|2`), override target FPS (`--fps 60`), or run `--headless`:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --fps 60
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --headless --tab 0
//! ```

mod analyzer;
mod charts;
mod completion;
mod data;
mod events;
mod state;
mod views;

use mirui::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use mirui::app::{App, AppLayer};
use mirui::input::event::input::{Key, PhysicalKey};
use mirui::prelude::Event;
use mirui::surface::{
    CrosstermSurface, MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder, TuiViewport,
};
use mirui::ui::layout::FlexDirection;
use mirui::ui::theme::Theme;
use mirui::ui::widgets::TextDocument;

use charts::{paint_charts, tick_telemetry};
use data::SAMPLE_RUST_SOURCE;
use events::{global_shortcuts, on_keymap_action};
use state::WorkbenchState;
use views::{command_palette_overlay, workbench_main};

fn wire_app<B: mirui::surface::Surface, F: mirui::render::factory::RendererFactory<B>>(
    app: &mut App<B, F>,
    initial_tab: u8,
    target_fps: u32,
) {
    let state = app
        .add_model(WorkbenchState::new(initial_tab, target_fps))
        .finish();
    let mut raw_source = TextDocument::indexed_from(SAMPLE_RUST_SOURCE);
    raw_source.enable_history(mirui::core::history::HistoryLimits::EDITOR_DEFAULT);
    raw_source.mark_saved();
    let source_doc = app.add_model(raw_source).finish();
    let code_doc = app.add_model(TextDocument::new()).finish();
    let task_doc = app.add_model(TextDocument::new()).finish();

    app.add_system(tick_telemetry::system(state.clone()));
    app.add_system(paint_charts::system(state.clone()));

    // Register KeymapPlugin BEFORE single-key global_shortcuts so `g 1`/`g 2`/`g 3`/`g p`
    // chords complete instead of being hijacked by `1`/`2`/`3`/`p`, and both precede
    // KeyboardFocusPlugin.
    app.add_plugin(
        KeymapPlugin::new()
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit1),
                ),
                "tab.telemetry",
                "Tab1",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit2),
                ),
                "tab.code",
                "Tab2",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit3),
                ),
                "tab.tasks",
                "Tab3",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyP),
                ),
                "modal.palette",
                "Cmd",
            )),
    );
    app.on_event(Key::EVENT, global_shortcuts::callback(state.clone()));
    app.on_event(
        KeymapTriggered::EVENT,
        on_keymap_action::callback(state.clone()),
    );
    app.add_plugin(
        KeyboardFocusPlugin::new()
            .with_arrows(ArrowFocus::Fallback)
            .with_escape_blur(true),
    );

    let main_root = app.spawn_root().direction(FlexDirection::Column).id();
    app.compose(
        main_root,
        workbench_main(state.clone(), source_doc.clone(), code_doc, task_doc),
    );

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, command_palette_overlay(state, source_doc));
}

fn parse_tab_arg(args: &[String]) -> u8 {
    args.windows(2)
        .find(|w| w[0] == "--tab")
        .and_then(|w| w[1].parse::<u8>().ok())
        .unwrap_or(0)
        .min(2)
}

fn parse_fps_arg(args: &[String]) -> u32 {
    args.windows(2)
        .find(|w| w[0] == "--fps")
        .and_then(|w| w[1].parse::<u32>().ok())
        .unwrap_or(60)
        .clamp(10, 240)
}

fn parse_inline_arg(args: &[String]) -> Option<u16> {
    args.windows(2)
        .find(|w| w[0] == "--inline")
        .and_then(|w| w[1].parse::<u16>().ok())
        .filter(|&rows| rows >= 12)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|arg| arg == "--headless");
    let initial_tab = parse_tab_arg(&args);
    let target_fps = parse_fps_arg(&args);
    let inline_rows = parse_inline_arg(&args);
    let graphics = if args.iter().any(|arg| arg == "--braille") {
        TuiGraphics::Braille
    } else if args.iter().any(|arg| arg == "--kitty") {
        TuiGraphics::Kitty
    } else if args.iter().any(|arg| arg == "--sixel") {
        TuiGraphics::Sixel
    } else {
        TuiGraphics::HalfBlock
    };

    if headless {
        let surface = MemoryTuiSurface::builder(100, inline_rows.unwrap_or(30))
            .color(TuiColor::TrueColor)
            .graphics(graphics)
            .build();
        let mut app = App::builder(surface).theme(Theme::dark()).build();
        wire_app(&mut app, initial_tab, target_fps);
        app.tick();
        app.render().expect("headless render");
        println!("{}", app.backend.to_plain_text());
        return Ok(());
    }

    let viewport = inline_rows
        .map(TuiViewport::inline)
        .unwrap_or(TuiViewport::Fullscreen);
    let surface = CrosstermSurface::builder()
        .viewport(viewport)
        .color(TuiColor::Auto)
        .graphics(graphics)
        .kitty_keyboard(true)
        .mouse(true)
        .ctrl_c_quits(true)
        .open()?;

    let mut app = App::builder(surface)
        .theme(Theme::dark())
        .max_fps(target_fps)
        .build();
    wire_app(&mut app, initial_tab, target_fps);
    // Prime reactive tab selection & initial chart canvas before the first live frame.
    app.tick();
    app.run();
    Ok(())
}
