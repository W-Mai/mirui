//! `power` subcommand: switch the target device's power level.

use serde_json::json;

use super::LiveIo;
use crate::live::args::CliPowerLevel;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    level: CliPowerLevel,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.set_power_level(level.wire_u8())?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "power": level.label(), "level": level.wire_u8() })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Power level -> {}", level.label()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
