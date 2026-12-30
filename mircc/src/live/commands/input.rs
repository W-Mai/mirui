//! `input` subcommand: inject pointer tap or interpolated drag gestures.

use std::time::Duration;

use mirui_live::wire::PointerEventKind;
use serde_json::json;

use super::LiveIo;
use crate::live::args::InputAction;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    action: &InputAction,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    match action {
        InputAction::Tap { x, y, hold_ms } => {
            session.send_pointer(PointerEventKind::Down, *x, *y)?;
            if *hold_ms > 0 {
                std::thread::sleep(Duration::from_millis(*hold_ms));
            }
            session.send_pointer(PointerEventKind::Up, *x, *y)?;
            if as_json {
                writeln!(
                    io_ctx.out,
                    "{}",
                    json!({ "ok": true, "kind": "tap", "x": x, "y": y, "hold_ms": hold_ms })
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(io_ctx.out, "Tapped ({x}, {y})").map_err(|e| e.to_string())?;
            }
        }
        InputAction::Drag {
            x0,
            y0,
            x1,
            y1,
            steps,
            duration_ms,
        } => {
            let n = (*steps).max(1);
            let step_delay = Duration::from_millis(*duration_ms / u64::from(n));
            session.send_pointer(PointerEventKind::Down, *x0, *y0)?;
            for i in 1..=n {
                if !step_delay.is_zero() {
                    std::thread::sleep(step_delay);
                }
                let dx = i32::from(*x1) - i32::from(*x0);
                let dy = i32::from(*y1) - i32::from(*y0);
                let x = (i32::from(*x0) + (dx * i32::from(i)) / i32::from(n)) as i16;
                let y = (i32::from(*y0) + (dy * i32::from(i)) / i32::from(n)) as i16;
                session.send_pointer(PointerEventKind::Move, x, y)?;
            }
            session.send_pointer(PointerEventKind::Up, *x1, *y1)?;
            if as_json {
                writeln!(
                    io_ctx.out,
                    "{}",
                    json!({ "ok": true, "kind": "drag", "from": [x0, y0], "to": [x1, y1], "steps": n })
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(
                    io_ctx.out,
                    "Dragged ({x0}, {y0}) -> ({x1}, {y1}) in {n} steps"
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}
