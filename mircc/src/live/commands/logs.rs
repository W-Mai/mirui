//! `logs` subcommand: replay pre-connect boot log history and stream live logs / telemetry.

use std::time::{Duration, Instant};

use serde_json::json;

use super::LiveIo;
use super::parse::parse_duration_secs;
use crate::live::args::LogsArgs;
use crate::live::session::{LiveSession, LiveStreamEvent};

pub(crate) fn log_level_label(level: u8) -> &'static str {
    match level {
        0 => "INFO",
        1 => "WARN",
        _ => "ERROR",
    }
}

pub(super) fn emit_log_line(
    io_ctx: &mut LiveIo<'_>,
    level: u8,
    msg: &str,
    as_json: bool,
) -> Result<(), String> {
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "type": "log", "level": log_level_label(level), "msg": msg })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "[{}] {msg}", log_level_label(level)).map_err(|e| e.to_string())?;
    }
    let _ = io_ctx.out.flush();
    Ok(())
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &LogsArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let min_level = args.level.min_u8();
    if args.history {
        let history = session.query_log_history(timeout)?;
        for entry in history {
            if entry.level < min_level {
                continue;
            }
            if let Some(pat) = &args.grep
                && !entry.msg.contains(pat.as_str())
            {
                continue;
            }
            if as_json {
                writeln!(
                    io_ctx.out,
                    "{}",
                    json!({
                        "type": "log",
                        "history": true,
                        "level": log_level_label(entry.level),
                        "msg": entry.msg,
                    })
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(
                    io_ctx.out,
                    "[{}][hist] {}",
                    log_level_label(entry.level),
                    entry.msg
                )
                .map_err(|e| e.to_string())?;
            }
        }
        let _ = io_ctx.out.flush();
    }

    let start = Instant::now();
    let limit = parse_duration_secs(args.duration)?;
    let mut events = Vec::new();
    loop {
        let wait = match limit {
            Some(d) if d.is_zero() => Duration::from_millis(0),
            Some(d) => {
                let rem = d.saturating_sub(start.elapsed());
                if rem.is_zero() {
                    break;
                }
                rem.min(Duration::from_millis(100))
            }
            None => Duration::from_millis(100),
        };
        events.clear();
        session.poll_events(wait, &mut events)?;
        for ev in events.drain(..) {
            match ev {
                LiveStreamEvent::Log { level, msg } => {
                    if level < min_level {
                        continue;
                    }
                    if let Some(pat) = &args.grep
                        && !msg.contains(pat.as_str())
                    {
                        continue;
                    }
                    emit_log_line(io_ctx, level, &msg, as_json)?;
                }
                LiveStreamEvent::Telemetry {
                    free_heap,
                    fps_x10,
                    reloads,
                    last_frame_us,
                    mirx_bytes,
                    xray_on,
                } if args.telemetry => {
                    if as_json {
                        writeln!(
                            io_ctx.out,
                            "{}",
                            json!({
                                "type": "telemetry",
                                "fps": f64::from(fps_x10) / 10.0,
                                "free_heap": free_heap,
                                "reloads": reloads,
                                "last_frame_us": last_frame_us,
                                "mirx_bytes": mirx_bytes,
                                "xray_on": xray_on,
                            })
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        writeln!(
                            io_ctx.out,
                            "[TELEM] fps={:.1} heap={}B frame={}us mirx={}B reloads={}",
                            f64::from(fps_x10) / 10.0,
                            free_heap,
                            last_frame_us,
                            mirx_bytes,
                            reloads
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    let _ = io_ctx.out.flush();
                }
                _ => {}
            }
        }
        if limit == Some(Duration::ZERO) {
            break;
        }
    }
    Ok(())
}
