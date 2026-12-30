//! `playback` subcommand: pause/resume device animations or set playback speed.

use serde_json::json;

use super::LiveIo;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    pause: bool,
    resume: bool,
    scale: f32,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    if !scale.is_finite() || !(0.0..=4.0).contains(&scale) {
        return Err(format!(
            "playback scale must be between 0.0 and 4.0, got `{scale}`"
        ));
    }
    let paused = pause && !resume;
    session.set_playback(paused, scale)?;
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({ "ok": true, "paused": paused, "scale": scale })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "Playback -> {} ({scale:.2}x)",
            if paused { "paused" } else { "playing" }
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
