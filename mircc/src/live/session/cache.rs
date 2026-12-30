//! Local `.mirx` base bundle disk cache for cross-invocation differential uploads
//! plus scalar `WireVal` / JSON conversions shared by direct and bridge sessions.

use std::path::{Path, PathBuf};

use mirui_live::host::OwnedWireVal;
use mirui_live::wire::{WireVal, crc32c};
use serde_json::{Value, json};

const MAX_CACHED_BASE_BUNDLES: usize = 4;

/// Convert an [`OwnedWireVal`] into `(kind_label, json_value)`.
pub(super) fn owned_wire_val_to_json(v: &OwnedWireVal) -> (String, Value) {
    match v {
        OwnedWireVal::Bool(b) => ("Bool".into(), json!(b)),
        OwnedWireVal::I32(n) => ("I32".into(), json!(n)),
        OwnedWireVal::FixedBits(bits) => ("Fixed".into(), json!(f64::from(*bits) / 256.0)),
        OwnedWireVal::Str(s) => ("Str".into(), json!(s)),
    }
}

/// Parse a CLI string + optional type hint into a [`WireVal`], matching Bridge semantics.
pub(crate) fn parse_typed_wire_val<'a>(kind: &str, raw: &'a str) -> WireVal<'a> {
    let s = raw.trim();
    let k = kind.trim();
    if k.eq_ignore_ascii_case("string")
        || k.eq_ignore_ascii_case("str")
        || k.eq_ignore_ascii_case("textdocument")
        || k.eq_ignore_ascii_case("text_document")
    {
        return WireVal::Str(raw);
    }
    if k.eq_ignore_ascii_case("bool") {
        return WireVal::Bool(s.eq_ignore_ascii_case("true") || s == "1");
    }
    if k.eq_ignore_ascii_case("i8")
        || k.eq_ignore_ascii_case("i16")
        || k.eq_ignore_ascii_case("i32")
        || k.eq_ignore_ascii_case("isize")
    {
        return s
            .parse::<i32>()
            .map(WireVal::I32)
            .unwrap_or(WireVal::Str(s));
    }
    if k.eq_ignore_ascii_case("u8")
        || k.eq_ignore_ascii_case("u16")
        || k.eq_ignore_ascii_case("u32")
        || k.eq_ignore_ascii_case("usize")
    {
        return s
            .parse::<u32>()
            .ok()
            .and_then(|n| i32::try_from(n).ok())
            .map(WireVal::I32)
            .unwrap_or(WireVal::Str(s));
    }
    if k.eq_ignore_ascii_case("fixed") {
        return s
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| WireVal::FixedBits((f * 256.0).round() as i32))
            .unwrap_or(WireVal::Str(s));
    }
    if !k.is_empty() {
        return WireVal::Str(s);
    }
    if s.eq_ignore_ascii_case("true") {
        WireVal::Bool(true)
    } else if s.eq_ignore_ascii_case("false") {
        WireVal::Bool(false)
    } else if let Ok(n) = s.parse::<i32>() {
        WireVal::I32(n)
    } else if let Ok(f) = s.parse::<f64>()
        && f.is_finite()
    {
        WireVal::FixedBits((f * 256.0).round() as i32)
    } else {
        WireVal::Str(raw)
    }
}

fn base_cache_path(cache_root: &Path, len: u32, digest: u32) -> PathBuf {
    cache_root
        .join("base")
        .join(format!("{len}-{digest:08x}.mirx"))
}

pub(super) fn load_cached_base(cache_root: &Path, len: u32, digest: u32) -> Option<Vec<u8>> {
    if len == 0 {
        return None;
    }
    let path = base_cache_path(cache_root, len, digest);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() != u64::from(len) {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() as u32 == len && crc32c(&bytes) == digest {
        Some(bytes)
    } else {
        None
    }
}

pub(super) fn store_cached_base(cache_root: &Path, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let base_dir = cache_root.join("base");
    if std::fs::create_dir_all(&base_dir).is_err() {
        return;
    }
    let digest = crc32c(bytes);
    let final_path = base_cache_path(cache_root, bytes.len() as u32, digest);
    let tmp_path = base_dir.join(format!(".tmp-{}-{digest:08x}", std::process::id()));
    if std::fs::write(&tmp_path, bytes).is_ok() {
        let _ = std::fs::rename(&tmp_path, &final_path);
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
    if let Ok(entries) = std::fs::read_dir(&base_dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("mirx") {
                    return None;
                }
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((modified, p))
            })
            .collect();
        if files.len() > MAX_CACHED_BASE_BUNDLES {
            files.retain(|(_, p)| *p != final_path);
            files.sort_by_key(|(mtime, _)| *mtime);
            let remove_count = (files.len() + 1).saturating_sub(MAX_CACHED_BASE_BUNDLES);
            for (_, path) in files.into_iter().take(remove_count) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/live/session/cache.rs"]
mod tests;
