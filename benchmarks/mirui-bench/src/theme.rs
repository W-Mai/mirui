//! Orbit-Console dark laboratory palette, semantic theme plugin, and static `const` icons.

use mirui::app::{App, RendererFactory};
use mirui::render::path::Path;
use mirui::surface::Surface;
use mirui::types::Color;
use mirui::ui::theme::{ColorToken, Theme, ThemeInfo};
use mirui_macros::path;

/// Theme identifier for the standard Orbit-Console benchmark palette.
pub const BENCH_DARK_ID: &str = "bench-orbit-dark";

/// Precision graphite dark palette aligned with `mirui`'s Showcase Dark visual system.
pub fn orbit_dark_theme() -> Theme {
    Theme::dark()
        .with_info(ThemeInfo::new(
            BENCH_DARK_ID,
            "Bench Orbit Dark",
            "Graphite laboratory surfaces with calibrated brand-blue and telemetry accents",
        ))
        .with_many([
            (ColorToken::Surface, Color::rgb(17, 19, 23)),
            (ColorToken::OnSurface, Color::rgb(236, 238, 242)),
            (ColorToken::SurfaceVariant, Color::rgb(26, 29, 36)),
            (ColorToken::OnSurfaceVariant, Color::rgb(142, 148, 160)),
            (ColorToken::Outline, Color::rgb(49, 54, 66)),
            (ColorToken::Primary, Color::rgb(111, 130, 255)),
            (ColorToken::OnPrimary, Color::rgb(255, 255, 255)),
            (ColorToken::Secondary, Color::rgb(78, 205, 196)),
            (ColorToken::OnSecondary, Color::rgb(14, 24, 26)),
            (ColorToken::Tertiary, Color::rgb(165, 138, 245)),
            (ColorToken::OnTertiary, Color::rgb(18, 19, 24)),
            (ColorToken::Success, Color::rgb(63, 185, 80)),
            (ColorToken::Error, Color::rgb(255, 106, 90)),
            (ColorToken::Shadow, Color::rgb(0, 0, 0)),
        ])
}

/// Calibrated laboratory accent tones for telemetry charts, waveforms, and badges.
pub mod palette {
    use mirui::types::Color;

    pub const BG_DEEP: Color = Color::rgb(13, 15, 19);
    pub const PANEL: Color = Color::rgb(24, 27, 34);
    pub const PANEL_ELEVATED: Color = Color::rgb(33, 37, 47);
    pub const BORDER: Color = Color::rgb(52, 58, 72);
    pub const GRID_SUBTLE: Color = Color::rgb(36, 40, 50);
    pub const TEXT_PRIMARY: Color = Color::rgb(236, 238, 242);
    pub const TEXT_MUTED: Color = Color::rgb(144, 150, 164);
    pub const ACCENT_BLUE: Color = Color::rgb(111, 130, 255);
    pub const ACCENT_CYAN: Color = Color::rgb(78, 205, 196);
    pub const ACCENT_MINT: Color = Color::rgb(63, 185, 80);
    pub const ACCENT_AMBER: Color = Color::rgb(244, 179, 80);
    pub const ACCENT_CORAL: Color = Color::rgb(255, 106, 90);
    pub const ACCENT_VIOLET: Color = Color::rgb(165, 138, 245);
}

/// Register and activate the Orbit-Console benchmark dark theme on `app` using high-level APIs.
pub fn install_theme<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) {
    app.register_theme(orbit_dark_theme());
    app.set_theme(BENCH_DARK_ID)
        .expect("bench orbit dark theme registered");
}

// --- Zero-alloc compile-time `path!` icons & vector primitives (24×24 viewBox) ---

/// 5-point calibrated star polygon (`24×24` viewBox, zero heap allocation).
pub static PATH_STAR: Path = path!(
    M 12 2 L 14.9 8.6 L 22 9.3 L 16.6 14 L 18.2 21 L 12 17.3 L 5.8 21 L 7.4 14 L 2 9.3 L 9.1 8.6 Z
);

/// Bezier orbital ribbon (`24×24` viewBox, exercises cubic curve flattening & AET fill).
pub static PATH_ORBIT_RIBBON: Path = path!(
    M 3 15 C 5 6 19 6 21 15 C 19 19 14 20 12 16 C 10 12 6 11 3 15 Z
);

/// Precision instrument needle (`24×60` local box, pivot at `(12, 46)`, tip at `(12, 2)`).
pub static PATH_DIAL_NEEDLE: Path = path!(M 12 2 L 15 40 L 14 58 L 10 58 L 9 40 Z);

/// Hexagonal telemetry node emblem (`24×24` viewBox).
pub static PATH_HEX_BADGE: Path = path!(
    M 12 2 L 20.6 7 L 20.6 17 L 12 22 L 3.4 17 L 3.4 7 Z
);

/// Sine crest Bezier wave (`24×24` viewBox) for stroke & fill vector stress.
pub static PATH_WAVE_CREST: Path = path!(
    M 2 14 C 6 4 10 4 12 12 C 14 20 18 20 22 10 L 22 20 L 2 20 Z
);

/// Play / media chevron icon (`24×24` viewBox).
pub static PATH_PLAY_ICON: Path = path!(M 7 4 L 20 12 L 7 20 Z);
