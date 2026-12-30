//! `upload` subcommand: compile (if needed) and upload a `.mirx` bundle via delta transfer.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::LiveIo;
use crate::live::args::UploadArgs;
use crate::live::build::{
    PrepareOptions, prepare_bundle, sync_device_mrapi, wire_color_format_icu_name,
};
use crate::live::session::{LiveSession, UploadRequest};

fn is_prebuilt_mirx(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mirx"))
}

pub(super) fn collect_upload_apis(
    session: &mut dyn LiveSession,
    input: &Path,
    cache_root: &Path,
    explicit: &[PathBuf],
    timeout: Duration,
) -> Vec<PathBuf> {
    if is_prebuilt_mirx(input) {
        return Vec::new();
    }
    let mut apis = Vec::new();
    if let Ok(pulled) = sync_device_mrapi(session, cache_root, None, timeout) {
        for item in pulled {
            apis.push(item.cache_path);
        }
    }
    apis.extend(explicit.iter().cloned());
    apis
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &UploadArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let apis = collect_upload_apis(session, &args.input, cache_root, &args.apis, timeout);
    let target_fmt = wire_color_format_icu_name(session.device_info().color_format).to_string();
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
