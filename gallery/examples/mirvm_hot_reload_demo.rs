//! Side-by-side AOT vs `mirvm` dual-mode & live hot-reload demo.
//!
//! Run interactively:
//!   `cargo run -p gallery --example mirvm_hot_reload_demo`
//!
//! Render a headless PNG snapshot:
//!   `cargo run -p gallery --no-default-features --features snapshot --example mirvm_hot_reload_demo -- --snapshot .local/screenshots/mirvm_hot_reload_demo.png`

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use mirc::{BundleAssetSource, CompileOptions};
use mirui::core::i18n::{I18n, Locale};
use mirui::prelude::*;
use mirui::render::path::Path as VectorPath;
use mirui::render::raster::FillRule;
use mirui::render::scene::{Paint, SceneOp};
use mirui::types::Transform;
use mirui::ui::widgets::{Button, Text};
use mirvm::hot_reload::{HotReloadOutcome, HotReloadPlugin, HotReloadQueue, HotReloader};
use mirvm::runtime::{MirvmAppExt, ModuleId};

#[path = "mirvm_hot_reload/panel.rs"]
mod panel;

use panel::panel as aot_panel;

const VIEWPORT: (u16, u16) = (660, 412);
const EMBEDDED_DEFAULT_FONT_MIRX: &[u8] =
    include_bytes!("../../src/render/font/assets/default.mirx");

const ROOT_STYLE: StylePreset = style! {
    padding: 16,
    gap: 12,
    bg_color: ColorToken::Surface,
};

const PANE_FRAME: StylePreset = style! {
    padding: 10,
    gap: 8,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
};

const TOOLBAR_STYLE: StylePreset = style! {
    padding: 8,
    gap: 8,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
};

const TRACK_HUD_VARIANT_SRC: &str = r#"
    const PANEL_CARD: StylePreset = style! {
        padding: 12,
        gap: 8,
        bg_color: ColorToken::Surface,
        border: (ColorToken::Primary, 2),
    };

    const GAUGE_TRACK: StylePreset = style! {
        padding: 4,
        bg_color: ColorToken::SurfaceVariant,
        border: (ColorToken::Primary, 1),
    };

    const BUNDLE_STRIP: StylePreset = style! {
        padding: 8,
        gap: 14,
        bg_color: ColorToken::Surface,
        border: (ColorToken::Primary, 1),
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
            Self { rpm: 1200, mode: DriveMode::Eco }
        }
        pub fn rev(&mut self, delta: i32) {
            let bonus = match self.mode {
                DriveMode::Eco => 0,
                DriveMode::Sport => 250,
                DriveMode::Boost => 500,
            };
            self.rpm = (self.rpm + delta + bonus).clamp(0, 9999);
        }
        pub fn cycle_mode(&mut self) {
            self.mode = match self.mode {
                DriveMode::Eco => DriveMode::Sport,
                DriveMode::Sport => DriveMode::Boost,
                DriveMode::Boost => DriveMode::Eco,
            };
        }
        pub fn reset(&mut self) {
            self.rpm = 1200;
            self.mode = DriveMode::Eco;
        }
    }

    #[compose(export)]
    pub fn panel(state: model!(Telemetry)) -> Entity {
        ui! {
            Column (style: PANEL_CARD, frame: (292, 182)) {
                Row (gap: 8) {
                    Image (src: "emblem_img", frame: (18, 18))
                    Text (font: FontToken::dynamic("hud_mono"), t!("hud.banner"))
                }
                Text (
                    capacity: 32,
                    ${ format_args!("TRACK {:04} RPM", state.rpm()) }
                )
                Text (
                    capacity: 32,
                    ${ match state.mode() {
                        DriveMode::Eco => "MAP   CRUISE",
                        DriveMode::Sport => "MAP   ATTACK",
                        DriveMode::Boost => "MAP   OVERDRIVE",
                    }}
                )
                Column (style: GAUGE_TRACK, width: @(width) { width - Fixed::from_int(24) }, height: 22) {
                    Row (gap: 3) {
                        walk 0..8 with _bar {
                            Column (frame: (14, 12), bg_color: ColorToken::Success) {}
                        }
                    }
                }
                Row (gap: 6) {
                    Button (capacity: 12, "+400") on Tap {
                        state.rev(400);
                    }
                    Button (capacity: 12, "MAP") on Tap {
                        state.cycle_mode();
                    }
                    Button (capacity: 12, "ZERO") on Tap {
                        state.reset();
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn bundle_strip() -> Entity {
        ui! {
            Row (style: BUNDLE_STRIP, frame: (628, 42)) {
                Row (gap: 6) {
                    Image (src: "emblem_img", frame: (20, 20))
                    Text ("IMAGE 16x16")
                }
                Row (gap: 6) {
                    Image (src: "bolt_vec", frame: (20, 20), color: ColorToken::Success)
                    Text ("VECTOR 24vb")
                }
                Row (gap: 6) {
                    Text (font: FontToken::dynamic("hud_mono"), "FONT hud_mono")
                }
                Row (gap: 6) {
                    Text (t!("bundle.tag"))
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
    let reader = mirx::Reader::open(EMBEDDED_DEFAULT_FONT_MIRX).expect("open embedded font mirx");
    let font_chunk = reader
        .chunks()
        .find(|c| c.chunk_type() == mirx::ChunkType::FONT)
        .expect("embedded font chunk");
    mirx::font::Font::decode(font_chunk.payload()).expect("decode MIRX font")
}

fn build_emblem_rgba(theme: BundleTheme) -> Vec<u8> {
    let mut pixels = vec![0u8; 16 * 16 * 4];
    for y in 0..16u32 {
        for x in 0..16u32 {
            let idx = ((y * 16 + x) * 4) as usize;
            let border = x == 0 || y == 0 || x == 15 || y == 15;
            let diag = (x + y) % 4 == 0;
            let checker = ((x / 4) + (y / 4)) % 2 == 0;
            let (r, g, b, a) = match theme {
                BundleTheme::Telemetry => {
                    if border {
                        (96, 210, 255, 255)
                    } else if diag {
                        (56, 172, 232, 255)
                    } else {
                        (22, 48, 72, 255)
                    }
                }
                BundleTheme::TrackHud => {
                    if border {
                        (255, 196, 64, 255)
                    } else if checker {
                        (230, 82, 46, 255)
                    } else {
                        (44, 26, 22, 255)
                    }
                }
            };
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = a;
        }
    }
    pixels
}

fn build_vector_scene(theme: BundleTheme) -> mirx::scene::Scene {
    let mut path = VectorPath::new();
    match theme {
        BundleTheme::Telemetry => {
            // Crisp 24x24 lightning bolt
            path.move_to(Point::new(Fixed::from_int(13), Fixed::from_int(2)))
                .line_to(Point::new(Fixed::from_int(5), Fixed::from_int(13)))
                .line_to(Point::new(Fixed::from_int(11), Fixed::from_int(13)))
                .line_to(Point::new(Fixed::from_int(10), Fixed::from_int(22)))
                .line_to(Point::new(Fixed::from_int(19), Fixed::from_int(10)))
                .line_to(Point::new(Fixed::from_int(13), Fixed::from_int(10)))
                .close();
        }
        BundleTheme::TrackHud => {
            // Crisp 24x24 diamond chevron
            path.move_to(Point::new(Fixed::from_int(12), Fixed::from_int(2)))
                .line_to(Point::new(Fixed::from_int(22), Fixed::from_int(12)))
                .line_to(Point::new(Fixed::from_int(12), Fixed::from_int(22)))
                .line_to(Point::new(Fixed::from_int(2), Fixed::from_int(12)))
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
    let i18n_overlay = match theme {
        BundleTheme::Telemetry => vec![
            (
                String::from("en-US"),
                String::from("hud.banner"),
                String::from("TELEMETRY UNIT"),
            ),
            (
                String::from("zh-CN"),
                String::from("hud.banner"),
                String::from("TELEMETRY [CN]"),
            ),
            (
                String::from("en-US"),
                String::from("bundle.tag"),
                String::from("I18N: TELEMETRY PACK"),
            ),
            (
                String::from("zh-CN"),
                String::from("bundle.tag"),
                String::from("I18N: CN TELEMETRY"),
            ),
        ],
        BundleTheme::TrackHud => vec![
            (
                String::from("en-US"),
                String::from("hud.banner"),
                String::from("TRACK ATTACK"),
            ),
            (
                String::from("zh-CN"),
                String::from("hud.banner"),
                String::from("TRACK [CN]"),
            ),
            (
                String::from("en-US"),
                String::from("bundle.tag"),
                String::from("I18N: TRACK PACK"),
            ),
            (
                String::from("zh-CN"),
                String::from("bundle.tag"),
                String::from("I18N: CN TRACK"),
            ),
        ],
    };

    CompileOptions {
        module_name: Some(String::from("telemetry_panel")),
        i18n_overlay,
        bundle_assets: vec![
            BundleAssetSource::Font {
                name: String::from("hud_mono"),
                size_hint: 8,
                font: decode_bundled_font(),
            },
            BundleAssetSource::ImageRgba {
                name: String::from("emblem_img"),
                width: 16,
                height: 16,
                pixels: build_emblem_rgba(theme),
            },
            BundleAssetSource::Vector {
                name: String::from("bolt_vec"),
                scene: build_vector_scene(theme),
            },
        ],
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
            message: String::from(
                "Ready - edit gallery/examples/mirvm_hot_reload/panel.rs or click Hot-Swap",
            ),
        }
    }

    fn record_outcome(&mut self, outcome: &HotReloadOutcome) {
        self.last_us = outcome.elapsed_us as u32;
        if let Some(err) = &outcome.error {
            self.has_error = true;
            self.message = err.clone();
        } else {
            self.reloads = self.reloads.saturating_add(1);
            if outcome.mirx_len > 0 {
                self.mirx_bytes = outcome.mirx_len as u32;
            }
            self.has_error = false;
            self.message = format!(
                "Hot-reloaded #{} atomically in {} us (state preserved)",
                self.reloads, self.last_us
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

#[compose]
fn studio_shell(
    status: model!(StudioStatus),
    aot_telemetry: model!(panel::Telemetry),
    vm_module_id: ModuleId,
) -> Entity {
    ui! {
        Column (style: ROOT_STYLE, frame: (660, 412)) {
            Column (gap: 2) {
                Text ("mirui - mirvm Dual-Mode & Co-Packaged Asset Studio")
                Text (
                    capacity: 112,
                    text_color: ${ if status.has_error() { ColorToken::Error } else { ColorToken::OnSurfaceVariant } },
                    ${ format_args!("mirx (MODULE+IMG+VEC+FNT+I18N): {} B  |  reloads: {}  |  last: {} us", status.mirx_bytes(), status.reloads(), status.last_us()) }
                )
                Text (
                    text_color: ${ if status.has_error() { ColorToken::Error } else { ColorToken::Success } },
                    ${ status.message() }
                )
            }
            Row (gap: 12) {
                Column (style: PANE_FRAME) {
                    Text ("AOT (rustc + mirui-macros)")
                    aot_panel(aot_telemetry)
                }
                Column (style: PANE_FRAME) {
                    Text ("mirvm (mirc -> .mirx bytecode)")
                    Column (id: "vm_mount_slot", frame: (292, 182)) {}
                }
            }
            Column (id: "bundle_strip_slot", frame: (628, 42)) {}
            Row (style: TOOLBAR_STYLE) {
                Button ("Hot-Swap: Telemetry") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::DefaultFromDisk))
                Button ("Hot-Swap: Track HUD") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::TrackHudVariant))
                Button ("Locale: EN/ZH") on Tap(toggle_locale::callback())
                Button ("Test Denylist") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::TestDenylistGuard))
            }
        }
    }
}

fn panel_source_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mirvm_hot_reload/panel.rs")
}

fn setup_demo<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> Entity {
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
    app.compose(root, studio_shell(status, aot_telemetry, vm_module_id));
    app.mount_mirx_into_id("vm_mount_slot", vm_module_id, "panel", &[])
        .expect("mount mirvm panel");
    app.mount_mirx_into_id("bundle_strip_slot", vm_module_id, "bundle_strip", &[])
        .expect("mount mirvm bundle strip");
    root
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--snapshot") {
        let out_path = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".local/screenshots/mirvm_hot_reload_demo.png"));
        render_snapshot(&out_path);
        return;
    }

    gallery::run(
        "mirui — mirvm Hot-Reload Studio",
        VIEWPORT.0,
        VIEWPORT.1,
        |setup| setup_demo(setup.app),
    );
}

#[cfg(feature = "snapshot")]
fn render_snapshot(out_path: &Path) {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    app.with_default_widgets();
    app.with_default_systems();
    setup_demo(&mut app);
    app.step();
    app.step();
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
fn render_snapshot(_out_path: &Path) {
    eprintln!("--snapshot requires `--no-default-features --features snapshot`");
}
