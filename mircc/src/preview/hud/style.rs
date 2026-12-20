//! Studio theme, semantic [`ColorToken`] vocabulary aligned with the Web
//! Playground (`site-chrome.css`), single-line label style, and reusable
//! `style! { ... }` presets shared across the preview HUD and built-in asset
//! viewers.
//!
//! All palette colors live in [`studio_theme_for`]; widgets and custom views
//! reference only semantic [`ColorToken`] roles (or resolve them from
//! `res!(Theme)`), never scattered raw RGB literals.

use mirui::anim::{Easing, Transition, ease};
use mirui::prelude::*;
use mirui::types::{Color, Fixed};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::theme::{ColorToken, Theme, ThemeInfo, ThemedColor};
use mirui::ui::widgets::{ParagraphStyle, TextWrap};

use super::super::PreviewTheme;

/// Solve 1D cubic Bezier easing `cubic-bezier(x1, y1, x2, y2)` at `t in [0, 1]`.
fn cubic_bezier_sample(x1: f32, y1: f32, x2: f32, y2: f32, t: Fixed) -> Fixed {
    let x_target = t.to_f32().clamp(0.0, 1.0);
    if x_target <= 0.0 {
        return Fixed::ZERO;
    }
    if x_target >= 1.0 {
        return Fixed::ONE;
    }
    let ax = 3.0 * x1 - 3.0 * x2 + 1.0;
    let bx = 3.0 * x2 - 6.0 * x1;
    let cx = 3.0 * x1;
    let ay = 3.0 * y1 - 3.0 * y2 + 1.0;
    let by = 3.0 * y2 - 6.0 * y1;
    let cy = 3.0 * y1;
    let mut u = x_target;
    for _ in 0..5 {
        let x = ((ax * u + bx) * u + cx) * u - x_target;
        let dx = (3.0 * ax * u + 2.0 * bx) * u + cx;
        if dx.abs() < 1e-5 {
            break;
        }
        u = (u - x / dx).clamp(0.0, 1.0);
    }
    let y = ((ay * u + by) * u + cy) * u;
    Fixed::from_f32(y.clamp(0.0, 1.0))
}

fn stage_morph_curve(t: Fixed) -> Fixed {
    // Matches Web Playground `--morph: 540ms cubic-bezier(.42, 0, .18, 1)`.
    cubic_bezier_sample(0.42, 0.0, 0.18, 1.0, t)
}

fn dock_slide_curve(t: Fixed) -> Fixed {
    // Matches Web Playground `.device-picker::before` `340ms cubic-bezier(.22, .75, .18, 1)`.
    cubic_bezier_sample(0.22, 0.75, 0.18, 1.0, t)
}

static STAGE_MORPH_EASE: Easing = Easing::new(stage_morph_curve);
static DOCK_SLIDE_EASE: Easing = Easing::new(dock_slide_curve);

/// Fluid 540ms chassis morph curve matching Web Playground's `MirvmDeviceFrame`.
pub(crate) const STAGE_MORPH: Transition = Transition::tween(540, &STAGE_MORPH_EASE);
/// Choreographed 480ms hardware-fittings cross-fade curve paired with [`STAGE_MORPH`]
/// (outgoing dissolves ~0–150ms; incoming blooms ~245–480ms, matching Web `MirvmDeviceFrame`).
pub(crate) const FITTINGS_FADE: Transition = Transition::tween(480, &ease::IN_OUT_CUBIC);
/// Velvety 340ms floating-dock active-pill slide matching Web `MirvmDevicePicker`.
pub(crate) const DOCK_SLIDE: Transition = Transition::tween(340, &DOCK_SLIDE_EASE);
/// Critically damped 380ms drawer transition for the right-docked Live State sidebar.
pub(crate) const SIDEBAR_SLIDE: Transition = Transition::spring(380, Fixed::ZERO);

/// Height of the edge-to-edge top preview tab strip and right sidebar header
/// (matching Web Playground `.mv-preview-strip { height: 36px }`).
pub const TOP_STRIP_HEIGHT: i32 = 36;
/// Alias retained for window sizing and snapshot entry points.
pub const HUD_HEIGHT: i32 = TOP_STRIP_HEIGHT;
/// Height of the floating frosted stage dock pill (`.mv-stage-dock`).
pub const DOCK_HEIGHT: i32 = 34;
/// Vertical gap between the floating dock and bottom edge of the stage.
pub const DOCK_BOTTOM_MARGIN: i32 = 12;
/// Bottom safety clearance reserved beneath Locked frames and UI Free artboards
/// so the floating dock never obscures Guest controls (matches Web `62px`).
pub const DOCK_CLEARANCE: i32 = DOCK_HEIGHT + DOCK_BOTTOM_MARGIN + 14;
/// Fixed width/height of each icon key inside `.mv-stage-dock`.
pub const DOCK_KEY_WIDTH: i32 = 26;
pub const DOCK_KEY_HEIGHT: i32 = 24;
pub const DOCK_KEY_GAP: i32 = 1;
pub const DIAG_BAR_HEIGHT: i32 = 30;
pub const DIAG_DRAWER_EXTRA: i32 = 88;
pub const MODELS_PANEL_WIDTH: i32 = 284;
pub(crate) const STAGE_PADDING: i32 = 20;
pub(crate) const FREE_CARD_MARGIN: i32 = 16;

// Built-in ColorToken semantic aliases aligned with Web `site-chrome.css`.
pub(crate) const CANVAS: ColorToken = ColorToken::Surface;
pub(crate) const CHROME: ColorToken = ColorToken::SurfaceVariant;
pub(crate) const INK: ColorToken = ColorToken::OnSurface;
pub(crate) const MUTED: ColorToken = ColorToken::OnSurfaceVariant;
pub(crate) const BORDER: ColorToken = ColorToken::Outline;
pub(crate) const SHADOW: ColorToken = ColorToken::Shadow;
pub(crate) const PRIMARY: ColorToken = ColorToken::Primary;
pub(crate) const ON_PRIMARY: ColorToken = ColorToken::OnPrimary;
pub(crate) const INFO: ColorToken = ColorToken::Secondary;
pub(crate) const WARN: ColorToken = ColorToken::Tertiary;
pub(crate) const OK: ColorToken = ColorToken::Success;
pub(crate) const ERR: ColorToken = ColorToken::Error;

// Derived Studio semantic roles (all resolved inside `studio_theme_for`).
pub(crate) const WELL: ColorToken = ColorToken::custom("studio.well");
pub(crate) const PANEL: ColorToken = ColorToken::custom("studio.panel");
pub(crate) const ELEVATED: ColorToken = ColorToken::custom("studio.elevated");
pub(crate) const RULE: ColorToken = ColorToken::custom("studio.rule");
pub(crate) const FAINT: ColorToken = ColorToken::custom("studio.faint");
pub(crate) const KEYCAP: ColorToken = ColorToken::custom("studio.keycap");
pub(crate) const INK_SOFT: ColorToken = ColorToken::custom("studio.ink_soft");
pub(crate) const PRIMARY_SOFT: ColorToken = ColorToken::custom("studio.primary_soft");
pub(crate) const INFO_SOFT: ColorToken = ColorToken::custom("studio.info_soft");
pub(crate) const PRIMARY_BG: ColorToken = ColorToken::custom("studio.primary_bg");
pub(crate) const PRIMARY_BORDER: ColorToken = ColorToken::custom("studio.primary_border");
pub(crate) const OK_BG: ColorToken = ColorToken::custom("studio.ok_bg");
pub(crate) const OK_BORDER: ColorToken = ColorToken::custom("studio.ok_border");
pub(crate) const WARN_BG: ColorToken = ColorToken::custom("studio.warn_bg");
pub(crate) const WARN_BORDER: ColorToken = ColorToken::custom("studio.warn_border");
pub(crate) const ERR_BG: ColorToken = ColorToken::custom("studio.err_bg");
pub(crate) const ERR_SURFACE: ColorToken = ColorToken::custom("studio.err_surface");
pub(crate) const ERR_BORDER: ColorToken = ColorToken::custom("studio.err_border");
pub(crate) const DOCK_GLASS: ColorToken = ColorToken::custom("studio.dock_glass");
pub(crate) const DOCK_TRACK: ColorToken = ColorToken::custom("studio.dock_track");
pub(crate) const HOVER_WASH: ColorToken = ColorToken::custom("studio.hover_wash");
pub(crate) const STAGE_DOT: ColorToken = ColorToken::custom("studio.stage_dot");
pub(crate) const CASE_HOUSING: ColorToken = ColorToken::custom("studio.case_housing");
pub(crate) const CASE_LIP: ColorToken = ColorToken::custom("studio.case_lip");
pub(crate) const CASE_EDGE: ColorToken = ColorToken::custom("studio.case_edge");
pub(crate) const CASE_HIGHLIGHT: ColorToken = ColorToken::custom("studio.case_highlight");
pub(crate) const CASE_TRIM: ColorToken = ColorToken::custom("studio.case_trim");
pub(crate) const CASE_SHEEN_HI: ColorToken = ColorToken::custom("studio.case_sheen_hi");
pub(crate) const CASE_SHEEN_MID: ColorToken = ColorToken::custom("studio.case_sheen_mid");
pub(crate) const CASE_SHEEN_LO: ColorToken = ColorToken::custom("studio.case_sheen_lo");
pub(crate) const CASE_STRAP: ColorToken = ColorToken::custom("studio.case_strap");
pub(crate) const CASE_PCB: ColorToken = ColorToken::custom("studio.case_pcb");
pub(crate) const CASE_CONTACT: ColorToken = ColorToken::custom("studio.case_contact");
pub(crate) const CASE_METAL_HI: ColorToken = ColorToken::custom("studio.case_metal_hi");
pub(crate) const CASE_METAL_LO: ColorToken = ColorToken::custom("studio.case_metal_lo");
pub(crate) const CASE_GLASS: ColorToken = ColorToken::custom("studio.case_glass");
pub(crate) const CHECKER_A: ColorToken = ColorToken::custom("studio.checker_a");
pub(crate) const CHECKER_B: ColorToken = ColorToken::custom("studio.checker_b");
pub(crate) const BACKDROP_DARK: ColorToken = ColorToken::custom("studio.backdrop_dark");
pub(crate) const BACKDROP_LIGHT: ColorToken = ColorToken::custom("studio.backdrop_light");

/// Transparent sentinel for conditionally invisible chrome.
pub(crate) const CLEAR: ThemedColor = ThemedColor::Raw(Color::rgba(0, 0, 0, 0));

/// Default Studio dark theme for the preview host chrome.
pub fn studio_theme() -> Theme {
    studio_theme_for(PreviewTheme::Dark)
}

/// Complete Studio theme (dark or light) matching Web Playground's
/// `site-chrome.css` palette and `MirvmDeviceFrame.vue` shell tokens.
pub fn studio_theme_for(mode: PreviewTheme) -> Theme {
    let rgb = Color::rgb;
    let rgba = Color::rgba;
    let mix = |a: Color, b: Color, t: f32| a.blend_with(b, Fixed::from_f32(t));

    let (
        base,
        info,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        outline,
        rule,
        faint,
        shadow,
        primary,
        primary_soft,
        on_primary,
        secondary,
        on_secondary,
        tertiary,
        on_tertiary,
        success,
        error,
        well,
        panel,
        elevated,
        ink_soft,
        dock_glass,
        dock_track,
        hover_wash,
        stage_dot,
        case_housing,
        case_lip,
        case_edge,
        case_highlight,
        case_trim,
        is_dark,
    ) = match mode {
        PreviewTheme::Dark => (
            Theme::dark(),
            ThemeInfo::new("studio-dark", "Studio Dark", "mircc preview studio palette"),
            rgb(23, 24, 27),         // --site-panel-2 (#17181b) stage ground
            rgb(236, 236, 238),      // --site-ink (#ececee)
            rgb(20, 21, 24),         // --site-panel (#141518) bars & dock
            rgb(142, 145, 152),      // --site-muted (#8e9198)
            rgb(52, 54, 60),         // --site-rule-strong (composited)
            rgb(37, 38, 43),         // --site-rule (composited)
            rgb(95, 98, 104),        // --site-faint (#5f6268)
            rgb(5, 6, 8),            // --floor
            rgb(111, 130, 255),      // --signal / --site-blue (#6f82ff)
            rgb(140, 154, 255),      // --site-blue-ink (#8c9aff)
            rgb(255, 255, 255),      // #ffffff on primary CTA
            rgb(56, 189, 248),       // sky inspect accent (#38bdf8)
            rgb(14, 18, 26),         // on secondary
            rgb(245, 158, 11),       // amber pause/slow accent (#f59e0b)
            rgb(24, 18, 8),          // on tertiary
            rgb(34, 197, 94),        // ok green (#22c55e)
            rgb(239, 68, 68),        // err red (#ef4444)
            rgb(14, 15, 17),         // --site-bg / recessed well (#0e0f11)
            rgb(27, 28, 32),         // card fill (#1b1c20)
            rgb(44, 47, 55),         // raised active pill (#2c2f37)
            rgb(198, 200, 205),      // --site-ink-2 (#c6c8cd)
            rgba(20, 21, 24, 218),   // frosted dock glass (86% --site-panel)
            rgba(8, 9, 12, 168),     // recessed segmented track inside dark dock
            rgba(236, 236, 238, 17), // --site-hover
            rgb(40, 42, 47),         // 10px subtle drafting dot on #17181b
            rgb(48, 54, 65),         // --housing dark (#303641)
            rgb(18, 20, 25),         // --frame-lip dark
            rgb(8, 10, 14),          // --housing-edge dark
            rgb(110, 118, 130),      // --case-hi dark
            rgb(22, 25, 31),         // recessed control trim
            true,
        ),
        PreviewTheme::Light => (
            Theme::light(),
            ThemeInfo::new(
                "studio-light",
                "Studio Light",
                "mircc preview studio light palette",
            ),
            rgb(247, 247, 248),       // --site-panel-2 (#f7f7f8) stage ground
            rgb(30, 32, 36),          // --site-ink (#1e2024)
            rgb(255, 255, 255),       // --site-panel (#ffffff) bars & dock
            rgb(107, 112, 121),       // --site-muted (#6b7079)
            rgb(212, 214, 219),       // --site-rule-strong (composited)
            rgb(229, 230, 234),       // --site-rule (composited)
            rgb(154, 158, 166),       // --site-faint (#9a9ea6)
            rgb(20, 24, 40),          // --floor
            rgb(52, 82, 255),         // --signal / --site-blue (#3452ff)
            rgb(42, 67, 224),         // --site-blue-ink (#2a43e0)
            rgb(255, 255, 255),       // #ffffff on primary CTA
            rgb(2, 132, 199),         // sky inspect accent (#0284c7)
            rgb(255, 255, 255),       // on secondary
            rgb(217, 119, 6),         // amber pause/slow accent (#d97706)
            rgb(255, 255, 255),       // on tertiary
            rgb(47, 158, 68),         // ok green (#2f9e44)
            rgb(220, 38, 38),         // err red (#dc2626)
            rgb(233, 234, 237),       // --site-well (#e9eaed)
            rgb(247, 247, 248),       // card fill (--site-panel-2)
            rgb(255, 255, 255),       // raised active pill (#ffffff)
            rgb(60, 64, 71),          // --site-ink-2 (#3c4047)
            rgba(255, 255, 255, 224), // frosted dock glass (88% --site-panel)
            rgba(30, 32, 36, 22),     // segmented group track inside dock
            rgba(30, 32, 36, 15),     // --site-hover
            rgb(222, 224, 228),       // 10px subtle drafting dot on #f7f7f8
            rgb(219, 226, 235),       // --housing light (#dbe2eb)
            rgb(146, 156, 169),       // --frame-lip light (#929ca9)
            rgb(104, 115, 131),       // --housing-edge light (#687383)
            rgb(255, 255, 255),       // --case-hi light
            rgb(72, 80, 92),          // recessed control trim
            false,
        ),
    };

    let keycap = if is_dark {
        rgb(32, 34, 40)
    } else {
        rgb(240, 241, 244)
    };
    let info_soft = if is_dark {
        mix(secondary, on_surface, 0.20)
    } else {
        secondary
    };
    let primary_bg = mix(surface_variant, primary, if is_dark { 0.14 } else { 0.09 });
    let primary_border = mix(outline, primary, 0.45);
    let ok_bg = mix(surface_variant, success, if is_dark { 0.16 } else { 0.11 });
    let ok_border = mix(outline, success, 0.45);
    let warn_bg = mix(surface_variant, tertiary, if is_dark { 0.16 } else { 0.12 });
    let warn_border = mix(outline, tertiary, 0.48);
    let err_bg = mix(surface_variant, error, if is_dark { 0.15 } else { 0.10 });
    let err_surface = mix(surface_variant, error, if is_dark { 0.08 } else { 0.05 });
    let err_border = mix(outline, error, 0.45);
    let checker_a = if is_dark {
        rgb(30, 32, 37)
    } else {
        rgb(240, 241, 244)
    };
    let checker_b = if is_dark {
        rgb(21, 22, 26)
    } else {
        rgb(224, 226, 231)
    };
    let (
        case_sheen_hi,
        case_sheen_mid,
        case_sheen_lo,
        case_strap,
        case_pcb,
        case_contact,
        case_metal_hi,
        case_metal_lo,
    ) = if is_dark {
        (
            rgb(76, 84, 98),    // --case-1 dark machined top-left catchlight
            rgb(44, 50, 61),    // --case-2 dark brushed gunmetal body
            rgb(23, 27, 34),    // --case-3 dark bottom-right falloff
            rgb(39, 44, 54),    // --strap dark fluoroelastomer band
            rgb(16, 24, 32),    // --pcb dark slate-teal board (#101820)
            rgb(200, 162, 101), // --contact dark brushed gold (#c8a265)
            rgb(196, 204, 216), // brushed steel crown/shield highlight
            rgb(92, 101, 115),  // brushed steel shadow
        )
    } else {
        (
            rgb(238, 243, 249), // --case-1 light anodized silver top-left
            rgb(214, 222, 233), // --case-2 light brushed aluminum body
            rgb(176, 186, 200), // --case-3 light anodized shadow
            rgb(194, 202, 214), // --strap light fluoroelastomer band
            rgb(225, 233, 235), // --pcb light board (#e1e9eb)
            rgb(175, 121, 51),  // --contact light gold (#af7933)
            rgb(236, 241, 246), // brushed steel highlight
            rgb(142, 152, 166), // brushed steel shadow
        )
    };
    let case_glass = rgb(6, 8, 11);
    let backdrop_dark = rgb(14, 15, 17);
    let backdrop_light = rgb(247, 247, 248);

    base.with_info(info).with_many([
        (ColorToken::Surface, surface),
        (ColorToken::OnSurface, on_surface),
        (ColorToken::SurfaceVariant, surface_variant),
        (ColorToken::OnSurfaceVariant, on_surface_variant),
        (ColorToken::Outline, outline),
        (ColorToken::Shadow, shadow),
        (ColorToken::Primary, primary),
        (ColorToken::OnPrimary, on_primary),
        (ColorToken::Secondary, secondary),
        (ColorToken::OnSecondary, on_secondary),
        (ColorToken::Tertiary, tertiary),
        (ColorToken::OnTertiary, on_tertiary),
        (ColorToken::Success, success),
        (ColorToken::Error, error),
        (WELL, well),
        (PANEL, panel),
        (ELEVATED, elevated),
        (RULE, rule),
        (FAINT, faint),
        (KEYCAP, keycap),
        (INK_SOFT, ink_soft),
        (PRIMARY_SOFT, primary_soft),
        (INFO_SOFT, info_soft),
        (PRIMARY_BG, primary_bg),
        (PRIMARY_BORDER, primary_border),
        (OK_BG, ok_bg),
        (OK_BORDER, ok_border),
        (WARN_BG, warn_bg),
        (WARN_BORDER, warn_border),
        (ERR_BG, err_bg),
        (ERR_SURFACE, err_surface),
        (ERR_BORDER, err_border),
        (DOCK_GLASS, dock_glass),
        (DOCK_TRACK, dock_track),
        (HOVER_WASH, hover_wash),
        (STAGE_DOT, stage_dot),
        (CASE_HOUSING, case_housing),
        (CASE_LIP, case_lip),
        (CASE_EDGE, case_edge),
        (CASE_HIGHLIGHT, case_highlight),
        (CASE_TRIM, case_trim),
        (CASE_SHEEN_HI, case_sheen_hi),
        (CASE_SHEEN_MID, case_sheen_mid),
        (CASE_SHEEN_LO, case_sheen_lo),
        (CASE_STRAP, case_strap),
        (CASE_PCB, case_pcb),
        (CASE_CONTACT, case_contact),
        (CASE_METAL_HI, case_metal_hi),
        (CASE_METAL_LO, case_metal_lo),
        (CASE_GLASS, case_glass),
        (CHECKER_A, checker_a),
        (CHECKER_B, checker_b),
        (BACKDROP_DARK, backdrop_dark),
        (BACKDROP_LIGHT, backdrop_light),
    ])
}

/// Non-wrapping single-line label style so compact HUD chips never split across lines.
pub(crate) const fn label() -> ParagraphStyle {
    ParagraphStyle::new()
        .with_wrap(TextWrap::NoWrap)
        .with_max_lines(1)
}

/// Recessed segmented icon container inside the floating stage dock (`.mv-seg-group`).
pub(crate) const SEG_GROUP_STYLE: StylePreset = style! {
    padding: 2,
    gap: 1,
    border_radius: 7,
    bg_color: ThemedColor::Token(DOCK_TRACK),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

/// Fixed-size `26×24` dock icon button matching `.mv-dock-icon` (zero layout shift).
pub(crate) const DOCK_ICON_BUTTON_STYLE: StylePreset = style! {
    width: 26,
    height: 24,
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    justify: JustifyContent::Center,
    shrink: Fixed::ZERO,
};

/// Compact top-strip control pill (`height: 24`, `border_radius: 6`).
pub(crate) const TOP_ACTION_BUTTON_STYLE: StylePreset = style! {
    height: 24,
    padding: Padding::hv_px(7, 0),
    gap: 4,
    border_radius: 6,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const TELEMETRY_CHIP_STYLE: StylePreset = style! {
    height: 22,
    padding: Padding::hv_px(7, 0),
    gap: 5,
    border_radius: 6,
    border: (ThemedColor::Token(RULE), 1),
    bg_color: ThemedColor::Token(PANEL),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const COMPACT_BUTTON_STYLE: StylePreset = style! {
    height: 22,
    padding: Padding::hv_px(6, 0),
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const MODEL_STEP_BUTTON_STYLE: StylePreset = style! {
    width: 20,
    height: 20,
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const MODEL_PILL_BUTTON_STYLE: StylePreset = style! {
    height: 21,
    padding: Padding::hv_px(6, 0),
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};
