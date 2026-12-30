//! `mrapi` subcommand: pull device `.mrapi` descriptions and optional `.d.rs` stubs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::LiveIo;
use crate::live::build::{render_mrapi_stub, safe_filename, sync_device_mrapi};
use crate::live::session::LiveSession;

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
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
