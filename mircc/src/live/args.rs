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

/// Standalone `mirui-live` CLI parser (thin wrapper sharing [`LiveArgs`] with `mircc live`).
#[derive(Debug, Parser)]
#[command(
    name = "mirui-live",
    version,
    about = "Live-Link terminal CLI for inspecting, hot-reloading, and automating mirui devices",
    styles = STYLES,
    after_help = "\
Examples:
  mirui-live devices
  mirui-live info --json
  mirui-live mrapi -o .mirui-api --stub
  mirui-live upload panel.rs --dark
  mirui-live watch ./my_app
  mirui-live logs --grep '\\[PERF\\]' --duration 4
  mirui-live input tap 120 120"
)]
pub(crate) struct StandaloneLiveCli {
    #[command(flatten)]
    pub(crate) live: LiveArgs,
}

/// Shared connection flags and subcommand tree used by both `mircc live` and `mirui-live`.
#[derive(Debug, Args)]
pub struct LiveArgs {
    /// Transport URI (`auto`, `serial:///dev/...`, `tcp://host:port`, or raw serial path)
    #[arg(long, global = true, value_name = "URI", help_heading = "Connection")]
    pub port: Option<String>,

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
    /// Scan available Serial ports and local Studio Bridge endpoints
    Devices,

    /// Handshake (`Hello`/`Welcome`) and print device display, caps, heap, and active `.mirx` digest
    Info,

    /// Query installed native namespaces and callable IDs (`QueryCaps`)
    Caps,

    /// Pull exported extension `.mrapi` descriptions from the device (`QueryApiDesc`)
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

    /// Capture live hardware ECS layout tree (`QueryLayout`)
    Layout,

    /// Inspect or mutate mirrored device models (`QueryModels` / `SetModelField`)
    State(StateArgs),

    /// Compile (if source/manifest) and upload a `.mirx` module using differential transfer
    Upload(UploadArgs),

    /// Watch source files, incrementally compile, and hot-reload via differential `.mirx`
    Watch(WatchArgs),

    /// Pin the currently active module (no arg) or upload and pin `<INPUT>` to device storage
    Pin(PinArgs),

    /// Clear standalone pinned module from device storage
    Unpin,

    /// Switch active `#[preview]` entry on the device (`SelectPreview`)
    Preview {
        /// Zero-based preview index
        index: u16,
    },

    /// Stream live device logs and optional telemetry frames
    Logs(LogsArgs),

    /// Inject pointer tap or interpolated drag gestures in logical viewport coordinates
    Input {
        #[command(subcommand)]
        action: InputAction,
    },

    /// Switch device power level (`active`, `dimmed`, `ambient`, `standby`, `deep-sleep`)
    Power {
        #[arg(value_enum)]
        level: CliPowerLevel,
    },

    /// Switch device dark/light theme or override semantic color tokens
    Theme(ThemeArgs),

    /// Switch device locale tag (e.g. `en-US`, `zh-CN`)
    Locale {
        /// BCP-47 locale tag
        tag: String,
    },

    /// Toggle on-device 2D X-Ray layout overlay (`SetXray`)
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

    /// Pause/resume device animation clock or adjust playback time scale (`SetPlayback`)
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
    /// Mutate a mirrored model field (`<slot>.<field_idx> <value>`)
    Set {
        /// Target field address formatted as `<slot>.<field_idx>`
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
