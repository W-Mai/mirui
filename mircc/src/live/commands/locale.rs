//! `locale` subcommand: switch the target device's active BCP-47 locale tag.

use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    tag: &str,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    session.set_locale(tag)?;
    if as_json {
        writeln!(io_ctx.out, "{}", json!({ "ok": true, "locale": tag }))
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Locale -> {tag}").map_err(|e| e.to_string())?;
    }
    Ok(())
}
