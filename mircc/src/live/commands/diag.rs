//! `diag` subcommand: one-shot diagnostic bundle collector (`info.json`, `perf.json`,
//! `layout.json`, `logs.txt`, optional `state.json`, `screen.png`, `trace.json`, `crash.txt`).

use std::time::Duration;

use mirui_live::wire::{Caps, FrameEncoding};
use serde_json::{Value, json};

use super::LiveIo;
use super::info::info_to_json;
use super::logs::log_level_label;
use super::parse::parse_duration_secs;
use super::perf::perf_to_json;
use super::screenshot::save_captured_png;
use super::state::collect_state_json;
use super::trace::capture_trace_bytes;
use crate::live::args::DiagArgs;
use crate::live::session::{LiveSession, LiveStreamEvent};

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &DiagArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    std::fs::create_dir_all(&args.out)
        .map_err(|e| format!("failed to create `{}`: {e}", args.out.display()))?;

    let info = session.device_info().clone();
    let mut files = Vec::new();
    let mut warnings = Vec::new();

    // 1. info.json
    let info_val = info_to_json(session);
    write_json(&args.out.join("info.json"), &info_val)?;
    files.push("info.json");

    // 2. perf.json
    let perf_snap = if info.caps.contains(Caps::PERF_STATS) {
        match session.query_perf(false, timeout) {
            Ok(snap) => {
                write_json(&args.out.join("perf.json"), &perf_to_json(&snap))?;
                files.push("perf.json");
                Some(snap)
            }
            Err(err) => {
                warnings.push(format!("perf: {err}"));
                None
            }
        }
    } else {
        None
    };

    // 3. layout.json
    let layout_count = if info.caps.contains(Caps::LAYOUT_MIRROR) {
        match session.query_layout(timeout) {
            Ok(snap) => {
                let nodes: Vec<Value> = snap
                    .nodes
                    .iter()
                    .map(|n| {
                        json!({
                            "entity_id": n.entity_id,
                            "parent_id": n.parent_id,
                            "x": n.rect.x,
                            "y": n.rect.y,
                            "w": n.rect.w,
                            "h": n.rect.h,
                            "pad": n.pad,
                            "kind": n.kind,
                        })
                    })
                    .collect();
                let layout_val = json!({
                    "viewport": [snap.viewport_w, snap.viewport_h],
                    "node_count": nodes.len(),
                    "nodes": nodes,
                });
                write_json(&args.out.join("layout.json"), &layout_val)?;
                files.push("layout.json");
                Some(snap.nodes.len())
            }
            Err(err) => {
                warnings.push(format!("layout: {err}"));
                None
            }
        }
    } else {
        None
    };

    // 4. logs.txt (pre-connect history + any immediately buffered live logs)
    let mut log_lines = Vec::new();
    if info.caps.contains(Caps::LOG_HISTORY) {
        match session.query_log_history(timeout) {
            Ok(history) => {
                for entry in history {
                    log_lines.push(format!("[{}] {}", log_level_label(entry.level), entry.msg));
                }
            }
            Err(err) => warnings.push(format!("log_history: {err}")),
        }
    }
    let mut live_evs = Vec::new();
    let _ = session.poll_events(Duration::from_millis(40), &mut live_evs);
    for ev in live_evs {
        if let LiveStreamEvent::Log { level, msg } = ev {
            log_lines.push(format!("[{}] {msg}", log_level_label(level)));
        }
    }
    let logs_body = if log_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", log_lines.join("\n"))
    };
    std::fs::write(args.out.join("logs.txt"), &logs_body)
        .map_err(|e| format!("failed to write logs.txt: {e}"))?;
    files.push("logs.txt");

    // 5. Optional state.json (with schema names if advertised)
    if info.caps.contains(Caps::MODEL_MIRROR) {
        match collect_state_json(session, timeout) {
            Ok(state_val) => {
                write_json(&args.out.join("state.json"), &state_val)?;
                files.push("state.json");
            }
            Err(err) => warnings.push(format!("state: {err}")),
        }
    }

    // 6. Optional screen.png (opt-in --mask-corners, default OFF)
    let mut screen_dims = None;
    if !args.no_screenshot && info.caps.contains(Caps::SCREENSHOT) {
        match session.query_framebuffer(FrameEncoding::Rle, timeout) {
            Ok(fb) => {
                save_captured_png(&fb, &info, &args.out.join("screen.png"), args.mask_corners)?;
                screen_dims = Some((fb.width, fb.height, fb.wire_bytes));
                files.push("screen.png");
            }
            Err(err) => warnings.push(format!("screenshot: {err}")),
        }
    }

    // 7. Optional trace.json
    let mut trace_bytes = None;
    if let Some(secs) = args.trace_secs {
        let dur = parse_duration_secs(Some(secs))?.unwrap_or(Duration::from_secs(2));
        if info.caps.contains(Caps::PERF_TRACE) {
            match capture_trace_bytes(session, dur, args.trace_budget, false, timeout) {
                Ok((_, bytes)) => {
                    std::fs::write(args.out.join("trace.json"), &bytes)
                        .map_err(|e| format!("failed to write trace.json: {e}"))?;
                    trace_bytes = Some(bytes.len());
                    files.push("trace.json");
                }
                Err(err) => warnings.push(format!("trace: {err}")),
            }
        } else {
            warnings.push("trace: device does not advertise PERF_TRACE".to_string());
        }
    }

    // 8. Optional crash.txt
    let mut has_crash = false;
    if !args.no_crash && info.caps.contains(Caps::CRASH_LOG) {
        match session.query_crash(timeout) {
            Ok(Some(text)) => {
                has_crash = true;
                std::fs::write(args.out.join("crash.txt"), text)
                    .map_err(|e| format!("failed to write crash.txt: {e}"))?;
                files.push("crash.txt");
            }
            Ok(None) => {}
            Err(err) => warnings.push(format!("crash: {err}")),
        }
    }

    let summary = json!({
        "ok": true,
        "out": args.out.display().to_string(),
        "device": info.device_name,
        "mode": info.runtime_mode.as_str(),
        "fw_version": info.fw_version,
        "fw_build": info.fw_build,
        "files": files,
        "log_lines": log_lines.len(),
        "layout_nodes": layout_count,
        "screenshot": screen_dims.map(|(w, h, b)| json!({ "width": w, "height": h, "wire_bytes": b })),
        "trace_bytes": trace_bytes,
        "has_crash": has_crash,
        "warnings": warnings,
    });

    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let fw = if info.fw_version.is_empty() && info.fw_build.is_empty() {
        "-".to_string()
    } else if info.fw_build.is_empty() {
        info.fw_version.clone()
    } else {
        format!("{} ({})", info.fw_version, info.fw_build)
    };
    writeln!(
        io_ctx.out,
        "Diagnostic bundle saved -> {}",
        args.out.display()
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "  Device    {} [{}]  FW={fw}  Heap={} B",
        info.device_name,
        info.runtime_mode.as_str(),
        info.free_heap
    )
    .map_err(|e| e.to_string())?;
    if let Some(snap) = &perf_snap {
        let fps = if snap.avg_us > 0 {
            format!("{:.1} FPS", 1_000_000.0 / f64::from(snap.avg_us))
        } else {
            "n/a".to_string()
        };
        writeln!(
            io_ctx.out,
            "  Perf      avg={}us ({fps})  p99={}us  nodes={}  render_err={}",
            snap.avg_us,
            snap.p99_us,
            snap.layout_nodes,
            if snap.has_render_error { "YES" } else { "no" }
        )
        .map_err(|e| e.to_string())?;
    }
    writeln!(
        io_ctx.out,
        "  Files     {}  (logs={} lines, crash={})",
        files.join(", "),
        log_lines.len(),
        if has_crash { "PRESENT" } else { "none" }
    )
    .map_err(|e| e.to_string())?;
    for w in &warnings {
        writeln!(io_ctx.err, "warning: {w}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write_json(path: &std::path::Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, format!("{text}\n"))
        .map_err(|e| format!("failed to write `{}`: {e}", path.display()))
}
