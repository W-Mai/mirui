//! `node` subcommand: inspect detailed style, flags, scroll, and text for one entity.

use std::time::Duration;

use mirui_live::wire::{
    NODE_FLAG_CLIP, NODE_FLAG_DISABLED, NODE_FLAG_FOCUSED, NODE_FLAG_FOLLOW_CONTOUR,
    NODE_FLAG_HOVERED, NODE_FLAG_IGNORE_SAFE_AREA, NODE_FLAG_PRESSED,
};
use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

fn node_kind_label(kind: u8) -> &'static str {
    match kind {
        0 => "Container",
        1 => "Text",
        2 => "Interactive",
        3 => "Canvas",
        _ => "Widget",
    }
}

fn node_flag_names(flags: u16) -> Vec<&'static str> {
    const MAP: &[(u16, &str)] = &[
        (NODE_FLAG_CLIP, "clip"),
        (NODE_FLAG_IGNORE_SAFE_AREA, "ignore_safe_area"),
        (NODE_FLAG_FOLLOW_CONTOUR, "follow_contour"),
        (NODE_FLAG_HOVERED, "hovered"),
        (NODE_FLAG_PRESSED, "pressed"),
        (NODE_FLAG_DISABLED, "disabled"),
        (NODE_FLAG_FOCUSED, "focused"),
    ];
    MAP.iter()
        .filter(|(bit, _)| (flags & *bit) != 0)
        .map(|(_, name)| *name)
        .collect()
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    entity_id: u32,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let d = session.query_node(entity_id, timeout)?;
    let flags = node_flag_names(d.flags);
    let bg_hex = format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        d.bg_rgba[0], d.bg_rgba[1], d.bg_rgba[2], d.bg_rgba[3]
    );
    if as_json {
        let payload = json!({
            "entity_id": d.entity_id,
            "parent_id": d.parent_id,
            "kind": node_kind_label(d.kind),
            "kind_code": d.kind,
            "named_id": d.named_id,
            "rect": { "x": d.rect.x, "y": d.rect.y, "w": d.rect.w, "h": d.rect.h },
            "pad": d.pad,
            "border_radius": d.border_radius,
            "bg_rgba": d.bg_rgba,
            "bg_hex": bg_hex,
            "opacity": d.opacity,
            "flags_bits": d.flags,
            "flags": flags,
            "scroll": [d.scroll_x, d.scroll_y],
            "text": d.text_snippet,
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let id_suffix = if d.named_id.is_empty() {
        String::new()
    } else {
        format!("  id=\"{}\"", d.named_id)
    };
    writeln!(
        io_ctx.out,
        "Entity      #{} (parent #{}, {}){id_suffix}",
        d.entity_id,
        d.parent_id,
        node_kind_label(d.kind)
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Rect        x={} y={} w={} h={}  pad={:?}  radius={}",
        d.rect.x, d.rect.y, d.rect.w, d.rect.h, d.pad, d.border_radius
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Style       bg={bg_hex}  opacity={}  scroll=({}, {})",
        d.opacity, d.scroll_x, d.scroll_y
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Flags       {}",
        if flags.is_empty() {
            "(none)".to_string()
        } else {
            flags.join(", ")
        }
    )
    .map_err(|e| e.to_string())?;
    if !d.text_snippet.is_empty() {
        writeln!(io_ctx.out, "Text        {:?}", d.text_snippet).map_err(|e| e.to_string())?;
    }
    Ok(())
}
