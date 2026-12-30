//! `pin` and `unpin` subcommands: persist or clear standalone device storage.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::{LiveIo, upload};
use crate::live::args::{PinArgs, UploadArgs};
use crate::live::session::LiveSession;

pub(super) fn run_pin(
    session: &mut dyn LiveSession,
    args: &PinArgs,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if let Some(input) = &args.input {
        let upload_args = UploadArgs {
            input: input.clone(),
            preview: args.preview,
            theme: args.theme.clone(),
            dark: args.dark,
            light: args.light,
            pin: true,
            full: args.full,
            apis: args.apis.clone(),
            icu: args.icu.clone(),
            cache_dir: args.cache_dir.clone(),
            offline: args.offline,
        };
        return upload::run(session, &upload_args, cache_root, timeout, as_json, io_ctx);
    }

    let bytes = session.pin_module(true, timeout.max(Duration::from_secs(6)))?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "pinned": true, "bytes": bytes })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Pinned active module ({bytes} B)").map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn run_unpin(
    session: &mut dyn LiveSession,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let _ = session.pin_module(false, timeout.max(Duration::from_secs(6)))?;
    if as_json {
        writeln!(io_ctx.out, "{}", json!({ "ok": true, "pinned": false }))
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Cleared pinned module").map_err(|e| e.to_string())?;
    }
    Ok(())
}
