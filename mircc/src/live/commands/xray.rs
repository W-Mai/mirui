//! `xray` subcommand: toggle the on-device 2D X-Ray layout overlay.

use mirui_live::wire::{XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XRAY_FLAG_SHOW_PADDING, XrayState};
use serde_json::json;

use super::LiveIo;
use crate::live::args::OnOff;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    mode: OnOff,
    all: bool,
    padding: bool,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let enabled = mode == OnOff::On;
    let mut flags = 0u8;
    if enabled {
        flags |= XRAY_FLAG_ENABLED;
        if all {
            flags |= XRAY_FLAG_ALL_BOXES;
        }
        if padding {
            flags |= XRAY_FLAG_SHOW_PADDING;
        }
    }
    let state = XrayState {
        flags,
        ..XrayState::empty()
    };
    session.set_xray(&state)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "enabled": enabled, "all": all, "padding": padding })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "X-Ray -> {}",
            if enabled { "on" } else { "off" }
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
