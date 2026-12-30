//! JSON parsers for Studio Bridge WebSocket frames (`welcome`, `telemetry`,
//! `model_delta`, `layout_snapshot`, `display_changed`, `log`, `render_status`).

use mirui_live::host::{DeviceInfo, DeviceLayoutSnapshot};
use mirui_live::wire::{
    Caps, DeviceDisplay, DeviceLayoutNode, DeviceShell, RuntimeMode, ShellFittings, ShellKind,
    WireColorFormat, XrayRect,
};
use serde_json::Value;

use super::{LiveStreamEvent, ModelFieldEvent};

pub(super) fn parse_u16_quad(val: Option<&Value>) -> [u16; 4] {
    let mut out = [0u16; 4];
    if let Some(arr) = val.and_then(|v| v.as_array()) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_u64().unwrap_or(0).min(u64::from(u16::MAX)) as u16;
        }
    }
    out
}

pub(super) fn parse_u8_quad(val: Option<&Value>) -> [u8; 4] {
    let mut out = [0u8; 4];
    if let Some(arr) = val.and_then(|v| v.as_array()) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_u64().unwrap_or(0).min(u64::from(u8::MAX)) as u8;
        }
    }
    out
}

pub(super) fn parse_welcome_json(v: &Value) -> Result<DeviceInfo, String> {
    let color_raw = v.get("color_format").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
    let color_format = WireColorFormat::from_u8(color_raw).unwrap_or(WireColorFormat::Rgba8888);
    let shell = v.get("shell").and_then(|s| s.as_object()).map(|obj| {
        let kind_raw = obj.get("kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        DeviceShell {
            kind: ShellKind::from_u8(kind_raw).unwrap_or(ShellKind::None),
            bezel_insets: parse_u16_quad(obj.get("bezel_insets")),
            housing_radius: obj
                .get("housing_radius")
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u16,
            ring_width: obj.get("ring_width").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
            housing_rgba: parse_u8_quad(obj.get("housing_rgba")),
            accent_rgba: parse_u8_quad(obj.get("accent_rgba")),
            fittings: ShellFittings(
                obj.get("fittings").and_then(|x| x.as_u64()).unwrap_or(0) as u16
            ),
        }
    });
    Ok(DeviceInfo {
        session: v.get("session").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        proto_version: v
            .get("proto_version")
            .and_then(|x| x.as_u64())
            .unwrap_or(u64::from(mirui_live::wire::PROTOCOL_VERSION)) as u8,
        viewport_w: v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        viewport_h: v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        max_frame: v.get("max_frame").and_then(|x| x.as_u64()).unwrap_or(300) as u16,
        max_chunk: v.get("max_chunk").and_then(|x| x.as_u64()).unwrap_or(224) as u16,
        max_module_bytes: v
            .get("max_module_bytes")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        window_size: v.get("window_size").and_then(|x| x.as_u64()).unwrap_or(1) as u8,
        caps: Caps(v.get("caps").and_then(|x| x.as_u64()).unwrap_or(0) as u32),
        free_heap: v.get("free_heap").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        device_name: v
            .get("device_name")
            .and_then(|x| x.as_str())
            .unwrap_or("Unknown")
            .to_string(),
        scale_q8: v.get("scale_q8").and_then(|x| x.as_u64()).unwrap_or(256) as u16,
        color_format,
        rotation: v.get("rotation").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
        safe_insets: parse_u16_quad(v.get("safe_insets")),
        screen_radius: v.get("screen_radius").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        screen_insets: parse_u16_quad(v.get("screen_insets")),
        shell,
        active_mirx_len: v
            .get("active_mirx_len")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        active_mirx_crc32: v
            .get("active_mirx_crc32")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        runtime_mode: v
            .get("runtime_mode")
            .and_then(|x| x.as_u64())
            .and_then(|m| RuntimeMode::from_u8(m as u8))
            .unwrap_or(RuntimeMode::Mrvm),
        fw_version: v
            .get("fw_version")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        fw_build: v
            .get("fw_build")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

pub(super) fn parse_layout_snapshot_json(v: &Value) -> DeviceLayoutSnapshot {
    let viewport_w = v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
    let viewport_h = v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
    let mut nodes = Vec::new();
    if let Some(arr) = v.get("nodes").and_then(|x| x.as_array()) {
        for n in arr {
            nodes.push(DeviceLayoutNode {
                entity_id: n.get("entity_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                parent_id: n.get("parent_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                rect: XrayRect {
                    x: n.get("x").and_then(|x| x.as_i64()).unwrap_or(0) as i16,
                    y: n.get("y").and_then(|x| x.as_i64()).unwrap_or(0) as i16,
                    w: n.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                    h: n.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                },
                pad: parse_u8_quad(n.get("pad")),
                kind: n.get("kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
            });
        }
    }
    DeviceLayoutSnapshot {
        viewport_w,
        viewport_h,
        nodes,
    }
}

pub(super) fn bridge_disconnect_error(v: &Value) -> Option<String> {
    match v.get("type").and_then(|t| t.as_str()) {
        Some("serial_status") if v.get("connected").and_then(|c| c.as_bool()) == Some(false) => {
            let reason = v
                .get("error")
                .and_then(|e| e.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("device not connected");
            Some(reason.to_string())
        }
        Some("disconnected") => {
            let reason = v
                .get("error")
                .and_then(|e| e.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("device disconnected");
            Some(reason.to_string())
        }
        _ => None,
    }
}

pub(super) fn parse_stream_json(v: &Value) -> Option<LiveStreamEvent> {
    match v.get("type").and_then(|t| t.as_str())? {
        "log" => Some(LiveStreamEvent::Log {
            level: v.get("level").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
            msg: v.get("msg").and_then(|x| x.as_str())?.to_string(),
        }),
        "telemetry" => Some(LiveStreamEvent::Telemetry {
            free_heap: v.get("free_heap").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            fps_x10: (v.get("fps").and_then(|x| x.as_f64()).unwrap_or(0.0) * 10.0).round() as u16,
            reloads: v.get("reloads").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
            last_frame_us: v.get("last_frame_us").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            mirx_bytes: v.get("mirx_bytes").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            xray_on: v.get("xray_on").and_then(|x| x.as_bool()).unwrap_or(false),
        }),
        "model_delta" => Some(LiveStreamEvent::ModelDelta(ModelFieldEvent {
            slot: v.get("slot").and_then(|x| x.as_u64())? as u32,
            field_idx: v.get("field_idx").and_then(|x| x.as_u64())? as u16,
            kind: v
                .get("kind")
                .and_then(|x| x.as_str())
                .unwrap_or("Str")
                .to_string(),
            value: v.get("value").cloned().unwrap_or(Value::Null),
        })),
        "render_status" => Some(LiveStreamEvent::RenderStatus {
            error: v.get("error").and_then(|x| x.as_str()).map(String::from),
        }),
        "display_changed" => {
            let color_raw = v.get("color_format").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            Some(LiveStreamEvent::DisplayChanged(DeviceDisplay {
                logical_w: v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                logical_h: v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                scale_q8: v.get("scale_q8").and_then(|x| x.as_u64()).unwrap_or(256) as u16,
                color_format: WireColorFormat::from_u8(color_raw)
                    .unwrap_or(WireColorFormat::Rgba8888),
                rotation: v.get("rotation").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                safe_insets: parse_u16_quad(v.get("safe_insets")),
                screen_radius: v.get("screen_radius").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                screen_insets: parse_u16_quad(v.get("screen_insets")),
            }))
        }
        _ => None,
    }
}
