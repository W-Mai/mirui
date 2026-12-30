//! `watch` subcommand: watch source files, incrementally compile, and hot-reload via delta.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;

use super::LiveIo;
use super::logs::emit_log_line;
use super::parse::parse_duration_secs;
use super::upload::collect_upload_apis;
use crate::live::args::WatchArgs;
use crate::live::build::{PrepareOptions, prepare_bundle, wire_color_format_icu_name};
use crate::live::session::{LiveSession, LiveStreamEvent, UploadOutcome, UploadRequest};
use crate::preview::watcher::FileWatcher;

fn emit_watch_upload(
    io_ctx: &mut LiveIo<'_>,
    token: &str,
    outcome: &UploadOutcome,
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

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &WatchArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let limit = parse_duration_secs(args.duration)?;
    let apis = collect_upload_apis(session, &args.input, cache_root, &args.apis, timeout);
    let target_fmt = wire_color_format_icu_name(session.device_info().color_format).to_string();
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
