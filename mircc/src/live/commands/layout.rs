//! `layout` subcommand: capture and print the live hardware ECS layout snapshot.

use std::time::Duration;

use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let snap = session.query_layout(timeout)?;
    if as_json {
        let payload = json!({
            "viewport": [snap.viewport_w, snap.viewport_h],
            "nodes": snap.nodes.iter().map(|n| json!({
                "entity_id": n.entity_id,
                "parent_id": n.parent_id,
                "x": n.rect.x,
                "y": n.rect.y,
                "w": n.rect.w,
                "h": n.rect.h,
                "pad": n.pad,
                "kind": n.kind,
            })).collect::<Vec<_>>(),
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
        "Viewport {}x{} ({} nodes)",
        snap.viewport_w,
        snap.viewport_h,
        snap.nodes.len()
    )
    .map_err(|e| e.to_string())?;
    for node in &snap.nodes {
        writeln!(
            io_ctx.out,
            "  #{:<4} parent=#{:<4} kind={} rect=({},{}) {}x{} pad={:?}",
            node.entity_id,
            node.parent_id,
            node.kind,
            node.rect.x,
            node.rect.y,
            node.rect.w,
            node.rect.h,
            node.pad
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
