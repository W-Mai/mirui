//! `caps` subcommand: list installed native namespaces and callable ID counts.

use std::time::Duration;

use mirui_live::manifest::{CallSet, DeviceManifest};
use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let bytes = session.query_caps(timeout)?;
    let manifest = DeviceManifest::decode(&bytes)
        .ok_or_else(|| "invalid native capability manifest payload".to_string())?;
    if as_json {
        let apis: Vec<_> = manifest
            .apis
            .iter()
            .map(|api| {
                let (call_mode, call_count) = match &api.calls {
                    CallSet::Dense(n) => ("dense", *n as usize),
                    CallSet::Selected(ids) => ("selected", ids.len()),
                };
                json!({
                    "namespace": api.namespace,
                    "version": api.version,
                    "fingerprint": format!("0x{:016x}", api.fingerprint),
                    "has_desc": api.has_desc(),
                    "call_mode": call_mode,
                    "call_count": call_count,
                    "component_count": api.component_ids.len(),
                })
            })
            .collect();
        let payload = json!({
            "projective": manifest.projective,
            "apis": apis,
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
        "Projective  {}",
        match manifest.projective {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unspecified",
        }
    )
    .map_err(|e| e.to_string())?;
    for api in &manifest.apis {
        let call_count = match &api.calls {
            CallSet::Dense(n) => *n as usize,
            CallSet::Selected(ids) => ids.len(),
        };
        let desc = if api.has_desc() { " [.mrapi]" } else { "" };
        writeln!(
            io_ctx.out,
            "  {:<20} v{:<3} 0x{:016x}  {} calls, {} components{desc}",
            api.namespace,
            api.version,
            api.fingerprint,
            call_count,
            api.component_ids.len()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
