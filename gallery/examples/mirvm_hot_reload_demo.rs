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

use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};
use mirvm::hot_reload::{HotReloadOutcome, HotReloadPlugin, HotReloadQueue, HotReloader};
use mirvm::runtime::{MirvmAppExt, ModuleId};

#[path = "mirvm_hot_reload/panel.rs"]
mod panel;

use panel::panel as aot_panel;

const VIEWPORT: (u16, u16) = (660, 336);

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
            Column (style: PANEL_CARD, frame: (292, 160)) {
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
"#;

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
        SwapAction::DefaultFromDisk => mirc::compile_file(&source_path, &Default::default())
            .map(|out| out.mirx_bytes)
            .map_err(|err| err.to_string()),
        SwapAction::TrackHudVariant => {
            mirc::compile_str(TRACK_HUD_VARIANT_SRC, &Default::default())
                .map(|out| out.mirx_bytes)
                .map_err(|err| err.to_string())
        }
        SwapAction::TestDenylistGuard => {
            mirc::compile_str("pub fn forbidden() { unsafe { } }", &Default::default())
                .map(|out| out.mirx_bytes)
                .map_err(|err| err.to_string())
        }
    });
}

#[compose]
fn studio_shell(
    status: model!(StudioStatus),
    aot_telemetry: model!(panel::Telemetry),
    vm_module_id: ModuleId,
) -> Entity {
    ui! {
        Column (style: ROOT_STYLE, frame: (660, 336)) {
            Column (gap: 2) {
                Text ("mirui - mirvm Dual-Mode & Live Hot-Reload Studio")
                Text (
                    capacity: 96,
                    text_color: ${ if status.has_error() { ColorToken::Error } else { ColorToken::OnSurfaceVariant } },
                    ${ format_args!("mirx: {} B  |  reloads: {}  |  last: {} us", status.mirx_bytes(), status.reloads(), status.last_us()) }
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
                    Column (id: "vm_mount_slot", frame: (292, 160)) {}
                }
            }
            Row (style: TOOLBAR_STYLE) {
                Button ("Hot-Swap: Telemetry") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::DefaultFromDisk))
                Button ("Hot-Swap: Track HUD") on Tap(trigger_hot_swap::callback(vm_module_id, SwapAction::TrackHudVariant))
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
    let compiled = mirc::compile_file(&source_path, &Default::default())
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
        mirc::compile_file(path, &Default::default())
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
