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

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use mirc::{BundleAssetSource, CompileOptions};
use mirui::core::i18n::{I18n, Locale};
use mirui::gallery::showcase_theme;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::Path as VectorPath;
use mirui::render::raster::FillRule;
use mirui::render::scene::{Paint, SceneOp};
use mirui::types::{Color, Transform};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::widgets::{Button, Text};
use mirvm::hot_reload::{HotReloadOutcome, HotReloadPlugin, HotReloadQueue, HotReloader};
use mirvm::runtime::{MirvmAppExt, ModuleId};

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
    }

    #[model]
    impl Telemetry {
        pub fn new() -> Self {
            Self { rpm: 4800, mode: DriveMode::Sport }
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
        pub fn reset(&mut self) {
            self.rpm = 3000;
            self.mode = DriveMode::Sport;
        }
    }

    #[compose(export)]
    pub fn panel(state: model!(Telemetry)) -> Entity {
        ui! {
            Column (style: PANEL_CARD, frame: (331, 204)) {
                Row (width: 303, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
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
                        ) {}
                        Text (
                            capacity: 16,
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            ${ match state.mode() {
                                DriveMode::Eco => "CRUISE",
                                DriveMode::Sport => "ATTACK",
                                DriveMode::Boost => "OVERDRIVE",
                            }}
                        )
                    }
                }

                Row (width: 303, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                    Row (gap: 6, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 12,
                            font_size: 34,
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

                Column (style: GAUGE_WELL, width: 303, height: 24) {
                    Row (gap: 3, align: AlignItems::Center) {
                        walk 0..14 with idx {
                            Column (
                                frame: (18, 14),
                                border_radius: 3,
                                bg_color: ${
                                    if state.rpm() >= (idx + 1) * 600 {
                                        if idx >= 10 {
                                            ColorToken::Error
                                        } else {
                                            ColorToken::Success
                                        }
                                    } else {
                                        ColorToken::Surface
                                    }
                                }
                            ) {}
                        }
                    }
                }

                Row (width: 303, gap: 8) {
                    Button (style: BTN_PRIMARY, frame: (115, 30), capacity: 16, "+600 REV") on Tap {
                        state.rev(600);
                    }
                    Button (style: BTN_NEUTRAL, frame: (90, 30), capacity: 12, "Map") on Tap {
                        state.cycle_mode();
                    }
                    Button (style: BTN_GHOST, frame: (82, 30), capacity: 12, "Zero") on Tap {
                        state.reset();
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
                        font: FontToken::dynamic("hud_mono"),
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

fn decode_bundled_font() -> mirx::font::Font {
    let reader = mirx::Reader::open(EMBEDDED_BUNDLE_MONO_MIRX).expect("open bundled mono mirx");
    let font_chunk = reader
        .chunks()
        .find(|c| c.chunk_type() == mirx::ChunkType::FONT)
        .expect("embedded font chunk");
    mirx::font::Font::decode(font_chunk.payload()).expect("decode MIRX font")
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

fn build_vector_scene(theme: BundleTheme) -> mirx::scene::Scene {
    let mut path = VectorPath::new();
    match theme {
        BundleTheme::Telemetry => {
            path.move_to(Point::new(Fixed::from_int(14), Fixed::from_int(2)))
                .line_to(Point::new(Fixed::from_int(5), Fixed::from_int(13)))
                .line_to(Point::new(Fixed::from_int(11), Fixed::from_int(13)))
                .line_to(Point::new(Fixed::from_int(10), Fixed::from_int(22)))
                .line_to(Point::new(Fixed::from_int(19), Fixed::from_int(10)))
                .line_to(Point::new(Fixed::from_int(13), Fixed::from_int(10)))
                .close();
        }
        BundleTheme::TrackHud => {
            path.move_to(Point::new(Fixed::from_int(12), Fixed::from_int(3)))
                .line_to(Point::new(Fixed::from_int(21), Fixed::from_int(12)))
                .line_to(Point::new(Fixed::from_int(17), Fixed::from_int(12)))
                .line_to(Point::new(Fixed::from_int(12), Fixed::from_int(7)))
                .line_to(Point::new(Fixed::from_int(7), Fixed::from_int(12)))
                .line_to(Point::new(Fixed::from_int(3), Fixed::from_int(12)))
                .close();
            path.move_to(Point::new(Fixed::from_int(12), Fixed::from_int(11)))
                .line_to(Point::new(Fixed::from_int(21), Fixed::from_int(20)))
                .line_to(Point::new(Fixed::from_int(17), Fixed::from_int(20)))
                .line_to(Point::new(Fixed::from_int(12), Fixed::from_int(15)))
                .line_to(Point::new(Fixed::from_int(7), Fixed::from_int(20)))
                .line_to(Point::new(Fixed::from_int(3), Fixed::from_int(20)))
                .close();
        }
    }
    let op = SceneOp::FillPath {
        path,
        transform: Transform::IDENTITY,
        paint: Paint::Color(Color::rgb(255, 255, 255).into()),
        opa: 255,
        fill_rule: FillRule::EvenOdd,
    };
    mirx::scene::Scene::from_ops(vec![op.into()])
}

fn compile_options_for(theme: BundleTheme) -> CompileOptions {
    let mut i18n_overlay = vec![
        (
            String::from("en-US"),
            String::from("hud.banner"),
            String::from("Telemetry Unit"),
        ),
        (
            String::from("zh-CN"),
            String::from("hud.banner"),
            String::from("动力遥测"),
        ),
    ];
    let mut bundle_assets = vec![
        BundleAssetSource::Font {
            name: String::from("hud_mono"),
            size_hint: 8,
            font: decode_bundled_font(),
        },
        BundleAssetSource::ImageRgba {
            name: String::from("emblem_img"),
            width: 24,
            height: 24,
            pixels: build_emblem_rgba(BundleTheme::Telemetry),
        },
        BundleAssetSource::Vector {
            name: String::from("bolt_vec"),
            scene: build_vector_scene(theme),
        },
    ];
    match theme {
        BundleTheme::Telemetry => {
            i18n_overlay.push((
                String::from("en-US"),
                String::from("bundle.tag"),
                String::from("I18N Telemetry EN"),
            ));
            i18n_overlay.push((
                String::from("zh-CN"),
                String::from("bundle.tag"),
                String::from("I18N 遥测 中文"),
            ));
        }
        BundleTheme::TrackHud => {
            i18n_overlay.push((
                String::from("en-US"),
                String::from("track.banner"),
                String::from("Track Attack"),
            ));
            i18n_overlay.push((
                String::from("zh-CN"),
                String::from("track.banner"),
                String::from("高速模式"),
            ));
            i18n_overlay.push((
                String::from("en-US"),
                String::from("bundle.tag"),
                String::from("I18N Track EN"),
            ));
            i18n_overlay.push((
                String::from("zh-CN"),
                String::from("bundle.tag"),
                String::from("I18N 高速 中文"),
            ));
            bundle_assets.push(BundleAssetSource::ImageRgba {
                name: String::from("track_emblem"),
                width: 24,
                height: 24,
                pixels: build_emblem_rgba(BundleTheme::TrackHud),
            });
        }
    }

    CompileOptions {
        module_name: Some(String::from("telemetry_panel")),
        i18n_overlay,
        bundle_assets,
        extensions: Vec::new(),
    }
}

#[model]
struct StudioStatus {
    #[observe]
    reloads: u32,
    #[observe]
    mirx_bytes: u32,
    #[observe]
    last_us: u32,
    #[observe]
    has_error: bool,
    #[observe]
    message: String,
}

#[model]
impl StudioStatus {
    fn new(mirx_bytes: usize, initial_us: u64) -> Self {
        Self {
            reloads: 0,
            mirx_bytes: mirx_bytes as u32,
            last_us: initial_us as u32,
            has_error: false,
            message: String::from("Live | 0 reloads"),
        }
    }

    fn record_outcome(&mut self, outcome: &HotReloadOutcome) {
        self.last_us = outcome.elapsed_us as u32;
        if let Some(err) = &outcome.error {
            self.has_error = true;
            self.message = format!("Blocked | {}", err.chars().take(24).collect::<String>());
        } else {
            self.reloads = self.reloads.saturating_add(1);
            if outcome.mirx_len > 0 {
                self.mirx_bytes = outcome.mirx_len as u32;
            }
            self.has_error = false;
            let ms_tenths = (self.last_us / 100).max(1);
            self.message = format!(
                "Swapped #{} | {}.{} ms",
                self.reloads,
                ms_tenths / 10,
                ms_tenths % 10
            );
        }
    }
}

#[derive(Clone, Copy)]
enum SwapAction {
    DefaultFromDisk,
    TrackHudVariant,
    TestDenylistGuard,
}

#[event]
fn trigger_hot_swap(module_id: ModuleId, action: SwapAction, queue: res!(mut HotReloadQueue)) {
    let source_path = panel_source_path();
    queue.push(module_id, move || match action {
        SwapAction::DefaultFromDisk => {
            mirc::compile_file(&source_path, &compile_options_for(BundleTheme::Telemetry))
                .map(|out| out.mirx_bytes)
                .map_err(|err| err.to_string())
        }
        SwapAction::TrackHudVariant => mirc::compile_str(
            TRACK_HUD_VARIANT_SRC,
            &compile_options_for(BundleTheme::TrackHud),
        )
        .map(|out| out.mirx_bytes)
        .map_err(|err| err.to_string()),
        SwapAction::TestDenylistGuard => {
            mirc::compile_str("pub fn forbidden() { unsafe { } }", &Default::default())
                .map(|out| out.mirx_bytes)
                .map_err(|err| err.to_string())
        }
    });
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
fn studio_shell(
    status: model!(StudioStatus),
    aot_telemetry: model!(panel::Telemetry),
    vm_module_id: ModuleId,
) -> Entity {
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
                        ) {}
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
                            ${ format_args!("mirx {}.{} KB", status.mirx_bytes() / 1024, (status.mirx_bytes() % 1024) / 103) }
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
                        ) {}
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
                    Row (width: 331, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 12, text_color: ColorToken::OnSurface, "01 / AOT Native")
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "rustc + mirui-macros")
                    }
                    aot_panel(aot_telemetry)
                }
                Column (style: PANE_FRAME, width: 355) {
                    Row (width: 331, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 12, text_color: ColorToken::OnSurface, "02 / mirvm Bytecode")
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "mirc -> .mirx")
                    }
                    Column (id: "vm_mount_slot", frame: (331, 204)) {}
                }
            }

            Column (id: "bundle_strip_slot", frame: (724, 48)) {}

            Row (style: TOOLBAR_STYLE, frame: (724, 48)) {
                Row (gap: 8, align: AlignItems::Center) {
                    Button (style: DOCK_BTN_NEUTRAL, frame: (136, 30), "Telemetry (Disk)") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::DefaultFromDisk))
                    Button (style: DOCK_BTN_PRIMARY, frame: (136, 30), "Swap: Track HUD") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::TrackHudVariant))
                    Button (style: DOCK_BTN_NEUTRAL, frame: (96, 30), "EN / ZH") on Tap(toggle_locale::callback())
                    Button (style: DOCK_BTN_NEUTRAL, frame: (108, 30), "Dark / Light") on Tap(toggle_theme::callback())
                }
                Button (style: DOCK_BTN_SUBTLE, frame: (116, 30), "Test Denylist") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::TestDenylistGuard))
            }
        }
    }
}

fn panel_source_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mirvm_hot_reload/panel.rs")
}

fn setup_demo<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
) -> (Entity, ModuleId, StudioStatusHandle) {
    showcase_theme::install(app);

    let source_path = panel_source_path();
    let t0 = Instant::now();
    let compiled = mirc::compile_file(&source_path, &compile_options_for(BundleTheme::Telemetry))
        .expect("compile mirvm_hot_reload/panel.rs");
    let compile_us = t0.elapsed().as_micros() as u64;
    let mirx_len = compiled.mirx_bytes.len();

    let vm_module_id = app
        .load_mirx(Rc::from(compiled.mirx_bytes))
        .expect("load compiled .mirx module");

    let status = app
        .add_model(StudioStatus::new(mirx_len, compile_us))
        .finish();
    let aot_telemetry = app.add_model(panel::Telemetry::new()).finish();

    let mut reloader = HotReloader::new();
    reloader.watch_source(vm_module_id, &source_path, |path| {
        mirc::compile_file(path, &compile_options_for(BundleTheme::Telemetry))
            .map(|out| out.mirx_bytes)
            .map_err(|err| err.to_string())
    });
    let status_for_plugin = status.clone();
    app.add_plugin(HotReloadPlugin::new(reloader).on_outcome(move |outcome| {
        status_for_plugin.record_outcome(outcome);
    }));

    let root = app.spawn_root().id();
    app.compose(root, register_studio_fonts());
    app.compose(
        root,
        studio_shell(status.clone(), aot_telemetry, vm_module_id),
    );
    app.mount_mirx_into_id("vm_mount_slot", vm_module_id, "panel", &[])
        .expect("mount mirvm panel");
    app.mount_mirx_into_id("bundle_strip_slot", vm_module_id, "bundle_strip", &[])
        .expect("mount mirvm bundle strip");
    (root, vm_module_id, status)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out_path = args
            .get(pos + 1)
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
        setup_demo(setup.app).0
    });
}

#[cfg(feature = "snapshot")]
fn render_snapshot(out_path: &Path, track_variant: bool, light_theme: bool) {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    app.with_default_widgets();
    app.with_default_systems();
    let (_root, vm_module_id, status) = setup_demo(&mut app);
    if light_theme {
        app.set_theme(showcase_theme::LIGHT_ID)
            .expect("switch to showcase-light");
    }
    app.step();
    app.step();
    if track_variant {
        let t0 = Instant::now();
        let compiled = mirc::compile_str(
            TRACK_HUD_VARIANT_SRC,
            &compile_options_for(BundleTheme::TrackHud),
        )
        .expect("compile track variant");
        let rev_fn = compiled.summary.models[0]
            .methods
            .iter()
            .find(|m| m.name == "rev")
            .unwrap()
            .fn_idx;
        let mirx_len = compiled.mirx_bytes.len();
        app.reload_mirx(vm_module_id, Rc::from(compiled.mirx_bytes))
            .expect("reload track variant");
        let elapsed_us = t0.elapsed().as_micros() as u64;
        let _ = app.call_mirx(
            vm_module_id,
            mirvm::runtime::FnId(rev_fn),
            &[mirvm::val::Val::i32(600)],
        );
        let _ = app.call_mirx(
            vm_module_id,
            mirvm::runtime::FnId(rev_fn),
            &[mirvm::val::Val::i32(600)],
        );
        status.record_outcome(&HotReloadOutcome {
            module_id: vm_module_id,
            elapsed_us,
            mirx_len,
            error: None,
        });
        app.step();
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
