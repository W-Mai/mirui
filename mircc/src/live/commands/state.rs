//! `state` subcommand: list, watch, or mutate mirrored device model fields.

use std::time::{Duration, Instant};

use serde_json::json;

use super::LiveIo;
use super::parse::{parse_duration_secs, parse_state_target};
use crate::live::args::{StateAction, StateArgs};
use crate::live::session::{LiveSession, LiveStreamEvent};

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &StateArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if let Some(StateAction::Set {
        target,
        value,
        kind,
    }) = &args.action
    {
        let (slot, field_idx) = parse_state_target(target)?;
        session.set_model_field(slot, field_idx, value, kind)?;
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({ "ok": true, "slot": slot, "field_idx": field_idx, "value": value })
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(io_ctx.out, "set {slot}.{field_idx} = {value}").map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let fields = session.query_models(timeout)?;
    if as_json && !args.watch {
        let items: Vec<_> = fields
            .iter()
            .map(|f| {
                json!({
                    "slot": f.slot,
                    "field_idx": f.field_idx,
                    "kind": f.kind,
                    "value": f.value,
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

    for f in &fields {
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({ "slot": f.slot, "field_idx": f.field_idx, "kind": f.kind, "value": f.value })
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(
                io_ctx.out,
                "{}.{} ({}) = {}",
                f.slot, f.field_idx, f.kind, f.value
            )
            .map_err(|e| e.to_string())?;
        }
    }

    if args.watch {
        let start = Instant::now();
        let limit = parse_duration_secs(args.duration)?;
        let mut batch = Vec::new();
        loop {
            if let Some(d) = limit
                && start.elapsed() >= d
            {
                break;
            }
            let wait = limit
                .map(|d| {
                    d.saturating_sub(start.elapsed())
                        .min(Duration::from_millis(100))
                })
                .unwrap_or(Duration::from_millis(100));
            batch.clear();
            session.poll_events(wait, &mut batch)?;
            for ev in batch.drain(..) {
                if let LiveStreamEvent::ModelDelta(f) = ev {
                    if as_json {
                        writeln!(
                            io_ctx.out,
                            "{}",
                            json!({ "slot": f.slot, "field_idx": f.field_idx, "kind": f.kind, "value": f.value })
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        writeln!(
                            io_ctx.out,
                            "{}.{} ({}) = {}",
                            f.slot, f.field_idx, f.kind, f.value
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    let _ = io_ctx.out.flush();
                }
            }
        }
    }
    Ok(())
}
