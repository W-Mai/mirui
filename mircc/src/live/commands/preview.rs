//! `preview` subcommand: switch active `#[preview]` entry on the device.

use std::time::Duration;

use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    index: u16,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.select_preview(index, timeout)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "preview_idx": index })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Selected preview #{index}").map_err(|e| e.to_string())?;
    }
    Ok(())
}
