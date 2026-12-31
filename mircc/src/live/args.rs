//! Shared clap CLI argument definitions powering both `mircc live` and the
//! standalone `mirui-live` executable.

use std::path::PathBuf;

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};

const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .valid(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD))
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD));

pub const LIVE_AFTER_HELP: &str = "\
Command Groups:
  Discovery & Device:         devices, info, caps, mrapi
  Diagnostics & Profiling:    diag, perf, trace, screenshot, logs, crash
  Inspection & State:         layout, node, state, xray
  Module & Hot-Reload (MRVM): upload, watch, pin, unpin, preview
  Input & Simulation:         input, theme, locale, power, playback

Examples (omit `-s` when only one device is connected; `-s` and `--device` are aliases):
  mirui-live devices --probe
  mirui-live info
  mirui-live -s MIRUI_LIVE info --json
  mirui-live diag -o ./report --trace-secs 2
  mirui-live screenshot -o screen.png
  mirui-live perf
  mirui-live trace -o frame.json --duration 2
  mirui-live logs --history --duration 0
  mirui-live upload panel.rs --dark";

pub const MIRCC_LIVE_AFTER_HELP: &str = "\
Command Groups:
  Discovery & Device:         devices, info, caps, mrapi
  Diagnostics & Profiling:    diag, perf, trace, screenshot, logs, crash
  Inspection & State:         layout, node, state, xray
  Module & Hot-Reload (MRVM): upload, watch, pin, unpin, preview
  Input & Simulation:         input, theme, locale, power, playback

Examples (omit `-s` when only one device is connected; `-s` and `--device` are aliases):
  mircc live devices --probe
  mircc live info
  mircc live -s MIRUI_LIVE info --json
  mircc live --device /dev/cu.usbmodemMIRUI_LIVE logs --history
  mircc live diag -o ./report --trace-secs 2
  mircc live screenshot -o screen.png
  mircc live perf
  mircc live trace -o frame.json --duration 2
  mircc live upload panel.rs --dark";

/// Standalone `mirui-live` CLI parser (thin wrapper sharing [`LiveArgs`] with `mircc live`).
#[derive(Debug, Parser)]
#[command(
    name = "mirui-live",
    version,
    about = "Live-Link terminal CLI for inspecting, diagnosing, and hot-reloading mirui devices (AOT & MRVM)",
    styles = STYLES,
    after_help = LIVE_AFTER_HELP
)]
pub(crate) struct StandaloneLiveCli {
    #[command(flatten)]
    pub(crate) live: LiveArgs,
}

/// Shared connection flags and subcommand tree used by both `mircc live` and `mirui-live`.
#[derive(Debug, Args)]
pub struct LiveArgs {
    /// Target device (`auto`, `serial://...`, `tcp://...`, `ws://...`, device name, or serial suffix)
    #[arg(
        short = 's',
        long = "device",
        global = true,
        env = "MIRUI_LIVE_DEVICE",
        value_name = "SELECTOR",
        help_heading = "Connection"
    )]
    pub device: Option<String>,

    /// Multiplex through a running local Studio Bridge WebSocket (e.g. `ws://127.0.0.1:4174`)
    #[arg(
        long,
        global = true,
        value_name = "WS_URL",
        help_heading = "Connection"
    )]
    pub bridge: Option<String>,

    /// Protocol timeout in milliseconds
    #[arg(
        long,
        global = true,
        value_name = "MS",
        default_value_t = 4000,
        help_heading = "Connection"
    )]
    pub timeout_ms: u64,

    /// Emit machine-readable JSON (or NDJSON for streaming commands)
    #[arg(long, global = true, help_heading = "Output")]
    pub json: bool,

    #[command(subcommand)]
    pub command: LiveCommand,
}

/// Live-Link subcommands supported identically by `mircc live` and `mirui-live`.
#[derive(Debug, Subcommand)]
pub enum LiveCommand {
    // ── Discovery & Device ──────────────────────────────────────────────────
    /// [Discovery] Scan serial ports and Studio Bridges (use `--probe` for ADB-style device info)
    #[command(display_order = 10)]
    Devices(DevicesArgs),

    /// [Discovery] Handshake (`Hello`/`Welcome`) and print mode, firmware, display, caps, and heap
    #[command(display_order = 11)]
    Info,

    /// [Discovery] Query installed native namespaces and callable IDs (`QueryCaps`)
    #[command(display_order = 12)]
    Caps,

    /// [Discovery] Pull exported extension `.mrapi` descriptions from the device (`QueryApiDesc`)
    #[command(display_order = 13)]
    Mrapi {
        /// Output directory for `.mrapi` (and optional `.d.rs` stub) files
        #[arg(short = 'o', long = "out", value_name = "DIR", value_hint = ValueHint::DirPath)]
        out: Option<PathBuf>,

        /// Also generate Rust `.d.rs` IDE reference stubs next to each `.mrapi`
        #[arg(long)]
        stub: bool,

        /// Restrict export to a single extension namespace
        #[arg(long, value_name = "NS")]
        namespace: Option<String>,
    },

    // ── Diagnostics & Profiling ─────────────────────────────────────────────
    /// [Diagnostics] Collect a one-shot diagnostic bundle (info, perf, layout, logs, screenshot, crash)
    #[command(display_order = 20)]
    Diag(DiagArgs),

    /// [Diagnostics] Query live frame timings, rolling `FrameStats`, ECS counts, and cache hit rates
    #[command(display_order = 21)]
    Perf(PerfArgs),

    /// [Diagnostics] Capture bounded Perfetto / Chrome-trace NDJSON spans from the device
    #[command(display_order = 22)]
    Trace(TraceArgs),

    /// [Diagnostics] Read back the live hardware framebuffer and write PNG (`--mask-corners` opt-in)
    #[command(display_order = 23)]
    Screenshot(ScreenshotArgs),

    /// [Diagnostics] Replay pre-connect boot log history and stream live logs / telemetry
    #[command(display_order = 24)]
    Logs(LogsArgs),

    /// [Diagnostics] Fetch or clear the persisted panic / crash report (`QueryCrash` / `ClearCrash`)
    #[command(display_order = 25)]
    Crash(CrashArgs),

    // ── Inspection & State ──────────────────────────────────────────────────
    /// [Inspection] Capture live hardware ECS layout tree (`QueryLayout`)
    #[command(display_order = 30)]
    Layout,

    /// [Inspection] Inspect style, text, scroll, and flags for one ECS entity (`QueryNode`)
    #[command(display_order = 31)]
    Node {
        /// Entity ID reported by `layout`
        entity_id: u32,
    },

    /// [Inspection] Inspect or mutate mirrored device models (MRVM or AOT `#[model(inspect)]`)
    #[command(display_order = 32)]
    State(StateArgs),

    /// [Inspection] Toggle on-device 2D X-Ray layout overlay (`SetXray`)
    #[command(display_order = 33)]
    Xray {
        /// Enable (`on`) or disable (`off`) X-Ray overlay
        #[arg(value_enum)]
        mode: OnOff,

        /// Show all layout boxes (defaults to true when enabling)
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        all: bool,

        /// Show padding overlays (defaults to true when enabling)
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        padding: bool,
    },

    // ── Module & Hot-Reload (MRVM) ──────────────────────────────────────────
    /// [MRVM] Compile (if source/manifest) and upload a `.mirx` module using differential transfer
    #[command(display_order = 40)]
    Upload(UploadArgs),

    /// [MRVM] Watch source files, incrementally compile, and hot-reload via differential `.mirx`
    #[command(display_order = 41)]
    Watch(WatchArgs),

    /// [MRVM] Pin the currently active module (no arg) or upload and pin `<INPUT>` to device storage
    #[command(display_order = 42)]
    Pin(PinArgs),

    /// [MRVM] Clear standalone pinned module from device storage
    #[command(display_order = 43)]
    Unpin,

    /// [MRVM] Switch active `#[preview]` entry on the device (`SelectPreview`)
    #[command(display_order = 44)]
    Preview {
        /// Zero-based preview index
        index: u16,
    },

    // ── Input & Simulation ──────────────────────────────────────────────────
    /// [Input] Inject pointer tap or interpolated drag gestures in logical viewport coordinates
    #[command(display_order = 50)]
    Input {
        #[command(subcommand)]
        action: InputAction,
    },

    /// [Input] Switch device dark/light theme or override semantic color tokens
    #[command(display_order = 51)]
    Theme(ThemeArgs),

    /// [Input] Switch device locale tag (e.g. `en-US`, `zh-CN`)
    #[command(display_order = 52)]
    Locale {
        /// BCP-47 locale tag
        tag: String,
    },

    /// [Input] Switch device power level (`active`, `dimmed`, `ambient`, `standby`, `deep-sleep`)
    #[command(display_order = 53)]
    Power {
        #[arg(value_enum)]
        level: CliPowerLevel,
    },

    /// [Input] Pause/resume device animation clock or adjust playback time scale (`SetPlayback`)
    #[command(display_order = 54)]
    Playback {
        /// Pause animation clock
        #[arg(long, conflicts_with = "resume")]
        pause: bool,

        /// Resume animation clock
        #[arg(long, conflicts_with = "pause")]
        resume: bool,

        /// Playback time multiplier (`0.0..=4.0`)
        #[arg(long, default_value_t = 1.0)]
        scale: f32,
    },
}

#[derive(Debug, Default, Args)]
pub struct DevicesArgs {
    /// Perform a fast non-destructive `Hello` handshake on serial endpoints to show mode, display, and FW
    #[arg(short = 'l', long = "probe")]
    pub probe: bool,

    /// Include filtered virtual/Bluetooth serial ports
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct PerfArgs {
    /// Reset rolling `FrameStats` after returning the current snapshot
    #[arg(long)]
    pub reset: bool,
}

#[derive(Debug, Args)]
pub struct TraceArgs {
    /// Output Perfetto / Chrome-trace `.json` file (omit to write to stdout)
    #[arg(short = 'o', long = "out", value_name = "FILE.json", value_hint = ValueHint::FilePath)]
    pub out: Option<PathBuf>,

    /// Capture duration in seconds before stopping and streaming trace pages
    #[arg(long, value_name = "SEC", default_value_t = 2.0)]
    pub duration: f64,

    /// Maximum trace buffer budget in bytes on the device
    #[arg(long, value_name = "BYTES", default_value_t = 32768)]
    pub budget: u32,

    /// Record thread CPU time alongside wall-clock spans when supported
    #[arg(long = "cpu-time")]
    pub cpu_time: bool,
}

#[derive(Debug, Args)]
pub struct ScreenshotArgs {
    /// Output PNG file path
    #[arg(short = 'o', long = "out", value_name = "FILE.png", value_hint = ValueHint::FilePath)]
    pub out: PathBuf,

    /// Transfer uncompressed raw pixels instead of pixel-width RLE
    #[arg(long)]
    pub raw: bool,

    /// Apply physical glass corner/bezel alpha mask (`screen_radius` / `screen_insets`; default OFF)
    #[arg(long = "mask-corners")]
    pub mask_corners: bool,
}

#[derive(Debug, Default, Args)]
pub struct CrashArgs {
    /// Clear the persisted crash report after reading (or unconditionally if empty)
    #[arg(long)]
    pub clear: bool,
}

#[derive(Debug, Args)]
pub struct DiagArgs {
    /// Output directory for the collected diagnostic bundle
    #[arg(short = 'o', long = "out", value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub out: PathBuf,

    /// Optionally capture a Perfetto trace for `SEC` seconds and save `trace.json`
    #[arg(long = "trace-secs", value_name = "SEC")]
    pub trace_secs: Option<f64>,

    /// Maximum trace buffer budget in bytes when `--trace-secs` is set
    #[arg(long = "trace-budget", value_name = "BYTES", default_value_t = 32768)]
    pub trace_budget: u32,

    /// Skip framebuffer screenshot capture (`screen.png`)
    #[arg(long = "no-screenshot")]
    pub no_screenshot: bool,

    /// Apply physical glass corner/bezel alpha mask to `screen.png` (default OFF)
    #[arg(long = "mask-corners")]
    pub mask_corners: bool,

    /// Skip crash report collection (`crash.txt`)
    #[arg(long = "no-crash")]
    pub no_crash: bool,
}

#[derive(Debug, Args)]
pub struct StateArgs {
    /// Stream continuous model field updates after the initial snapshot
    #[arg(long)]
    pub watch: bool,

    /// Optional duration limit in seconds when `--watch` is active
    #[arg(long, value_name = "SEC")]
    pub duration: Option<f64>,

    #[command(subcommand)]
    pub action: Option<StateAction>,
}

#[derive(Debug, Subcommand)]
pub enum StateAction {
    /// Mutate a mirrored model field (`<slot>.<field_idx>` or `<Model>.<field>` `<value>`)
    Set {
        /// Target field address formatted as `<slot>.<field_idx>` or `<Model>.<field>`
        target: String,

        /// Scalar value to write
        value: String,

        /// Optional explicit scalar type (`bool`, `i32`, `u8`, `fixed`, `str`)
        #[arg(long, default_value = "")]
        kind: String,
    },
}

#[derive(Debug, Args)]
pub struct UploadArgs {
    /// `.mirx` bundle, `.rs` source file, `mirvm.toml` manifest, or project directory
    #[arg(value_name = "INPUT", value_hint = ValueHint::AnyPath)]
    pub input: PathBuf,

    /// Initial `#[preview]` index
    #[arg(long, default_value_t = 0)]
    pub preview: u16,

    /// Theme name passed in `ModuleCommit`
    #[arg(long, default_value = "")]
    pub theme: String,

    /// Activate dark theme (default unless `--light` is passed)
    #[arg(long, conflicts_with = "light")]
    pub dark: bool,

    /// Activate light theme
    #[arg(long, conflicts_with = "dark")]
    pub light: bool,

    /// Pin the uploaded module to persistent standalone storage after activation
    #[arg(long)]
    pub pin: bool,

    /// Force a full `ModuleBegin` upload instead of differential transfer
    #[arg(long)]
    pub full: bool,

    /// Extra local `.mrapi` extension file (may be repeated; auto-discovered device `.mrapi` is also loaded)
    #[arg(long = "api", value_name = "FILE.mrapi", value_hint = ValueHint::FilePath)]
    pub apis: Vec<PathBuf>,

    /// Path to `icu` media transcoder binary (for `mirvm.toml` manifests)
    #[arg(long, value_name = "BIN", value_hint = ValueHint::ExecutablePath)]
    pub icu: Option<PathBuf>,

    /// Override transcoding cache directory (for `mirvm.toml` manifests)
    #[arg(long = "cache-dir", value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub cache_dir: Option<PathBuf>,

    /// Fail on transcoding cache misses instead of invoking `icu`
    #[arg(long)]
    pub offline: bool,
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    /// `.mirx` bundle, `.rs` source file, `mirvm.toml` manifest, or project directory
    #[arg(value_name = "INPUT", value_hint = ValueHint::AnyPath)]
    pub input: PathBuf,

    /// Initial `#[preview]` index
    #[arg(long, default_value_t = 0)]
    pub preview: u16,

    /// Theme name passed in `ModuleCommit`
    #[arg(long, default_value = "")]
    pub theme: String,

    /// Activate dark theme (default unless `--light` is passed)
    #[arg(long, conflicts_with = "light")]
    pub dark: bool,

    /// Activate light theme
    #[arg(long, conflicts_with = "dark")]
    pub light: bool,

    /// Force full `ModuleBegin` uploads instead of differential transfer
    #[arg(long)]
    pub full: bool,

    /// Extra local `.mrapi` extension file (may be repeated)
    #[arg(long = "api", value_name = "FILE.mrapi", value_hint = ValueHint::FilePath)]
    pub apis: Vec<PathBuf>,

    /// Path to `icu` media transcoder binary
    #[arg(long, value_name = "BIN", value_hint = ValueHint::ExecutablePath)]
    pub icu: Option<PathBuf>,

    /// Override transcoding cache directory
    #[arg(long = "cache-dir", value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub cache_dir: Option<PathBuf>,

    /// Fail on transcoding cache misses instead of invoking `icu`
    #[arg(long)]
    pub offline: bool,

    /// Do not print inline device logs while watching
    #[arg(long = "no-logs")]
    pub no_logs: bool,

    /// Optional duration in seconds before exiting cleanly (useful for automation)
    #[arg(long, value_name = "SEC")]
    pub duration: Option<f64>,
}

#[derive(Debug, Args)]
pub struct PinArgs {
    /// Optional `.mirx`, `.rs`, `mirvm.toml`, or project directory to upload before pinning
    #[arg(value_name = "INPUT", value_hint = ValueHint::AnyPath)]
    pub input: Option<PathBuf>,

    /// Initial `#[preview]` index when uploading `<INPUT>`
    #[arg(long, default_value_t = 0)]
    pub preview: u16,

    /// Theme name when uploading `<INPUT>`
    #[arg(long, default_value = "")]
    pub theme: String,

    /// Activate dark theme when uploading `<INPUT>`
    #[arg(long, conflicts_with = "light")]
    pub dark: bool,

    /// Activate light theme when uploading `<INPUT>`
    #[arg(long, conflicts_with = "dark")]
    pub light: bool,

    /// Force full upload when uploading `<INPUT>`
    #[arg(long)]
    pub full: bool,

    /// Extra local `.mrapi` extension file (may be repeated)
    #[arg(long = "api", value_name = "FILE.mrapi", value_hint = ValueHint::FilePath)]
    pub apis: Vec<PathBuf>,

    /// Path to `icu` media transcoder binary (for `mirvm.toml` manifests)
    #[arg(long, value_name = "BIN", value_hint = ValueHint::ExecutablePath)]
    pub icu: Option<PathBuf>,

    /// Override transcoding cache directory (for `mirvm.toml` manifests)
    #[arg(long = "cache-dir", value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub cache_dir: Option<PathBuf>,

    /// Fail on transcoding cache misses instead of invoking `icu`
    #[arg(long)]
    pub offline: bool,
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// Minimum log level (`info`, `warn`, `error`)
    #[arg(long, value_enum, default_value_t = CliLogLevel::Info)]
    pub level: CliLogLevel,

    /// Case-sensitive substring filter on log messages
    #[arg(long, value_name = "PATTERN")]
    pub grep: Option<String>,

    /// Stream duration in seconds (`0` drains currently buffered logs and exits)
    #[arg(long, value_name = "SEC")]
    pub duration: Option<f64>,

    /// Include periodic telemetry frames alongside log lines
    #[arg(long)]
    pub telemetry: bool,

    /// Replay retained pre-connect boot & recent runtime logs before streaming (`QueryLogHistory`)
    #[arg(long)]
    pub history: bool,
}

#[derive(Debug, Subcommand)]
pub enum InputAction {
    /// Tap logical coordinate `(x, y)` (`Down` -> hold -> `Up`)
    Tap {
        x: i16,
        y: i16,
        /// Dwell time between pointer down and up in milliseconds
        #[arg(long = "hold-ms", default_value_t = 40)]
        hold_ms: u64,
    },

    /// Interpolated pointer drag from `(x0, y0)` to `(x1, y1)`
    Drag {
        x0: i16,
        y0: i16,
        x1: i16,
        y1: i16,
        /// Number of intermediate move steps
        #[arg(long, default_value_t = 12)]
        steps: u16,
        /// Total gesture duration in milliseconds
        #[arg(long = "duration-ms", default_value_t = 240)]
        duration_ms: u64,
    },
}

#[derive(Debug, Args)]
pub struct ThemeArgs {
    /// Switch to dark mode
    #[arg(long, conflicts_with = "light")]
    pub dark: bool,

    /// Switch to light mode
    #[arg(long, conflicts_with = "dark")]
    pub light: bool,

    /// Named theme preset (e.g. `studio`)
    #[arg(long, default_value = "")]
    pub name: String,

    /// Override semantic color token (`NAME=#RRGGBB` or `NAME=#RRGGBBAA`); may be repeated
    #[arg(long = "token", value_name = "NAME=#RRGGBB")]
    pub tokens: Vec<String>,

    /// Reset all semantic color token overrides to theme defaults
    #[arg(long)]
    pub reset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliPowerLevel {
    Active,
    Dimmed,
    Ambient,
    Standby,
    DeepSleep,
}

impl CliPowerLevel {
    pub const fn wire_u8(self) -> u8 {
        match self {
            Self::Active => 0,
            Self::Dimmed => 1,
            Self::Ambient => 2,
            Self::Standby => 3,
            Self::DeepSleep => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Dimmed => "dimmed",
            Self::Ambient => "ambient",
            Self::Standby => "standby",
            Self::DeepSleep => "deep-sleep",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliLogLevel {
    Info,
    Warn,
    Error,
}

impl CliLogLevel {
    pub const fn min_u8(self) -> u8 {
        match self {
            Self::Info => 0,
            Self::Warn => 1,
            Self::Error => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

#[cfg(test)]
#[path = "../../tests/unit/live/args.rs"]
mod tests;
