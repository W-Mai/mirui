//! `devices` subcommand: ADB-style discovery of serial ports and local Studio Bridges
//! with optional `--probe` fast `Hello` handshake for mode, display, and firmware metadata.

use std::time::Duration;

use serde_json::{Value, json};

use super::LiveIo;
use super::parse::caps_names;
use crate::live::args::DevicesArgs;
use crate::live::session::scan_devices;

pub(super) fn run(
    args: &DevicesArgs,
    bridge_override: Option<&str>,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let devices = scan_devices(bridge_override, args.probe, args.all, timeout);

    if as_json {
        let items: Vec<Value> = devices
            .iter()
            .map(|d| match &d.info {
                Some(info) => json!({
                    "target": d.target,
                    "transport": d.transport,
                    "probed": true,
                    "mode": info.runtime_mode.as_str(),
                    "device_name": info.device_name,
                    "viewport": [info.viewport_w, info.viewport_h],
                    "scale": f64::from(info.scale_q8) / 256.0,
                    "color_format": info.color_format.label(),
                    "fw_version": info.fw_version,
                    "fw_build": info.fw_build,
                    "free_heap": info.free_heap,
                    "caps": caps_names(info.caps),
                }),
                None => json!({
                    "target": d.target,
                    "transport": d.transport,
                    "probed": false,
                    "probe_error": d.probe_error,
                }),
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

    if devices.is_empty() {
        writeln!(io_ctx.out, "(no devices or serial ports found)").map_err(|e| e.to_string())?;
        return Ok(());
    }

    let any_probed = args.probe || devices.iter().any(|d| d.info.is_some());
    if any_probed {
        writeln!(
            io_ctx.out,
            "{:<38}  {:<7}  {:<5}  {:<18}  {:<16}  {:<10}  CAPS",
            "TARGET", "LINK", "MODE", "DEVICE", "DISPLAY", "FW"
        )
        .map_err(|e| e.to_string())?;
        for d in &devices {
            if let Some(info) = &d.info {
                let scale = f64::from(info.scale_q8) / 256.0;
                let disp = format!("{}x{}@{:.1}x", info.viewport_w, info.viewport_h, scale);
                let fw = if info.fw_version.is_empty() {
                    "-".to_string()
                } else {
                    info.fw_version.clone()
                };
                let caps = caps_names(info.caps);
                let cap_summary = if caps.len() <= 4 {
                    caps.join(",")
                } else {
                    format!("{},+{}", caps[..3].join(","), caps.len() - 3)
                };
                writeln!(
                    io_ctx.out,
                    "{:<38}  {:<7}  {:<5}  {:<18}  {:<16}  {:<10}  {}",
                    d.target,
                    d.transport,
                    info.runtime_mode.as_str(),
                    info.device_name,
                    disp,
                    fw,
                    cap_summary
                )
                .map_err(|e| e.to_string())?;
            } else {
                let status = d.probe_error.as_deref().unwrap_or("(unprobed)");
                writeln!(
                    io_ctx.out,
                    "{:<38}  {:<7}  {:<5}  {:<18}  {:<16}  {:<10}  -",
                    d.target, d.transport, "-", status, "-", "-"
                )
                .map_err(|e| e.to_string())?;
            }
        }
    } else {
        for d in &devices {
            writeln!(io_ctx.out, "{:<8}  {}", d.transport, d.target).map_err(|e| e.to_string())?;
        }
        writeln!(
            io_ctx.out,
            "(tip: pass `--probe` / `-l` to handshake and display mode, firmware, and geometry)"
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
