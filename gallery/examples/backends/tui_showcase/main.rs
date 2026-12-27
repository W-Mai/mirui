//! Interactive `mirui` Crossterm TUI runner for all 4 flagship TUI Gallery demos.
//!
//! Run live in your terminal:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --demo agent
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --demo editor
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --demo ops
//! ```
//! Or with 2×4 Braille subcell graphics, Kitty Graphics, Sixel, custom FPS, or headless dump:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --braille
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --headless --demo agent
//! ```

use mirui::app::App;
use mirui::gallery::demos::{tui_agent, tui_editor, tui_ops, tui_workbench};
use mirui::surface::{
    CrosstermSurface, MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder, TuiViewport,
};
use mirui::ui::layout::FlexDirection;
use mirui::ui::theme::Theme;

fn parse_str_arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].as_str())
}

fn parse_tab_arg(args: &[String]) -> u8 {
    parse_str_arg(args, "--tab")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0)
        .min(2)
}

fn parse_fps_arg(args: &[String]) -> u32 {
    parse_str_arg(args, "--fps")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(60)
        .clamp(10, 240)
}

fn parse_inline_arg(args: &[String]) -> Option<u16> {
    parse_str_arg(args, "--inline")
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&rows| rows >= 12)
}

fn mount_selected_demo<B, F>(app: &mut App<B, F>, demo: &str, initial_tab: u8, target_fps: u32)
where
    B: mirui::surface::Surface,
    F: mirui::render::factory::RendererFactory<B>,
{
    let root = app.spawn_root().direction(FlexDirection::Column).id();
    match demo {
        "ops" | "tui_ops" => tui_ops::setup_app(app, root),
        "agent" | "tui_agent" => tui_agent::setup_app(app, root),
        "editor" | "tui_editor" => tui_editor::setup_app(app, root),
        _ => tui_workbench::setup_app_with_options(app, root, initial_tab, target_fps),
    }
    app.set_root(root);
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|arg| arg == "--headless");
    let demo = parse_str_arg(&args, "--demo").unwrap_or("workbench");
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
        mount_selected_demo(&mut app, demo, initial_tab, target_fps);
        app.try_step().expect("headless step");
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
    mount_selected_demo(&mut app, demo, initial_tab, target_fps);
    app.tick();
    app.run();
    Ok(())
}
