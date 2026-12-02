//! Side-by-side AOT vs `mirvm` dual-mode & live hot-reload demo styled with
//! mirui's native `showcase_theme` (`showcase-dark` & `showcase-light`).
//!
//! Run interactively:
//!   `cargo run -p gallery --example mirvm_hot_reload_demo`
//!
//! Render headless PNG snapshots:
//!   `cargo run -p gallery --no-default-features --features snapshot --example mirvm_hot_reload_demo -- --snapshot .local/screenshots/mirvm_hot_reload_demo.png`
//!   `cargo run -p gallery --no-default-features --features snapshot --example mirvm_hot_reload_demo -- --variant track --snapshot .local/screenshots/mirvm_hot_reload_track.png`
//!   `cargo run -p gallery --no-default-features --features snapshot --example mirvm_hot_reload_demo -- --light --snapshot .local/screenshots/mirvm_hot_reload_light.png`

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use mircc::Compiler;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::resource::ResourceManager;
use mirui::gallery::showcase_theme;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::Path as VectorPath;
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::widgets::{Button, Text};
use mirvm::{Module, ModulePackage, ModuleResourcesPlugin, ModuleSyncEvent, mount};

#[path = "mirvm_hot_reload/panel.rs"]
mod panel;

use panel::panel as aot_panel;

const VIEWPORT: (u16, u16) = (760, 468);
const EMBEDDED_STUDIO_FONT_MIRX: &[u8] =
    include_bytes!("../../src/gallery/demos/assets/ui_geist.mirx");
const EMBEDDED_FALLBACK_CJK_MIRX: &[u8] =
    include_bytes!("../../src/gallery/demos/assets/play_ui.mirx");
const EMBEDDED_BUNDLE_MONO_MIRX: &[u8] =
    include_bytes!("../../src/render/font/assets/default.mirx");

const ROOT_STYLE: StylePreset = style! {
    padding: 18,
    gap: 12,
    bg_color: ColorToken::Surface,
};

const PANE_FRAME: StylePreset = style! {
    padding: 12,
    gap: 10,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 12,
};

const TOOLBAR_STYLE: StylePreset = style! {
    padding: Padding::hv_px(12, 8),
    gap: 8,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 12,
    align: AlignItems::Center,
    justify: JustifyContent::SpaceBetween,
};

const DOCK_BTN_PRIMARY: StylePreset<Button> = style! {
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary,
    border_radius: 8,
    font_size: 11,
};

const DOCK_BTN_NEUTRAL: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

const DOCK_BTN_SUBTLE: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

const TRACK_HUD_VARIANT_SRC: &str = r#"
    const PANEL_CARD: StylePreset = style! {
        padding: 14,
        gap: 12,
        bg_color: ColorToken::Surface,
        border: (ColorToken::Primary, 1),
        border_radius: 10,
    };

    const GAUGE_WELL: StylePreset = style! {
        padding: 4,
        bg_color: ColorToken::SurfaceVariant,
        border: (ColorToken::Outline, 1),
        border_radius: 7,
    };

    const BTN_PRIMARY: StylePreset<Button> = style! {
        normal_color: ColorToken::Primary,
        pressed_color: ColorToken::Secondary,
        text_color: ColorToken::OnPrimary,
        border_radius: 8,
        font_size: 11,
    };

    const BTN_NEUTRAL: StylePreset<Button> = style! {
        normal_color: ColorToken::SurfaceVariant,
        pressed_color: ColorToken::Outline,
        text_color: ColorToken::OnSurface,
        border: (ColorToken::Outline, 1),
        border_radius: 8,
        font_size: 11,
    };

    const BTN_GHOST: StylePreset<Button> = style! {
        normal_color: ColorToken::Surface,
        pressed_color: ColorToken::SurfaceVariant,
        text_color: ColorToken::OnSurfaceVariant,
        border: (ColorToken::Outline, 1),
        border_radius: 8,
        font_size: 11,
    };

    const BUNDLE_STRIP: StylePreset = style! {
        padding: Padding::hv_px(12, 8),
        bg_color: ColorToken::SurfaceVariant,
        border: (ColorToken::Outline, 1),
        border_radius: 12,
        align: AlignItems::Center,
        justify: JustifyContent::SpaceBetween,
    };

    const ASSET_CHIP: StylePreset = style! {
        height: 28,
        padding: Padding::hv_px(10, 0),
        gap: 8,
        bg_color: ColorToken::Surface,
        border: (ColorToken::Outline, 1),
        border_radius: 8,
        align: AlignItems::Center,
    };

    pub enum DriveMode {
        Eco,
        Sport,
        Boost,
    }

    #[model(export)]
    pub struct Telemetry {
        #[observe]
        pub rpm: i32,
        #[observe]
        pub mode: DriveMode,
        #[observe]
        pub alert_open: bool,
    }

    #[model]
    impl Telemetry {
        pub fn new() -> Self {
            Self { rpm: 4800, mode: DriveMode::Sport, alert_open: false }
        }
        pub fn rev(&mut self, delta: i32) {
            let bonus = match self.mode {
                DriveMode::Eco => 0,
                DriveMode::Sport => 350,
                DriveMode::Boost => 700,
            };
            self.rpm = (self.rpm + delta + bonus).clamp(800, 9000);
        }
        pub fn cycle_mode(&mut self) {
            self.mode = match self.mode {
                DriveMode::Eco => DriveMode::Sport,
                DriveMode::Sport => DriveMode::Boost,
                DriveMode::Boost => DriveMode::Eco,
            };
        }
        pub fn toggle_alert(&mut self) {
            self.alert_open = !self.alert_open;
        }

        pub fn reset(&mut self) {
            self.rpm = 3000;
            self.mode = DriveMode::Sport;
        }
    }

    #[compose(export)]
    pub fn panel(state: model!(Telemetry)) -> Entity {
        ui! {
            Column (style: PANEL_CARD, width: Dimension::FULL, height: 224, container: true) {
                Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                    Row (gap: 8, align: AlignItems::Center) {
                        Image (src: "track_emblem", frame: (22, 22))
                        Column (gap: 1) {
                            Text (
                                font_size: 14,
                                text_color: ColorToken::OnSurface,
                                t!("track.banner")
                            )
                            Text (
                                font_size: 10,
                                text_color: ColorToken::Primary,
                                "HOT-SWAPPED | STATE KEPT"
                            )
                        }
                    }
                    Row (
                        padding: Padding::hv(9, 3),
                        gap: 5,
                        border_radius: 10,
                        align: AlignItems::Center,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Primary, 1)
                    ) {
                        Column (
                            frame: (6, 6),
                            border_radius: 3,
                            bg_color: ColorToken::Success
                        )
                        Text (
                            capacity: 16,
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            ${
                                match state.mode() {
                                    DriveMode::Eco => "CRUISE",
                                    DriveMode::Sport => "ATTACK",
                                    DriveMode::Boost => "OVERDRIVE",
                                }
                            }
                        )
                    }
                }
                Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                    Row (gap: 6, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 12,
                            font_size: @width { if width < Fixed::from_int(310) { 26_u16 } else { 34_u16 } },
                            text_color: ColorToken::OnSurface,
                            ${ format_args!("{:04}", state.rpm()) }
                        )
                        Text (
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            "RPM"
                        )
                    }
                    Column (gap: 3, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurface,
                            ${ format_args!("LOAD  {:.1}%", Fixed::from_int(state.rpm()) / Fixed::from_int(90)) }
                        )
                        Text (
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${ format_args!("HEX   0x{:04X}", state.rpm()) }
                        )
                    }
                }
                Column (style: GAUGE_WELL, width: Dimension::FULL, height: 24) {
                    Row (width: Dimension::FULL, gap: 3, padding: @width { if width < Fixed::from_int(310) { Padding::px(0) } else { Padding::hv_px(2, 0) } }, align: AlignItems::Center) {
                        walk 0..14 with idx {
                            Column (
                                grow: 1,
                                height: 14,
                                animate: (bg_color = SNAPPY, border_radius = SMOOTH),
                                border_radius: ${ if state.rpm() >= (idx + 1) * 600 { 3 } else { 1 } },
                                bg_color: ${
                                    if state.rpm() >= (idx + 1) * 600 {
                                        if idx >= 10 { ColorToken::Error } else { ColorToken::Success }
                                    } else {
                                        ColorToken::Surface
                                    }
                                }
                            )
                        }
                    }
                }
                Row (width: Dimension::FULL, gap: 8) {
                    Button (style: BTN_PRIMARY, grow: 1.25, height: 30, capacity: 16, "+600 REV") on Tap { state.rev(600); }
                    Button (style: BTN_NEUTRAL, grow: 1, height: 30, capacity: 12, "Map") on Tap { state.cycle_mode(); }
                    Button (style: BTN_GHOST, grow: 1, height: 30, capacity: 12, "Zero") on Tap { state.reset(); }
                }
                Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
                    Button (style: BTN_NEUTRAL, frame: (92, 24), "Alert") on Tap { state.toggle_alert(); }
                    Stack (grow: 1, height: 24) {
                        if ${ state.alert_open() } {
                            View (
                                    width: Dimension::FULL,
                                height: 24,
                                padding: Padding::hv_px(8, 3),
                                bg_color: ColorToken::SurfaceVariant,
                                border_radius: 6,
                                enter: SNAPPY.slide_px(0, 10).fade(),
                                exit: INTERACTIVE.fade()
                            ) [OffscreenRender::new()] {
                                Text (font_size: 11, "Signal above threshold")
                            }
                        }
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn bundle_strip() -> Entity {
        ui! {
            Row (style: BUNDLE_STRIP, frame: (724, 48)) {
                Row (style: ASSET_CHIP) {
                    Image (src: "track_emblem", frame: (18, 18))
                    Text (font_size: 11, text_color: ColorToken::OnSurface, "IMG Track 24x24")
                }
                Row (style: ASSET_CHIP) {
                    Image (src: "bolt_vec", frame: (18, 18), color: ColorToken::Success)
                    Text (font_size: 11, text_color: ColorToken::OnSurface, "VEC Apex Crest")
                }
                Row (style: ASSET_CHIP) {
                    Text (
                        font: FontToken::custom("hud_mono"),
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        "FONT hud_mono"
                    )
                }
                Row (style: ASSET_CHIP) {
                    Text (
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        t!("bundle.tag")
                    )
                }
            }
        }
    }
"#;

#[derive(Clone, Copy)]
enum BundleTheme {
    Telemetry,
    TrackHud,
}

/// Restrained 24x24 transparent geometric emblem matching mirui's palette on
/// both `showcase-dark` and `showcase-light`.
fn build_emblem_rgba(theme: BundleTheme) -> Vec<u8> {
    const N: usize = 24;
    let mut pixels = vec![0u8; N * N * 4];
    let cx = 11.5f32;
    let cy = 11.5f32;
    let (ar, ag, ab) = match theme {
        BundleTheme::Telemetry => (92u8, 114u8, 255u8), // mirui wordmark blue
        BundleTheme::TrackHud => (52u8, 178u8, 84u8),   // mirui showcase green
    };
    for y in 0..N {
        for x in 0..N {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring_cov = (1.35 - (dist - 9.1).abs()).clamp(0.0, 1.0);
            let dot_cov = (3.4 - dist).clamp(0.0, 1.0);
            let axis_x = (0.85 - dx.abs()).clamp(0.0, 1.0);
            let axis_y = (0.85 - dy.abs()).clamp(0.0, 1.0);
            let axis_band = if (4.4..=7.8).contains(&dist) {
                axis_x.max(axis_y) * 0.55
            } else {
                0.0
            };
            let cov = ring_cov.max(dot_cov).max(axis_band);
            if cov <= 0.01 {
                continue;
            }
            let idx = (y * N + x) * 4;
            pixels[idx] = ar;
            pixels[idx + 1] = ag;
            pixels[idx + 2] = ab;
            pixels[idx + 3] = (cov * 255.0).round() as u8;
        }
    }
    pixels
}

static BOLT_PATH: VectorPath = path!("M 14 2 L 5 13 L 11 13 L 10 22 L 19 10 L 13 10 Z");
static APEX_CREST_PATH: VectorPath = path!(
    "M 12 3 L 21 12 L 17 12 L 12 7 L 7 12 L 3 12 Z M 12 11 L 21 20 L 17 20 L 12 15 L 7 20 L 3 20 Z"
);

fn package_bundle(mrvm_bytes: Vec<u8>, theme: BundleTheme) -> Result<Vec<u8>, String> {
    let font = mirx::font::Font::from_mirx(EMBEDDED_BUNDLE_MONO_MIRX)
        .map_err(|err| format!("decode bundled font mirx: {err}"))?;
    let icon_path = match theme {
        BundleTheme::Telemetry => &BOLT_PATH,
        BundleTheme::TrackHud => &APEX_CREST_PATH,
    };

    let mut pkg = ModulePackage::new(mrvm_bytes)
        .with_i18n(Locale::EnUs, "hud.banner", "Telemetry Unit")
        .with_i18n(Locale::ZhCn, "hud.banner", "动力遥测")
        .with_font("hud_mono", 8, font)
        .with_image_rgba(
            "emblem_img",
            24,
            24,
            build_emblem_rgba(BundleTheme::Telemetry),
        )
        .with_path("bolt_vec", icon_path);

    pkg = match theme {
        BundleTheme::Telemetry => pkg
            .with_i18n(Locale::EnUs, "bundle.tag", "I18N Telemetry EN")
            .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 遥测 中文"),
        BundleTheme::TrackHud => pkg
            .with_i18n(Locale::EnUs, "track.banner", "Track Attack")
            .with_i18n(Locale::ZhCn, "track.banner", "高速模式")
            .with_i18n(Locale::EnUs, "bundle.tag", "I18N Track EN")
            .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 高速 中文")
            .with_image_rgba(
                "track_emblem",
                24,
                24,
                build_emblem_rgba(BundleTheme::TrackHud),
            ),
    };

    pkg.encode_mirx().map_err(|err| err.to_string())
}

#[model]
struct StudioStatus {
    #[observe]
    reloads: u32,
    #[observe]
    mirx_bytes: u32,
    #[observe]
    has_error: bool,
    #[observe]
    message: String,
}

#[model]
impl StudioStatus {
    fn new() -> Self {
        Self {
            reloads: 0,
            mirx_bytes: 0,
            has_error: false,
            message: String::from("Live | 0 reloads"),
        }
    }

    fn record_sync(&mut self, event: &ModuleSyncEvent, show_reload_timing: bool) {
        if let Some(err) = &event.error {
            self.has_error = true;
            let end = err.char_indices().nth(24).map_or(err.len(), |(idx, _)| idx);
            self.message = format!("Blocked | {}", &err[..end]);
            return;
        }
        if event.mirx_len > 0 {
            self.mirx_bytes = event.mirx_len as u32;
        }
        self.has_error = false;
        if event.is_reload {
            self.reloads = self.reloads.saturating_add(1);
            self.message = format!("Swapped #{}", self.reloads);
            if show_reload_timing {
                use std::fmt::Write;
                let ms_tenths = (event.elapsed_us / 100).max(1);
                let _ = write!(self.message, " | {}.{} ms", ms_tenths / 10, ms_tenths % 10);
            }
        } else {
            self.message = String::from("Live | 0 reloads");
        }
    }
}

#[derive(Clone, Copy)]
enum SwapAction {
    DefaultFromDisk,
    TrackHudVariant,
    TestDenylistGuard,
}

#[derive(Clone)]
struct ActiveSource {
    action: Rc<Cell<SwapAction>>,
    last_disk_stamp: Rc<Cell<Option<(u128, u64)>>>,
}

fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((mtime, meta.len()))
}

impl ActiveSource {
    fn new(initial: SwapAction) -> Self {
        let initial_stamp = file_stamp(&panel_source_path());
        Self {
            action: Rc::new(Cell::new(initial)),
            last_disk_stamp: Rc::new(Cell::new(initial_stamp)),
        }
    }

    fn set(&self, action: SwapAction) {
        self.last_disk_stamp.set(file_stamp(&panel_source_path()));
        self.action.set(action);
    }

    fn compile(&self) -> Result<Vec<u8>, String> {
        let source_path = panel_source_path();
        let current_stamp = file_stamp(&source_path);
        if current_stamp.is_some() && current_stamp != self.last_disk_stamp.get() {
            self.last_disk_stamp.set(current_stamp);
            self.action.set(SwapAction::DefaultFromDisk);
        }
        let compiler = Compiler::new().with_module_name("telemetry_panel");
        match self.action.get() {
            SwapAction::DefaultFromDisk => {
                let out = compiler
                    .compile_file(&source_path)
                    .map_err(|err| err.to_string())?;
                package_bundle(out.mrvm_bytes, BundleTheme::Telemetry)
            }
            SwapAction::TrackHudVariant => {
                let out = compiler
                    .compile_str(TRACK_HUD_VARIANT_SRC)
                    .map_err(|err| err.to_string())?;
                package_bundle(out.mrvm_bytes, BundleTheme::TrackHud)
            }
            SwapAction::TestDenylistGuard => {
                let out = compiler
                    .compile_str("pub fn forbidden() { unsafe { } }")
                    .map_err(|err| err.to_string())?;
                ModulePackage::new(out.mrvm_bytes)
                    .encode_mirx()
                    .map_err(|err| err.to_string())
            }
        }
    }
}

#[event]
fn trigger_hot_swap(
    action: SwapAction,
    source: res!(ActiveSource),
    modules: res!(ResourceManager<Module>),
) {
    source.set(action);
    let _ = modules.reload("telemetry_panel");
}

#[event]
fn toggle_locale(i18n: res!(mut I18n)) {
    let next = if i18n.locale() == Locale::EnUs {
        Locale::ZhCn
    } else {
        Locale::EnUs
    };
    i18n.set_locale(next);
}

#[event]
fn toggle_theme(theme: res!(Theme), commands: commands!()) {
    let next = if theme.id().as_str() == showcase_theme::DARK_ID {
        showcase_theme::LIGHT_ID
    } else {
        showcase_theme::DARK_ID
    };
    commands.set_theme(next);
}

#[compose]
fn register_studio_fonts() {
    res!(FontManager).with(|manager| {
        let limits = &mirx::reader::PayloadLimits::HOST;
        let base = Font::from_mirx("Geist Studio", 12, EMBEDDED_STUDIO_FONT_MIRX, limits)
            .expect("Geist UI font");
        let fallback = Font::from_mirx("MiSans Studio", 12, EMBEDDED_FALLBACK_CJK_MIRX, limits)
            .expect("MiSans CJK fallback font");
        manager.add_static(FontToken::Default, base.clone());
        manager.add_static(FontToken::Heading, base.clone());
        manager.add_static(FontToken::Mono, base);
        manager.add_static(FontToken::FALLBACK, fallback);
    });
}

#[compose]
fn studio_shell(status: model!(StudioStatus), aot_telemetry: model!(panel::Telemetry)) -> Entity {
    ui! {
        Column (style: ROOT_STYLE, frame: (760, 468)) {
            Row (width: 724, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 10, align: AlignItems::Center) {
                    Row (
                        frame: (28, 28),
                        border_radius: 7,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Outline, 1),
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Column (
                            frame: (10, 10),
                            border_radius: 5,
                            bg_color: ColorToken::Primary
                        )
                    }
                    Column (gap: 1) {
                        Text (
                            font_size: 17,
                            text_color: ColorToken::OnSurface,
                            "mirvm Studio"
                        )
                        Text (
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            "Dual-mode AOT & .mirx live bytecode"
                        )
                    }
                }
                Row (gap: 8, align: AlignItems::Center) {
                    Row (
                        padding: Padding::hv(10, 4),
                        border_radius: 11,
                        align: AlignItems::Center,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Outline, 1)
                    ) {
                        Text (
                            capacity: 24,
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${
                                format_args!(
                                    "mirx {}.{} KB", status.mirx_bytes() / 1024, (status.mirx_bytes() % 1024) / 103
                                )
                            }
                        )
                    }
                    Row (
                        padding: Padding::hv(10, 4),
                        gap: 6,
                        border_radius: 11,
                        align: AlignItems::Center,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Outline, 1)
                    ) {
                        Column (
                            frame: (6, 6),
                            border_radius: 3,
                            bg_color: ${ if status.has_error() { ColorToken::Error } else { ColorToken::Success } }
                        )
                        Text (
                            font_size: 10,
                            text_color: ${ if status.has_error() { ColorToken::Error } else { ColorToken::OnSurfaceVariant } },
                            ${ status.message() }
                        )
                    }
                }
            }
            Row (width: 724, gap: 14) {
                Column (style: PANE_FRAME, width: 355) {
                    Row (
                        width: 331,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        Text (font_size: 12, text_color: ColorToken::OnSurface, "01 / AOT Native")
                        Text (
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            "rustc + mirui-macros"
                        )
                    }
                    aot_panel (aot_telemetry)
                }
                Column (style: PANE_FRAME, width: 355) {
                    Row (
                        width: 331,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        Text (
                            font_size: 12,
                            text_color: ColorToken::OnSurface,
                            "02 / mirvm Bytecode"
                        )
                        Text (
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            "mircc -> .mirx"
                        )
                    }
                    mount ("telemetry_panel::panel")
                }
            }
            mount ("telemetry_panel::bundle_strip")
            Row (style: TOOLBAR_STYLE, frame: (724, 48)) {
                Row (gap: 8, align: AlignItems::Center) {
                    Button (style: DOCK_BTN_NEUTRAL, frame: (136, 30), "Telemetry (Disk)") on Tap(trigger_hot_swap::callback(SwapAction::DefaultFromDisk))
                    Button (style: DOCK_BTN_PRIMARY, frame: (136, 30), "Swap: Track HUD") on Tap(trigger_hot_swap::callback(SwapAction::TrackHudVariant))
                    Button (style: DOCK_BTN_NEUTRAL, frame: (96, 30), "EN / ZH") on Tap(toggle_locale::callback())
                    Button (style: DOCK_BTN_NEUTRAL, frame: (108, 30), "Dark / Light") on Tap(toggle_theme::callback())
                }
                Button (style: DOCK_BTN_SUBTLE, frame: (116, 30), "Test Denylist") on Tap(trigger_hot_swap::callback(SwapAction::TestDenylistGuard))
            }
        }
    }
}

fn panel_source_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mirvm_hot_reload/panel.rs")
}

type TelemetryHandle = <panel::Telemetry as mirui::core::model::Model>::Handle;

fn setup_demo<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    show_reload_timing: bool,
) -> (Entity, ActiveSource, TelemetryHandle) {
    showcase_theme::install(app);

    let source = ActiveSource::new(SwapAction::DefaultFromDisk);
    app.add_resource(source.clone());

    let status = app.add_model(StudioStatus::new()).finish();
    let aot_telemetry = app.add_model(panel::Telemetry::new()).finish();

    let loader_source = source.clone();
    let status_for_sync = status.clone();
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_byte_loader(move |token| {
                (token == "telemetry_panel").then(|| loader_source.compile())
            })
            .watch_file("telemetry_panel", panel_source_path())
            .on_sync(move |event| status_for_sync.record_sync(event, show_reload_timing)),
    );

    let root = app.spawn_root().id();
    app.compose(root, register_studio_fonts());
    app.compose(root, studio_shell(status, aot_telemetry.clone()));
    (root, source, aot_telemetry)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out_path = args
            .get(pos + 1)
            .filter(|arg| !arg.starts_with('-'))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".local/screenshots/mirvm_hot_reload_demo.png"));
        let track_variant = args
            .iter()
            .position(|a| a == "--variant")
            .and_then(|i| args.get(i + 1))
            .is_some_and(|v| v == "track");
        let light_theme = args.iter().any(|a| a == "--light");
        render_snapshot(&out_path, track_variant, light_theme);
        return;
    }

    gallery::run("mirui — mirvm Studio", VIEWPORT.0, VIEWPORT.1, |setup| {
        setup
            .app
            .add_plugin(mirui::app::plugins::StdInstantClockPlugin);
        setup_demo(setup.app, true).0
    });
}

#[cfg(feature = "snapshot")]
fn render_snapshot(out_path: &Path, track_variant: bool, light_theme: bool) {
    use mirvm::{MirvmAppExt, Val};

    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    app.with_default_widgets();
    app.with_default_systems();
    app.world.insert_resource(MonoClock::manual(0));
    let (_root, source, _) = setup_demo(&mut app, false);
    if light_theme {
        app.set_theme(showcase_theme::LIGHT_ID)
            .expect("switch to showcase-light");
    }
    app.step();
    app.step();
    if track_variant {
        // Exercise the exact same ResourceManager<Module>::reload path as clicking "Swap: Track HUD".
        source.set(SwapAction::TrackHudVariant);
        app.reload_module_token("telemetry_panel")
            .expect("schedule Track HUD reload");
        app.step();

        let vm_module_id = app
            .module_id("telemetry_panel")
            .expect("telemetry_panel module");
        let slot_id = app
            .module_model_slot(vm_module_id, "Telemetry")
            .expect("Telemetry slot");
        app.call_model_method(vm_module_id, slot_id, "rev", &[Val::i32(600)])
            .expect("rev telemetry 1");
        app.call_model_method(vm_module_id, slot_id, "rev", &[Val::i32(600)])
            .expect("rev telemetry 2");
        app.step();
    }

    for _ in 0..30 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(16);
        app.step();
    }
    let texture = app
        .snapshot()
        .expect("snapshot render")
        .expect("root present");
    let pixels = texture.pixels().expect("pixels").expect("cpu pixels");
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).expect("create screenshot dir");
    }
    let file = std::fs::File::create(out_path).expect("create png");
    let mut encoder = png::Encoder::new(file, u32::from(VIEWPORT.0), u32::from(VIEWPORT.1));
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(pixels.bytes()).expect("png bytes");
    println!("saved snapshot to {}", out_path.display());
}

#[cfg(not(feature = "snapshot"))]
fn render_snapshot(_out_path: &Path, _track_variant: bool, _light_theme: bool) {
    eprintln!("--snapshot requires `--no-default-features --features snapshot`");
}

#[cfg(all(test, feature = "snapshot"))]
#[test]
fn both_panes_enter_and_exit_with_either_module() {
    use mirui::anim::is_exiting;
    use mirui::ui::{OffscreenRender, branch::is_hidden_in_tree};
    use mirvm::MirvmAppExt;

    for track in [false, true] {
        let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
        app.with_default_widgets().with_default_systems();
        app.world.insert_resource(MonoClock::manual(0));
        let (_, source, native) = setup_demo(&mut app, false);
        app.step();
        if track {
            source.set(SwapAction::TrackHudVariant);
            app.reload_module_token("telemetry_panel").unwrap();
        }
        app.step();
        let module = app.module_id("telemetry_panel").unwrap();
        let slot = app.module_model_slot(module, "Telemetry").unwrap();
        let cards: Vec<_> = app
            .world
            .query::<OffscreenRender>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        assert_eq!(cards.len(), 2, "one presence card in each pane");
        assert!(
            cards
                .iter()
                .all(|&card| is_hidden_in_tree(&app.world, card))
        );
        for show in [true, false] {
            native.toggle_alert();
            app.call_model_method(module, slot, "toggle_alert", &[])
                .unwrap();
            app.step();
            for &card in &cards {
                assert_eq!(is_exiting(&app.world, card), !show);
                if show {
                    assert_eq!(app.world.get::<OffscreenRender>(card).unwrap().opacity, 0);
                }
            }
            for _ in 0..30 {
                app.world
                    .resource_mut::<MonoClock>()
                    .unwrap()
                    .advance_ms(16);
                app.step();
            }
            for &card in &cards {
                assert!(!is_exiting(&app.world, card));
                assert_eq!(is_hidden_in_tree(&app.world, card), !show);
            }
        }
    }
}
