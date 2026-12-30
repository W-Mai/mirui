//! Lightweight, zero-C-dependency local previewer for mirui dynamic modules
//! (`.rs`, `mirvm.toml`, `.mrvm`, `MODULE .mirx`) and pure `.mirx` assets
//! (`IMAGE`, `FRAMES`, `VECTOR`, `FONT`).
//!
//! Headless rendering and `--snapshot <FILE>` PNG export work on every target
//! (including static `musl` and GHCR `FROM scratch`). Interactive native desktop
//! windows use `mirui::surface::softbuffer` on non-`musl` desktop targets.

pub mod assets;
#[cfg(feature = "audio")]
pub mod audio;
pub mod config;
pub mod device_sync;
pub mod hud;
pub mod session;
pub mod stub;
pub mod watcher;
#[cfg(all(
    not(target_env = "musl"),
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
pub mod window;

pub use assets::{
    AssetEntry, ContainerChunkInfo, ExtensionInspector, ExtensionSummary, SpriteStackInspector,
    default_extension_inspectors, inspect_mirx_chunks, inspect_mirx_chunks_with, open_host_mirx,
};
pub use config::{
    AssetKind, DEFAULT_LOGICAL_HEIGHT, DEFAULT_LOGICAL_WIDTH, PhysicalDisplaySpec,
    PreviewColorFormat, PreviewConfig, PreviewTarget, PreviewTheme, parse_dpr_q8, parse_insets,
    parse_size,
};
pub use device_sync::{InspectNode, InspectNodeKind, SyncedDeviceInfo};
pub use session::{PreviewEntry, PreviewSession, ViewMode};

/// Run `mircc preview` according to `config`:
/// - If `config.snapshot` is set, runs the headless Guest engine on all targets
///   (including static `musl`), advances `config.at_ms`, writes the PNG, and returns.
/// - Otherwise launches the interactive `SoftbufferHost` desktop window on
///   supported desktop targets (or prints clear guidance on headless `musl` builds).
pub fn run_preview(config: PreviewConfig) -> Result<(), String> {
    if let Some(snapshot_path) = config.snapshot.clone() {
        let at_ms = config.at_ms;
        let mut session = PreviewSession::open(config)?;
        session.snapshot_to_png(&snapshot_path, at_ms)?;
        return Ok(());
    }

    #[cfg(all(
        not(target_env = "musl"),
        any(target_os = "macos", target_os = "windows", target_os = "linux")
    ))]
    {
        window::run_window(config)
    }

    #[cfg(not(all(
        not(target_env = "musl"),
        any(target_os = "macos", target_os = "windows", target_os = "linux")
    )))]
    {
        let _ = config;
        Err(
            "interactive desktop windowing is not included in this static/headless build; \
             pass `--snapshot <out.png>` to render offline, or use the native glibc/macOS/Windows `mircc` binary"
                .to_string(),
        )
    }
}
