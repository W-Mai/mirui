//! `trace` subcommand: bounded on-demand Perfetto / Chrome-trace NDJSON capture.

use std::time::Duration;

use serde_json::json;

use super::LiveIo;
use super::parse::parse_duration_secs;
use crate::live::args::TraceArgs;
use crate::live::session::LiveSession;

pub(crate) fn capture_trace_bytes(
    session: &mut dyn LiveSession,
    duration: Duration,
    budget: u32,
    cpu_time: bool,
    timeout: Duration,
) -> Result<(u32, Vec<u8>), String> {
    session.trace_start(budget, cpu_time, timeout)?;
    if !duration.is_zero() {
        std::thread::sleep(duration);
    }
    let buffered = session.trace_stop(timeout)?;
    let bytes = session.query_trace(timeout)?;
    Ok((buffered, bytes))
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &TraceArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let duration = parse_duration_secs(Some(args.duration))?.unwrap_or(Duration::from_secs(2));
    let (buffered, bytes) =
        capture_trace_bytes(session, duration, args.budget, args.cpu_time, timeout)?;

    if let Some(path) = &args.out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create `{}`: {e}", parent.display()))?;
        }
        std::fs::write(path, &bytes)
            .map_err(|e| format!("failed to write `{}`: {e}", path.display()))?;
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({
                    "ok": true,
                    "out": path.display().to_string(),
                    "bytes": bytes.len(),
                    "buffered_bytes": buffered,
                    "duration_s": duration.as_secs_f64(),
                })
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(
                io_ctx.out,
                "saved Perfetto trace ({} B, {:.2}s) -> {}",
                bytes.len(),
                duration.as_secs_f64(),
                path.display()
            )
            .map_err(|e| e.to_string())?;
        }
    } else if as_json {
        let text = String::from_utf8_lossy(&bytes);
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "ok": true,
                "bytes": bytes.len(),
                "buffered_bytes": buffered,
                "ndjson": text,
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        io_ctx
            .out
            .write_all(&bytes)
            .map_err(|e| format!("failed to write trace output: {e}"))?;
    }
    Ok(())
}
