//! `crash` subcommand: fetch or clear the persisted panic / crash report.

use std::time::Duration;

use serde_json::json;

use super::LiveIo;
use crate::live::args::CrashArgs;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &CrashArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let report = session.query_crash(timeout)?;
    let cleared = if args.clear {
        session.clear_crash(timeout)?;
        true
    } else {
        false
    };

    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&json!({
                "has_crash": report.is_some(),
                "report": report,
                "cleared": cleared,
            }))
            .map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    match report {
        Some(text) => {
            writeln!(io_ctx.out, "{text}").map_err(|e| e.to_string())?;
        }
        None => {
            writeln!(io_ctx.out, "(no crash report stored)").map_err(|e| e.to_string())?;
        }
    }
    if cleared {
        writeln!(io_ctx.out, "cleared persisted crash log").map_err(|e| e.to_string())?;
    }
    Ok(())
}
