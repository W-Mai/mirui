//! Device extension `.mrapi` discovery and disk caching.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mirui_live::manifest::DeviceManifest;
use mirui_live::wire::Caps;
use mirui_schema::api::wire;

use super::safe_filename;
use crate::live::session::LiveSession;

/// A single `.mrapi` extension description synced from a connected device.
pub struct PulledMrapi {
    pub namespace: String,
    pub fingerprint: u64,
    pub cache_path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Pull all downloadable extension `.mrapi` descriptions from `session` into
/// `<cache_root>/mrapi/<ns>-<fp:016x>.mrapi` and return their on-disk paths.
///
/// Built-in `"lang"` and `"mirui"` namespaces are skipped because `mircc` already
/// compiles against the core SDK descriptions.
pub fn sync_device_mrapi(
    session: &mut dyn LiveSession,
    cache_root: &Path,
    filter_namespace: Option<&str>,
    timeout: Duration,
) -> Result<Vec<PulledMrapi>, String> {
    if !session.device_info().caps.contains(Caps::NATIVE_MANIFEST) {
        return Ok(Vec::new());
    }
    let manifest_bytes = session.query_caps(timeout)?;
    let manifest = DeviceManifest::decode(&manifest_bytes)
        .ok_or_else(|| "device returned malformed native capability manifest".to_string())?;

    let mrapi_dir = cache_root.join("mrapi");
    let mut pulled = Vec::new();
    for api in &manifest.apis {
        if let Some(wanted) = filter_namespace {
            if api.namespace != wanted {
                continue;
            }
        } else if api.namespace == "lang" || api.namespace == "mirui" {
            continue;
        }
        if !api.has_desc() {
            if filter_namespace.is_some() {
                return Err(format!(
                    "device namespace `{}` does not export a downloadable .mrapi description",
                    api.namespace
                ));
            }
            continue;
        }
        let file_name = format!(
            "{}-{:016x}.mrapi",
            safe_filename(api.namespace),
            api.fingerprint
        );
        let cache_file = mrapi_dir.join(&file_name);
        let (bytes, resolved_path) = match std::fs::read(&cache_file) {
            Ok(cached)
                if wire::decode(&cached).is_ok_and(|d| {
                    d.namespace == api.namespace && d.fingerprint == api.fingerprint
                }) =>
            {
                (cached, cache_file)
            }
            _ => {
                let fresh = session.query_api_desc(api.namespace, timeout)?;
                let decoded = wire::decode(&fresh).map_err(|err| {
                    format!(
                        "device returned invalid .mrapi for `{}` ({err:?})",
                        api.namespace
                    )
                })?;
                if decoded.namespace != api.namespace {
                    return Err(format!(
                        "device .mrapi namespace mismatch: expected `{}`, got `{}`",
                        api.namespace, decoded.namespace
                    ));
                }
                if decoded.fingerprint != api.fingerprint {
                    return Err(format!(
                        "device .mrapi fingerprint mismatch for `{}`: manifest=0x{:016x}, payload=0x{:016x}",
                        api.namespace, api.fingerprint, decoded.fingerprint
                    ));
                }
                let persisted = persist_mrapi(&mrapi_dir, &file_name, api.namespace, &fresh)
                    .or_else(|| {
                        let fallback_dir = std::env::temp_dir().join("mirui-live-mrapi");
                        persist_mrapi(&fallback_dir, &file_name, api.namespace, &fresh)
                    })
                    .unwrap_or(cache_file);
                (fresh, persisted)
            }
        };
        pulled.push(PulledMrapi {
            namespace: api.namespace.to_string(),
            fingerprint: api.fingerprint,
            cache_path: resolved_path,
            bytes,
        });
    }
    if let Some(wanted) = filter_namespace
        && pulled.is_empty()
    {
        return Err(format!(
            "namespace `{wanted}` not found in device capability manifest"
        ));
    }
    Ok(pulled)
}

fn persist_mrapi(dir: &Path, file_name: &str, ns: &str, bytes: &[u8]) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let dst = dir.join(file_name);
    let tmp = dir.join(format!(".{}-{}.tmp", safe_filename(ns), std::process::id()));
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &dst).is_ok() {
        Some(dst)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}
