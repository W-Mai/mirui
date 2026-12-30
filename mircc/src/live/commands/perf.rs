//! `perf` subcommand: query live frame timings, rolling `FrameStats`, ECS counts, and caches.

use std::time::Duration;

use mirui_live::host::OwnedPerfSnapshot;
use serde_json::{Value, json};

use super::LiveIo;
use crate::live::args::PerfArgs;
use crate::live::session::LiveSession;

const PHASE_NAMES: [&str; 6] = ["input", "systems", "layout", "render", "flush", "seed_prev"];

pub(crate) fn perf_to_json(snap: &OwnedPerfSnapshot) -> Value {
    let mut phases = serde_json::Map::new();
    for (i, name) in PHASE_NAMES.iter().enumerate() {
        if (snap.phase_mask & (1u8 << i)) != 0 {
            phases.insert((*name).to_string(), json!(snap.phase_us[i]));
        }
    }
    let est_fps = if snap.avg_us > 0 {
        1_000_000.0 / f64::from(snap.avg_us)
    } else {
        0.0
    };
    let caches: Vec<Value> = snap
        .caches
        .iter()
        .map(|c| {
            let total = u64::from(c.hits) + u64::from(c.misses);
            let hit_pct = if total > 0 {
                (f64::from(c.hits) * 100.0) / (total as f64)
            } else {
                0.0
            };
            json!({
                "name": c.name,
                "len": c.len,
                "max_size": c.max_size,
                "hits": c.hits,
                "misses": c.misses,
                "hit_rate_pct": (hit_pct * 10.0).round() / 10.0,
            })
        })
        .collect();
    json!({
        "phases_us": phases,
        "stats": {
            "count": snap.stats_count,
            "avg_us": snap.avg_us,
            "min_us": snap.min_us,
            "max_us": snap.max_us,
            "p99_us": snap.p99_us,
            "jitter_us": snap.jitter_us,
            "est_fps": (est_fps * 10.0).round() / 10.0,
        },
        "ecs": {
            "entity_count": snap.entity_count,
            "layout_nodes": snap.layout_nodes,
        },
        "free_heap": snap.free_heap,
        "has_render_error": snap.has_render_error,
        "caches": caches,
    })
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &PerfArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let snap = session.query_perf(args.reset, timeout)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&perf_to_json(&snap)).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let fps_str = if snap.avg_us > 0 {
        format!("{:.1} FPS", 1_000_000.0 / f64::from(snap.avg_us))
    } else {
        "n/a".to_string()
    };
    writeln!(
        io_ctx.out,
        "Frames      n={}  avg={}us ({fps_str})  min={}us  p99={}us  max={}us  jitter={}us",
        snap.stats_count, snap.avg_us, snap.min_us, snap.p99_us, snap.max_us, snap.jitter_us
    )
    .map_err(|e| e.to_string())?;

    let mut phase_parts = Vec::new();
    for (i, name) in PHASE_NAMES.iter().enumerate() {
        if (snap.phase_mask & (1u8 << i)) != 0 {
            phase_parts.push(format!("{name}={}us", snap.phase_us[i]));
        }
    }
    if !phase_parts.is_empty() {
        writeln!(io_ctx.out, "Phases      {}", phase_parts.join("  "))
            .map_err(|e| e.to_string())?;
    }
    writeln!(
        io_ctx.out,
        "ECS         entities={}  layout_nodes={}  heap={} B ({:.1} KiB)  render_err={}",
        snap.entity_count,
        snap.layout_nodes,
        snap.free_heap,
        f64::from(snap.free_heap) / 1024.0,
        if snap.has_render_error { "YES" } else { "no" }
    )
    .map_err(|e| e.to_string())?;

    if !snap.caches.is_empty() {
        writeln!(io_ctx.out, "Caches:").map_err(|e| e.to_string())?;
        for c in &snap.caches {
            let total = u64::from(c.hits) + u64::from(c.misses);
            let pct = if total > 0 {
                (f64::from(c.hits) * 100.0) / (total as f64)
            } else {
                0.0
            };
            let max_s = if c.max_size == 0 {
                "unbound".to_string()
            } else {
                c.max_size.to_string()
            };
            writeln!(
                io_ctx.out,
                "  {:<18} len={:<6} max={:<8} hits={:<7} misses={:<7} ({:.1}%)",
                c.name, c.len, max_s, c.hits, c.misses, pct
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
