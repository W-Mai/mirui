//! `info` subcommand: print device display, caps, heap, and active `.mirx` digest.

use serde_json::json;

use super::LiveIo;
use super::parse::caps_names;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &dyn LiveSession,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let info = session.device_info();
    let cap_list = caps_names(info.caps);
    let scale = f64::from(info.scale_q8) / 256.0;
    if as_json {
        let payload = json!({
            "transport": session.transport_label(),
            "device_name": info.device_name,
            "session": info.session,
            "proto_version": info.proto_version,
            "viewport": [info.viewport_w, info.viewport_h],
            "scale_q8": info.scale_q8,
            "scale": scale,
            "color_format": info.color_format.label(),
            "rotation": info.rotation,
            "safe_insets": info.safe_insets,
            "screen_insets": info.screen_insets,
            "screen_radius": info.screen_radius,
            "shell": info.shell.map(|s| json!({
                "kind": s.kind as u8,
                "bezel_insets": s.bezel_insets,
                "housing_radius": s.housing_radius,
                "ring_width": s.ring_width,
                "housing_rgba": s.housing_rgba,
                "accent_rgba": s.accent_rgba,
                "fittings": s.fittings.0,
            })),
            "max_frame": info.max_frame,
            "max_chunk": info.max_chunk,
            "max_module_bytes": info.max_module_bytes,
            "window_size": info.window_size,
            "caps_bits": info.caps.0,
            "caps": cap_list,
            "free_heap": info.free_heap,
            "active_mirx_len": info.active_mirx_len,
            "active_mirx_crc32": format!("0x{:08x}", info.active_mirx_crc32),
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    writeln!(io_ctx.out, "Device      {}", info.device_name).map_err(|e| e.to_string())?;
    writeln!(io_ctx.out, "Transport   {}", session.transport_label()).map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Display     {}x{} @ {:.2}x, {}, rot={}",
        info.viewport_w,
        info.viewport_h,
        scale,
        info.color_format.label(),
        info.rotation
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "SafeArea    safe={:?} screen={:?} radius={}",
        info.safe_insets, info.screen_insets, info.screen_radius
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Link        proto=v{} frame={}B chunk={}B win={} max_mod={}B",
        info.proto_version, info.max_frame, info.max_chunk, info.window_size, info.max_module_bytes
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        io_ctx.out,
        "Heap        {} B ({:.1} KiB)",
        info.free_heap,
        f64::from(info.free_heap) / 1024.0
    )
    .map_err(|e| e.to_string())?;
    if info.active_mirx_len > 0 {
        writeln!(
            io_ctx.out,
            "ActiveMirx  {} B (crc32c=0x{:08x})",
            info.active_mirx_len, info.active_mirx_crc32
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "ActiveMirx  (none)").map_err(|e| e.to_string())?;
    }
    writeln!(io_ctx.out, "Caps        {}", cap_list.join(", ")).map_err(|e| e.to_string())?;
    Ok(())
}
