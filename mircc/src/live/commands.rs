//! Shared CLI argument definitions and command execution for both `mircc live`
//! and the standalone `mirui-live` executable.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};
use mirui_live::host::find_serial_ports;
use mirui_live::manifest::{CallSet, DeviceManifest};
use mirui_live::wire::{
    Caps, PointerEventKind, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XRAY_FLAG_SHOW_PADDING,
    XrayState,
};
use serde_json::json;

use crate::preview::watcher::FileWatcher;

use super::build::{
    PrepareOptions, default_cache_root, prepare_bundle, render_mrapi_stub, safe_filename,
    sync_device_mrapi,
};
use super::session::{
    DEFAULT_BRIDGE_WS_URL, LiveSession, LiveStreamEvent, UploadRequest, connect_session,
    probe_bridge,
};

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

/// Output writers injected into command execution so CLI output is 100% testable.
pub struct LiveIo<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// Entrypoint for the standalone `mirui-live` binary.
pub fn run_standalone() -> ExitCode {
    let cli = StandaloneLiveCli::parse();
    run_live_args(cli.live)
}

/// Entrypoint shared by `mircc live <subcmd>` and `mirui-live <subcmd>`.
pub fn run_live_args(args: LiveArgs) -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let mut io_ctx = LiveIo {
        out: &mut stdout,
        err: &mut stderr,
    };
    let timeout = Duration::from_millis(args.timeout_ms.max(200));
    let cache_root = default_cache_root();

    let result = if matches!(args.command, LiveCommand::Devices) {
        run_devices(args.bridge.as_deref(), timeout, args.json, &mut io_ctx)
    } else {
        match connect_session(
            args.port.as_deref(),
            args.bridge.as_deref(),
            timeout,
            Some(cache_root.clone()),
        ) {
            Ok(mut session) => execute_with_session(
                &args.command,
                session.as_mut(),
                &cache_root,
                timeout,
                args.json,
                &mut io_ctx,
            ),
            Err(err) => Err(err),
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io_ctx.err, "error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_devices(
    bridge_override: Option<&str>,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let ports = find_serial_ports();
    let bridge_url = bridge_override.unwrap_or(DEFAULT_BRIDGE_WS_URL);
    let bridge_info = probe_bridge(bridge_url, timeout.min(Duration::from_millis(800)));

    if as_json {
        let port_strings: Vec<String> = ports.iter().map(|p| p.display().to_string()).collect();
        let payload = json!({
            "serial_ports": port_strings,
            "bridge": bridge_info.as_ref().map(|info| json!({
                "url": bridge_url,
                "device_name": info.device_name,
                "viewport": [info.viewport_w, info.viewport_h],
                "scale": f64::from(info.scale_q8) / 256.0,
                "color_format": info.color_format.label(),
                "free_heap": info.free_heap,
            })),
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    if let Some(info) = bridge_info {
        writeln!(
            io_ctx.out,
            "Bridge  {bridge_url}  {} ({}x{}@{}x, {})",
            info.device_name,
            info.viewport_w,
            info.viewport_h,
            f64::from(info.scale_q8) / 256.0,
            info.color_format.label(),
        )
        .map_err(|e| e.to_string())?;
    }
    if ports.is_empty() {
        writeln!(io_ctx.out, "Serial  (no ports found)").map_err(|e| e.to_string())?;
    } else {
        for p in ports {
            writeln!(io_ctx.out, "Serial  {}", p.display()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Execute any connected [`LiveCommand`] against an abstract [`LiveSession`].
pub fn execute_with_session(
    cmd: &LiveCommand,
    session: &mut dyn LiveSession,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    match cmd {
        LiveCommand::Devices => run_devices(None, timeout, as_json, io_ctx),
        LiveCommand::Info => cmd_info(session, as_json, io_ctx),
        LiveCommand::Caps => cmd_caps(session, timeout, as_json, io_ctx),
        LiveCommand::Mrapi {
            out,
            stub,
            namespace,
        } => cmd_mrapi(
            session,
            cache_root,
            out.as_deref(),
            *stub,
            namespace.as_deref(),
            timeout,
            as_json,
            io_ctx,
        ),
        LiveCommand::Layout => cmd_layout(session, timeout, as_json, io_ctx),
        LiveCommand::State(args) => cmd_state(session, args, timeout, as_json, io_ctx),
        LiveCommand::Upload(args) => {
            cmd_upload(session, args, cache_root, timeout, as_json, io_ctx)
        }
        LiveCommand::Watch(args) => cmd_watch(session, args, cache_root, timeout, as_json, io_ctx),
        LiveCommand::Pin(args) => cmd_pin(session, args, cache_root, timeout, as_json, io_ctx),
        LiveCommand::Unpin => cmd_unpin(session, timeout, as_json, io_ctx),
        LiveCommand::Preview { index } => cmd_preview(session, *index, timeout, as_json, io_ctx),
        LiveCommand::Logs(args) => cmd_logs(session, args, as_json, io_ctx),
        LiveCommand::Input { action } => cmd_input(session, action, as_json, io_ctx),
        LiveCommand::Power { level } => cmd_power(session, *level, as_json, io_ctx),
        LiveCommand::Theme(args) => cmd_theme(session, args, as_json, io_ctx),
        LiveCommand::Locale { tag } => cmd_locale(session, tag, as_json, io_ctx),
        LiveCommand::Xray { mode, all, padding } => {
            cmd_xray(session, *mode, *all, *padding, as_json, io_ctx)
        }
        LiveCommand::Playback {
            pause,
            resume,
            scale,
        } => cmd_playback(session, *pause, *resume, *scale, as_json, io_ctx),
    }
}

pub(crate) fn caps_names(caps: Caps) -> Vec<&'static str> {
    const FLAGS: &[(Caps, &str)] = &[
        (Caps::HOT_RELOAD, "hot_reload"),
        (Caps::XRAY_OVERLAY, "xray_overlay"),
        (Caps::REMOTE_INPUT, "remote_input"),
        (Caps::COLOR_TOKENS, "color_tokens"),
        (Caps::MODEL_MIRROR, "model_mirror"),
        (Caps::LAYOUT_MIRROR, "layout_mirror"),
        (Caps::PLAYBACK, "playback"),
        (Caps::LOCALE, "locale"),
        (Caps::MULTI_TARGET, "multi_target"),
        (Caps::NATIVE_MANIFEST, "native_manifest"),
        (Caps::PIN_MODULE, "pin_module"),
        (Caps::DELTA_TRANSFER, "delta_transfer"),
    ];
    FLAGS
        .iter()
        .filter(|(flag, _)| caps.contains(*flag))
        .map(|(_, name)| *name)
        .collect()
}

pub(crate) fn parse_hex_color(raw: &str) -> Result<[u8; 4], String> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            Ok([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let a = u8::from_str_radix(&hex[6..8], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            Ok([r, g, b, a])
        }
        _ => Err(format!(
            "expected `#RRGGBB` or `#RRGGBBAA` color, got `{raw}`"
        )),
    }
}

pub(crate) fn parse_token_override(raw: &str) -> Result<(String, [u8; 4]), String> {
    let Some((name, hex)) = raw.split_once('=') else {
        return Err(format!("expected `<TokenName>=<#RRGGBB>`, got `{raw}`"));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("empty color token name in `{raw}`"));
    }
    Ok((name.to_string(), parse_hex_color(hex)?))
}

pub(crate) fn parse_state_target(raw: &str) -> Result<(u32, u16), String> {
    let Some((slot_str, field_str)) = raw.split_once('.') else {
        return Err(format!("expected `<slot>.<field_idx>`, got `{raw}`"));
    };
    let slot = slot_str
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("invalid slot id `{slot_str}`"))?;
    let field_idx = field_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid field index `{field_str}`"))?;
    Ok((slot, field_idx))
}

fn cmd_info(
    session: &dyn LiveSession,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let info = session.device_info();
    let cap_list = caps_names(info.caps);
    let scale = f64::from(info.scale_q8) / 256.0;
    if as_json {
        let payload = json!({
            "transport": session.transport_label(),
            "device_name": info.device_name,
            "session": info.session,
            "proto_version": info.proto_version,
            "viewport": [info.viewport_w, info.viewport_h],
            "scale_q8": info.scale_q8,
            "scale": scale,
            "color_format": info.color_format.label(),
            "rotation": info.rotation,
            "safe_insets": info.safe_insets,
            "screen_insets": info.screen_insets,
            "screen_radius": info.screen_radius,
            "shell": info.shell.map(|s| json!({
                "kind": s.kind as u8,
                "bezel_insets": s.bezel_insets,
                "housing_radius": s.housing_radius,
                "ring_width": s.ring_width,
                "housing_rgba": s.housing_rgba,
                "accent_rgba": s.accent_rgba,
                "fittings": s.fittings.0,
            })),
            "max_frame": info.max_frame,
            "max_chunk": info.max_chunk,
            "max_module_bytes": info.max_module_bytes,
            "window_size": info.window_size,
            "caps_bits": info.caps.0,
            "caps": cap_list,
            "free_heap": info.free_heap,
            "active_mirx_len": info.active_mirx_len,
            "active_mirx_crc32": format!("0x{:08x}", info.active_mirx_crc32),
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    writeln!(io_ctx.out, "Device      {}", info.device_name).map_err(|e| e.to_string())?;
    writeln!(io_ctx.out, "Transport   {}", session.transport_label()).map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Display     {}x{} @ {:.2}x, {}, rot={}",
        info.viewport_w,
        info.viewport_h,
        scale,
        info.color_format.label(),
        info.rotation
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "SafeArea    safe={:?} screen={:?} radius={}",
        info.safe_insets, info.screen_insets, info.screen_radius
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Link        proto=v{} frame={}B chunk={}B win={} max_mod={}B",
        info.proto_version, info.max_frame, info.max_chunk, info.window_size, info.max_module_bytes
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Heap        {} B ({:.1} KiB)",
        info.free_heap,
        f64::from(info.free_heap) / 1024.0
    )
    .map_err(|e| e.to_string())?;
    if info.active_mirx_len > 0 {
        writeln!(
            io_ctx.out,
            "ActiveMirx  {} B (crc32=0x{:08x})",
            info.active_mirx_len, info.active_mirx_crc32
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "ActiveMirx  (none)").map_err(|e| e.to_string())?;
    }
    writeln!(io_ctx.out, "Caps        {}", cap_list.join(", ")).map_err(|e| e.to_string())?;
    Ok(())
}

fn cmd_caps(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let bytes = session.query_caps(timeout)?;
    let manifest = DeviceManifest::decode(&bytes)
        .ok_or_else(|| "invalid native capability manifest payload".to_string())?;
    if as_json {
        let apis: Vec<_> = manifest
            .apis
            .iter()
            .map(|api| {
                let (call_mode, call_count) = match &api.calls {
                    CallSet::Dense(n) => ("dense", *n as usize),
                    CallSet::Selected(ids) => ("selected", ids.len()),
                };
                json!({
                    "namespace": api.namespace,
                    "version": api.version,
                    "fingerprint": format!("0x{:016x}", api.fingerprint),
                    "has_desc": api.has_desc(),
                    "call_mode": call_mode,
                    "call_count": call_count,
                    "component_count": api.component_ids.len(),
                })
            })
            .collect();
        let payload = json!({
            "projective": manifest.projective,
            "apis": apis,
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    writeln!(
        io_ctx.out,
        "Projective  {}",
        match manifest.projective {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unspecified",
        }
    )
    .map_err(|e| e.to_string())?;
    for api in &manifest.apis {
        let call_count = match &api.calls {
            CallSet::Dense(n) => *n as usize,
            CallSet::Selected(ids) => ids.len(),
        };
        let desc = if api.has_desc() { " [.mrapi]" } else { "" };
        writeln!(
            io_ctx.out,
            "  {:<20} v{:<3} 0x{:016x}  {} calls, {} components{desc}",
            api.namespace,
            api.version,
            api.fingerprint,
            call_count,
            api.component_ids.len()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn parse_duration_secs(sec: Option<f64>) -> Result<Option<Duration>, String> {
    match sec {
        None => Ok(None),
        Some(v) if v.is_finite() && v >= 0.0 => Ok(Some(Duration::from_secs_f64(v))),
        Some(v) => Err(format!(
            "duration must be a non-negative finite number of seconds, got `{v}`"
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn cmd_mrapi(
    session: &mut dyn LiveSession,
    cache_root: &Path,
    out_dir: Option<&Path>,
    emit_stub: bool,
    filter_namespace: Option<&str>,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let pulled = sync_device_mrapi(session, cache_root, filter_namespace, timeout)?;
    let mut records = Vec::new();
    for item in pulled {
        let ns = item.namespace;
        let fp = item.fingerprint;
        let cached_path = item.cache_path;
        let bytes = item.bytes;
        let stem = safe_filename(&ns);
        let written_mrapi = if let Some(dir) = out_dir {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create `{}`: {e}", dir.display()))?;
            let dst = dir.join(format!("{stem}.mrapi"));
            std::fs::write(&dst, &bytes)
                .map_err(|e| format!("failed to write `{}`: {e}", dst.display()))?;
            dst
        } else {
            cached_path
        };
        let stub_path = if emit_stub {
            let stub_src = render_mrapi_stub(&bytes)?;
            let target_dir = out_dir
                .map(Path::to_path_buf)
                .or_else(|| written_mrapi.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."));
            let dst = target_dir.join(format!("{stem}.d.rs"));
            std::fs::write(&dst, stub_src)
                .map_err(|e| format!("failed to write `{}`: {e}", dst.display()))?;
            Some(dst)
        } else {
            None
        };
        records.push((ns, fp, bytes.len(), written_mrapi, stub_path));
    }

    if as_json {
        let items: Vec<_> = records
            .iter()
            .map(|(ns, fp, len, path, stub)| {
                json!({
                    "namespace": ns,
                    "fingerprint": format!("0x{fp:016x}"),
                    "bytes": len,
                    "path": path.display().to_string(),
                    "stub_path": stub.as_ref().map(|p| p.display().to_string()),
                })
            })
            .collect();
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    if records.is_empty() {
        writeln!(
            io_ctx.out,
            "No downloadable extension .mrapi descriptions reported by device."
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }
    for (ns, fp, len, path, stub) in records {
        if let Some(sp) = stub {
            writeln!(
                io_ctx.out,
                "{ns} (0x{fp:016x}, {len} B) -> {} (stub: {})",
                path.display(),
                sp.display()
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(
                io_ctx.out,
                "{ns} (0x{fp:016x}, {len} B) -> {}",
                path.display()
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn cmd_layout(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let snap = session.query_layout(timeout)?;
    if as_json {
        let payload = json!({
            "viewport": [snap.viewport_w, snap.viewport_h],
            "nodes": snap.nodes.iter().map(|n| json!({
                "entity_id": n.entity_id,
                "parent_id": n.parent_id,
                "x": n.rect.x,
                "y": n.rect.y,
                "w": n.rect.w,
                "h": n.rect.h,
                "pad": n.pad,
                "kind": n.kind,
            })).collect::<Vec<_>>(),
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    writeln!(
        io_ctx.out,
        "Viewport {}x{} ({} nodes)",
        snap.viewport_w,
        snap.viewport_h,
        snap.nodes.len()
    )
    .map_err(|e| e.to_string())?;
    for node in &snap.nodes {
        writeln!(
            io_ctx.out,
            "  #{:<4} parent=#{:<4} kind={} rect=({},{}) {}x{} pad={:?}",
            node.entity_id,
            node.parent_id,
            node.kind,
            node.rect.x,
            node.rect.y,
            node.rect.w,
            node.rect.h,
            node.pad
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_state(
    session: &mut dyn LiveSession,
    args: &StateArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if let Some(StateAction::Set {
        target,
        value,
        kind,
    }) = &args.action
    {
        let (slot, field_idx) = parse_state_target(target)?;
        session.set_model_field(slot, field_idx, value, kind)?;
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({ "ok": true, "slot": slot, "field_idx": field_idx, "value": value })
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(io_ctx.out, "set {slot}.{field_idx} = {value}").map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let fields = session.query_models(timeout)?;
    if as_json && !args.watch {
        let items: Vec<_> = fields
            .iter()
            .map(|f| {
                json!({
                    "slot": f.slot,
                    "field_idx": f.field_idx,
                    "kind": f.kind,
                    "value": f.value,
                })
            })
            .collect();
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    for f in &fields {
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({ "slot": f.slot, "field_idx": f.field_idx, "kind": f.kind, "value": f.value })
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(
                io_ctx.out,
                "{}.{} ({}) = {}",
                f.slot, f.field_idx, f.kind, f.value
            )
            .map_err(|e| e.to_string())?;
        }
    }

    if args.watch {
        let start = Instant::now();
        let limit = parse_duration_secs(args.duration)?;
        let mut batch = Vec::new();
        loop {
            if let Some(d) = limit
                && start.elapsed() >= d
            {
                break;
            }
            let wait = limit
                .map(|d| {
                    d.saturating_sub(start.elapsed())
                        .min(Duration::from_millis(100))
                })
                .unwrap_or(Duration::from_millis(100));
            batch.clear();
            session.poll_events(wait, &mut batch)?;
            for ev in batch.drain(..) {
                if let LiveStreamEvent::ModelDelta(f) = ev {
                    if as_json {
                        writeln!(
                            io_ctx.out,
                            "{}",
                            json!({ "slot": f.slot, "field_idx": f.field_idx, "kind": f.kind, "value": f.value })
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        writeln!(
                            io_ctx.out,
                            "{}.{} ({}) = {}",
                            f.slot, f.field_idx, f.kind, f.value
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    let _ = io_ctx.out.flush();
                }
            }
        }
    }
    Ok(())
}

fn collect_upload_apis(
    session: &mut dyn LiveSession,
    cache_root: &Path,
    explicit: &[PathBuf],
    timeout: Duration,
) -> Vec<PathBuf> {
    let mut apis = Vec::new();
    if let Ok(pulled) = sync_device_mrapi(session, cache_root, None, timeout) {
        for item in pulled {
            apis.push(item.cache_path);
        }
    }
    apis.extend(explicit.iter().cloned());
    apis
}

fn cmd_upload(
    session: &mut dyn LiveSession,
    args: &UploadArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let apis = collect_upload_apis(session, cache_root, &args.apis, timeout);
    let target_fmt = session
        .device_info()
        .color_format
        .label()
        .to_ascii_lowercase();
    let prep = prepare_bundle(
        &args.input,
        &PrepareOptions {
            extra_apis: apis,
            icu_bin: args.icu.clone(),
            cache_dir: args.cache_dir.clone(),
            offline: args.offline,
            target_color_format: Some(target_fmt),
        },
    )?;

    let dark = !args.light;
    let t0 = Instant::now();
    let outcome = session.upload_mirx(UploadRequest {
        token: &prep.token,
        bytes: &prep.mirx_bytes,
        preview_idx: args.preview,
        dark,
        theme: &args.theme,
        force_full: args.full,
    })?;
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    if !outcome.ok {
        return Err(format!("device rejected module: {}", outcome.msg));
    }

    let pinned_bytes = if args.pin {
        Some(session.pin_module(true, timeout.max(Duration::from_secs(6)))?)
    } else {
        None
    };

    if as_json {
        let payload = json!({
            "ok": outcome.ok,
            "bundle": prep.summary,
            "upload_kind": outcome.kind_label(),
            "target_bytes": outcome.target_bytes,
            "wire_bytes": outcome.wire_bytes,
            "transfer_ms": elapsed_ms,
            "load_ms": outcome.load_ms,
            "free_heap": outcome.free_heap,
            "preview_count": outcome.preview_count,
            "pinned_bytes": pinned_bytes,
            "msg": outcome.msg,
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    writeln!(
        io_ctx.out,
        "Uploaded {} via {} ({} B wire / {} B bundle, {} ms total, {} ms load, {} B free)",
        prep.token,
        outcome.kind_label(),
        outcome.wire_bytes,
        outcome.target_bytes,
        elapsed_ms,
        outcome.load_ms,
        outcome.free_heap
    )
    .map_err(|e| e.to_string())?;
    if let Some(pb) = pinned_bytes {
        writeln!(io_ctx.out, "Pinned {pb} B to standalone device storage")
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_watch(
    session: &mut dyn LiveSession,
    args: &WatchArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let apis = collect_upload_apis(session, cache_root, &args.apis, timeout);
    let target_fmt = session
        .device_info()
        .color_format
        .label()
        .to_ascii_lowercase();
    let prep_opts = PrepareOptions {
        extra_apis: apis,
        icu_bin: args.icu.clone(),
        cache_dir: args.cache_dir.clone(),
        offline: args.offline,
        target_color_format: Some(target_fmt),
    };
    let dark = !args.light;

    let initial = prepare_bundle(&args.input, &prep_opts)?;
    let watcher = FileWatcher::start(initial.watched_paths.clone(), || {});
    let t0 = Instant::now();
    let outcome = session.upload_mirx(UploadRequest {
        token: &initial.token,
        bytes: &initial.mirx_bytes,
        preview_idx: args.preview,
        dark,
        theme: &args.theme,
        force_full: args.full,
    })?;
    if !outcome.ok {
        return Err(format!("initial upload rejected: {}", outcome.msg));
    }
    emit_watch_upload(io_ctx, &initial.token, &outcome, t0.elapsed(), as_json)?;

    let start = Instant::now();
    let limit = parse_duration_secs(args.duration)?;
    let mut events = Vec::new();
    loop {
        if let Some(d) = limit
            && start.elapsed() >= d
        {
            break;
        }
        if watcher.take_dirty() {
            match prepare_bundle(&args.input, &prep_opts) {
                Ok(next) => {
                    watcher.set_paths(next.watched_paths.clone());
                    let u0 = Instant::now();
                    match session.upload_mirx(UploadRequest {
                        token: &next.token,
                        bytes: &next.mirx_bytes,
                        preview_idx: args.preview,
                        dark,
                        theme: &args.theme,
                        force_full: args.full,
                    }) {
                        Ok(res) if res.ok => {
                            emit_watch_upload(io_ctx, &next.token, &res, u0.elapsed(), as_json)?;
                        }
                        Ok(res) => {
                            let _ = writeln!(io_ctx.err, "reload rejected: {}", res.msg);
                        }
                        Err(err) => {
                            let _ = writeln!(io_ctx.err, "reload failed: {err}");
                        }
                    }
                }
                Err(err) => {
                    let _ = writeln!(io_ctx.err, "compile error: {err}");
                }
            }
        }
        events.clear();
        session.poll_events(Duration::from_millis(80), &mut events)?;
        if !args.no_logs {
            for ev in events.drain(..) {
                if let LiveStreamEvent::Log { level, msg } = ev {
                    emit_log_line(io_ctx, level, &msg, as_json)?;
                }
            }
        }
    }
    Ok(())
}

fn emit_watch_upload(
    io_ctx: &mut LiveIo<'_>,
    token: &str,
    outcome: &super::session::UploadOutcome,
    elapsed: Duration,
    as_json: bool,
) -> Result<(), String> {
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "event": "upload",
                "token": token,
                "upload_kind": outcome.kind_label(),
                "wire_bytes": outcome.wire_bytes,
                "target_bytes": outcome.target_bytes,
                "transfer_ms": elapsed.as_millis() as u64,
                "load_ms": outcome.load_ms,
                "free_heap": outcome.free_heap,
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "[watch] {token} reloaded via {} ({} B wire / {} B, {} ms total, {} ms load)",
            outcome.kind_label(),
            outcome.wire_bytes,
            outcome.target_bytes,
            elapsed.as_millis(),
            outcome.load_ms
        )
        .map_err(|e| e.to_string())?;
    }
    let _ = io_ctx.out.flush();
    Ok(())
}

fn cmd_pin(
    session: &mut dyn LiveSession,
    args: &PinArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if let Some(input) = &args.input {
        let upload_args = UploadArgs {
            input: input.clone(),
            preview: args.preview,
            theme: args.theme.clone(),
            dark: args.dark,
            light: args.light,
            pin: true,
            full: args.full,
            apis: args.apis.clone(),
            icu: None,
            cache_dir: None,
            offline: false,
        };
        return cmd_upload(session, &upload_args, cache_root, timeout, as_json, io_ctx);
    }

    let bytes = session.pin_module(true, timeout.max(Duration::from_secs(6)))?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "pinned": true, "bytes": bytes })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Pinned active module ({bytes} B)").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_unpin(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let _ = session.pin_module(false, timeout.max(Duration::from_secs(6)))?;
    if as_json {
        writeln!(io_ctx.out, "{}", json!({ "ok": true, "pinned": false }))
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Cleared pinned module").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_preview(
    session: &mut dyn LiveSession,
    index: u16,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.select_preview(index, timeout)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "preview_idx": index })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Selected preview #{index}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn log_level_label(level: u8) -> &'static str {
    match level {
        0 => "INFO",
        1 => "WARN",
        _ => "ERROR",
    }
}

fn emit_log_line(
    io_ctx: &mut LiveIo<'_>,
    level: u8,
    msg: &str,
    as_json: bool,
) -> Result<(), String> {
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "type": "log", "level": log_level_label(level), "msg": msg })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "[{}] {msg}", log_level_label(level)).map_err(|e| e.to_string())?;
    }
    let _ = io_ctx.out.flush();
    Ok(())
}

fn cmd_logs(
    session: &mut dyn LiveSession,
    args: &LogsArgs,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let start = Instant::now();
    let limit = parse_duration_secs(args.duration)?;
    let min_level = args.level.min_u8();
    let mut events = Vec::new();
    loop {
        let wait = match limit {
            Some(d) if d.is_zero() => Duration::from_millis(0),
            Some(d) => {
                let rem = d.saturating_sub(start.elapsed());
                if rem.is_zero() {
                    break;
                }
                rem.min(Duration::from_millis(100))
            }
            None => Duration::from_millis(100),
        };
        events.clear();
        session.poll_events(wait, &mut events)?;
        for ev in events.drain(..) {
            match ev {
                LiveStreamEvent::Log { level, msg } => {
                    if level < min_level {
                        continue;
                    }
                    if let Some(pat) = &args.grep
                        && !msg.contains(pat.as_str())
                    {
                        continue;
                    }
                    emit_log_line(io_ctx, level, &msg, as_json)?;
                }
                LiveStreamEvent::Telemetry {
                    free_heap,
                    fps_x10,
                    reloads,
                    last_frame_us,
                    mirx_bytes,
                    xray_on,
                } if args.telemetry => {
                    if as_json {
                        writeln!(
                            io_ctx.out,
                            "{}",
                            json!({
                                "type": "telemetry",
                                "fps": f64::from(fps_x10) / 10.0,
                                "free_heap": free_heap,
                                "reloads": reloads,
                                "last_frame_us": last_frame_us,
                                "mirx_bytes": mirx_bytes,
                                "xray_on": xray_on,
                            })
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        writeln!(
                            io_ctx.out,
                            "[TELEM] fps={:.1} heap={}B frame={}us mirx={}B reloads={}",
                            f64::from(fps_x10) / 10.0,
                            free_heap,
                            last_frame_us,
                            mirx_bytes,
                            reloads
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    let _ = io_ctx.out.flush();
                }
                _ => {}
            }
        }
        if limit == Some(Duration::ZERO) {
            break;
        }
    }
    Ok(())
}

fn cmd_input(
    session: &mut dyn LiveSession,
    action: &InputAction,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    match action {
        InputAction::Tap { x, y, hold_ms } => {
            session.send_pointer(PointerEventKind::Down, *x, *y)?;
            if *hold_ms > 0 {
                std::thread::sleep(Duration::from_millis(*hold_ms));
            }
            session.send_pointer(PointerEventKind::Up, *x, *y)?;
            if as_json {
                writeln!(
                    io_ctx.out,
                    "{}",
                    json!({ "ok": true, "kind": "tap", "x": x, "y": y, "hold_ms": hold_ms })
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(io_ctx.out, "Tapped ({x}, {y})").map_err(|e| e.to_string())?;
            }
        }
        InputAction::Drag {
            x0,
            y0,
            x1,
            y1,
            steps,
            duration_ms,
        } => {
            let n = (*steps).max(1);
            let step_delay = Duration::from_millis(*duration_ms / u64::from(n));
            session.send_pointer(PointerEventKind::Down, *x0, *y0)?;
            for i in 1..=n {
                if !step_delay.is_zero() {
                    std::thread::sleep(step_delay);
                }
                let dx = i32::from(*x1) - i32::from(*x0);
                let dy = i32::from(*y1) - i32::from(*y0);
                let x = (i32::from(*x0) + (dx * i32::from(i)) / i32::from(n)) as i16;
                let y = (i32::from(*y0) + (dy * i32::from(i)) / i32::from(n)) as i16;
                session.send_pointer(PointerEventKind::Move, x, y)?;
            }
            session.send_pointer(PointerEventKind::Up, *x1, *y1)?;
            if as_json {
                writeln!(
                    io_ctx.out,
                    "{}",
                    json!({ "ok": true, "kind": "drag", "from": [x0, y0], "to": [x1, y1], "steps": n })
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(
                    io_ctx.out,
                    "Dragged ({x0}, {y0}) -> ({x1}, {y1}) in {n} steps"
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn cmd_power(
    session: &mut dyn LiveSession,
    level: CliPowerLevel,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.set_power_level(level.wire_u8())?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "power": level.label(), "level": level.wire_u8() })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Power level -> {}", level.label()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_theme(
    session: &mut dyn LiveSession,
    args: &ThemeArgs,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if args.reset {
        session.reset_color_tokens()?;
    }
    if args.dark || args.light || !args.name.is_empty() {
        let dark = !args.light;
        session.set_theme(dark, &args.name)?;
    }
    let mut applied = Vec::new();
    for raw in &args.tokens {
        let (name, rgba) = parse_token_override(raw)?;
        session.set_color_token(&name, rgba)?;
        applied.push((name, rgba));
    }
    if !args.reset && !args.dark && !args.light && args.name.is_empty() && applied.is_empty() {
        return Err(
            "specify `--dark`, `--light`, `--name <NAME>`, `--token <NAME=#RRGGBB>`, or `--reset`"
                .into(),
        );
    }
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "ok": true,
                "reset": args.reset,
                "dark": args.dark.then_some(true).or(args.light.then_some(false)),
                "name": (!args.name.is_empty()).then_some(args.name.as_str()),
                "tokens": applied.iter().map(|(n, rgba)| json!({"name": n, "rgba": rgba})).collect::<Vec<_>>(),
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Theme updated").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_locale(
    session: &mut dyn LiveSession,
    tag: &str,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.set_locale(tag)?;
    if as_json {
        writeln!(io_ctx.out, "{}", json!({ "ok": true, "locale": tag }))
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Locale -> {tag}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_xray(
    session: &mut dyn LiveSession,
    mode: OnOff,
    all: bool,
    padding: bool,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let enabled = mode == OnOff::On;
    let mut flags = 0u8;
    if enabled {
        flags |= XRAY_FLAG_ENABLED;
        if all {
            flags |= XRAY_FLAG_ALL_BOXES;
        }
        if padding {
            flags |= XRAY_FLAG_SHOW_PADDING;
        }
    }
    let state = XrayState {
        flags,
        ..XrayState::empty()
    };
    session.set_xray(&state)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "enabled": enabled, "all": all, "padding": padding })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "X-Ray -> {}",
            if enabled { "on" } else { "off" }
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn cmd_playback(
    session: &mut dyn LiveSession,
    pause: bool,
    resume: bool,
    scale: f32,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if !scale.is_finite() || !(0.0..=4.0).contains(&scale) {
        return Err(format!(
            "playback scale must be between 0.0 and 4.0, got `{scale}`"
        ));
    }
    let paused = pause && !resume;
    session.set_playback(paused, scale)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "paused": paused, "scale": scale })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "Playback -> {} ({scale:.2}x)",
            if paused { "paused" } else { "playing" }
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/live/commands.rs"]
mod tests;
