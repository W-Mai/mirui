//! Auto `.mrapi` extension sync, Rust `.d.rs` IDE stub rendering, and
//! in-process `.mirx` / `.rs` / `mirvm.toml` bundle preparation.

mod bundle;
mod mrapi;
mod stub;

use std::path::PathBuf;

pub use bundle::{PrepareOptions, PreparedBundle, prepare_bundle};
pub use mrapi::{PulledMrapi, sync_device_mrapi};
pub use stub::render_mrapi_stub;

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
