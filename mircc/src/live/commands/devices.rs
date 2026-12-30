//! `devices` subcommand: scan serial ports and probe a local Studio Bridge.

use std::time::Duration;

use mirui_live::host::find_serial_ports;
use serde_json::json;

use super::LiveIo;
use crate::live::session::{DEFAULT_BRIDGE_WS_URL, probe_bridge};

pub(super) fn run(
    bridge_override: Option<&str>,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let ports = find_serial_ports();
    let bridge_url = bridge_override.unwrap_or(DEFAULT_BRIDGE_WS_URL);
    let bridge_info = probe_bridge(bridge_url, timeout.min(Duration::from_millis(800)));

    if as_json {
        let port_strings: Vec<String> = ports.iter().map(|p| p.display().to_string()).collect();
        let payload = json!({
            "serial_ports": port_strings,
            "bridge": bridge_info.as_ref().map(|info| json!({
                "url": bridge_url,
                "device_name": info.device_name,
                "viewport": [info.viewport_w, info.viewport_h],
                "scale": f64::from(info.scale_q8) / 256.0,
                "color_format": info.color_format.label(),
                "free_heap": info.free_heap,
            })),
        });
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    if let Some(info) = bridge_info {
        writeln!(
            io_ctx.out,
            "Bridge  {bridge_url}  {} ({}x{}@{}x, {})",
            info.device_name,
            info.viewport_w,
            info.viewport_h,
            f64::from(info.scale_q8) / 256.0,
            info.color_format.label(),
        )
        .map_err(|e| e.to_string())?;
    }
    if ports.is_empty() {
        writeln!(io_ctx.out, "Serial  (no ports found)").map_err(|e| e.to_string())?;
    } else {
        for p in ports {
            writeln!(io_ctx.out, "Serial  {}", p.display()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
