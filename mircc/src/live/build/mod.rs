//! Auto `.mrapi` extension sync, Rust `.d.rs` IDE stub rendering, and
//! in-process `.mirx` / `.rs` / `mirvm.toml` bundle preparation.

mod bundle;
mod mrapi;
mod stub;

use std::path::PathBuf;

use mirui_live::wire::WireColorFormat;

pub use bundle::{PrepareOptions, PreparedBundle, prepare_bundle};
pub use mrapi::{PulledMrapi, sync_device_mrapi};
pub use stub::render_mrapi_stub;

/// Map a Live-Link [`WireColorFormat`] to the exact `icu` / manifest color format token.
pub(crate) const fn wire_color_format_icu_name(fmt: WireColorFormat) -> &'static str {
    match fmt {
        WireColorFormat::Rgba8888 => "rgba8888",
        WireColorFormat::Bgra8888 => "bgra8888",
        WireColorFormat::Rgb888 => "rgb888",
        WireColorFormat::Rgb565 => "rgb565",
        WireColorFormat::Rgb565Swapped => "rgb565-swapped",
    }
}

/// Default local cache directory relative to the current working directory.
pub fn default_cache_root() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".mirui-cache")
}

/// Sanitize a namespace identifier into a safe filename component.
pub(crate) fn safe_filename(ns: &str) -> String {
    let clean: String = ns
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        String::from("extension")
    } else {
        clean
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/live/build/mod.rs"]
mod tests;
