use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{Canvas, Text};

use crate::control::FlightDeck;

const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const STEP_SAMPLES: i32 = 22;

const SCOPE_WELL: StylePreset = style! {
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 7,
};

#[component]
pub struct PidScopeCanvas;

#[system(order = Animation, export)]
pub fn paint_pid_scope(
    state: model!(FlightDeck),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with PidScopeCanvas;),
) {
    let kp = state.kp();
    let ki = state.ki();
    let kd = state.kd();
    let gust = state.gust();
    let cursor_idx = (state.phase() * STEP_SAMPLES) / 360;

    let surface = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);
    let accent = theme.resolve(ACCENT);
    let safe = theme.resolve(SAFE_COLOR);
    let warn = theme.resolve(WARN_COLOR);
    let ink = theme.resolve(ColorToken::OnSurface);

    for (mut canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        canvas.clear();
        if w < 12 || h < 20 {
            continue;
        }

        let pad_x = (w / 6).min(8.into());
        let pad_top = (h / 6).min(8.into());
        let bar_h = (h / 3).min(16.into());
        let plot_w = w - pad_x * 2;
        let base_y = h - bar_h - pad_top;
        let plot_h = base_y - pad_top;
        let target_y = base_y - plot_h * Fixed::from(0.656); // 30 deg setpoint

        canvas.fill_rounded_rect(0, 0, w, h, 6, surface);

        // Avionics oscilloscope graticule (horizontal levels + vertical time ticks)
        let mid_y = base_y - plot_h * Fixed::from(0.328);
        let q1_x = pad_x + plot_w / 4;
        let q2_x = pad_x + plot_w / 2;
        let q3_x = pad_x + (plot_w * 3) / 4;
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(q1_x, pad_top, q1_x, base_y, 1, outline);
        canvas.line(q2_x, pad_top, q2_x, base_y, 1, outline);
        canvas.line(q3_x, pad_top, q3_x, base_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Exact Inner Roll PID step response (0 -> 30 deg, derivative-on-measurement -Kd * rate)
        let dt: Fixed = 0.18.into();
        let damp: Fixed = 0.055.into();
        let y_min: Fixed = (-0.15).into();
        let y_max: Fixed = 1.8.into();
        let over_mark: Fixed = 1.11.into();
        let mut y = Fixed::ZERO;
        let mut rate = Fixed::ZERO;
        let mut integ = Fixed::ZERO;
        let mut prev_x = pad_x;
        let mut prev_py = base_y;
        let inv_span = plot_w / (STEP_SAMPLES - 1);
        let scale_y = plot_h * Fixed::from(0.656);

        for i in 0..STEP_SAMPLES {
            let x = pad_x + inv_span * i;
            let err = Fixed::ONE - y;
            integ = (integ + err * dt).clamp((-2).into(), 2.into());
            let disturb = if i == 10 {
                gust.abs() / 140
            } else {
                Fixed::ZERO
            };
            let u = kp * err + ki * integ - kd * rate - disturb;
            rate = (rate + (u - damp * rate) * dt).clamp((-14).into(), 14.into());
            y = (y + rate * dt).clamp(y_min, y_max);

            let py = (base_y - y * scale_y).clamp(pad_top, base_y);
            if i > 0 {
                let col = if y > over_mark { warn } else { accent };
                canvas.line(prev_x, prev_py, x, py, 2, col);
            }
            if i == cursor_idx {
                canvas.line(x, pad_top, x, base_y, 1, outline);
                canvas.fill_circle(x, py, 3, ink);
                canvas.fill_circle(x, py, 2, accent);
            }
            prev_x = x;
            prev_py = py;
        }

        // Live Bank Angle Tracker (-60 deg .. 0 .. +60 deg): green = CMD, dot = ACTUAL roll
        let bar_y = h - bar_h / 2 - Fixed::from(2);
        let center_x = pad_x + plot_w / 2;
        let half_w = plot_w / 2;
        let tick_half: Fixed = 4.into();
        canvas.line(pad_x, bar_y, w - pad_x, bar_y, 2, outline);
        canvas.line(
            center_x,
            bar_y - tick_half,
            center_x,
            bar_y + tick_half,
            1,
            outline,
        );

        let cmd_px = (center_x + (state.target_roll() * half_w) / 60).clamp(pad_x, w - pad_x);
        let act_px = (center_x + (state.roll() * half_w) / 60).clamp(pad_x, w - pad_x);
        let bank_err = (state.target_roll() - state.roll()).abs();
        let err_col = if bank_err > 14 { warn } else { accent };
        canvas.line(cmd_px, bar_y, act_px, bar_y, 3, err_col);
        canvas.fill_circle(cmd_px, bar_y, 3, safe);
        canvas.fill_circle(act_px, bar_y, 4, ink);
        canvas.fill_circle(act_px, bar_y, 2, err_col);
    }
}

/// Reusable Roll PID step-response oscilloscope panel.
#[compose(export)]
pub fn scope_card(state: model!(FlightDeck)) -> Entity {
    ui! {
        Column (
            style: SCOPE_WELL,
            container: true,
            height: Dimension::FULL,
            grow: 1,
            padding: 6,
            gap: 4
        ) {
            Row (
                visible: @(width, height) { width >= 158 && height >= 88 },
                width: Dimension::FULL,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "ROLL STEP 0->30d")
                Text (
                    capacity: 10,
                    font_size: 9,
                    text_color: ${ if state.is_oscillating() { WARN_COLOR } else { SAFE_COLOR } },
                    ${ if state.is_oscillating() { "UNDERDAMP" } else { "STABLE" } }
                )
            }
            Canvas (id: "pid_scope", width: Dimension::FULL, grow: 1) [
                PidScopeCanvas,
            ]
        }
    }
}

// Per-file #[preview]: opening `scope.rs` in Studio isolates just the PID oscilloscope!
#[preview(name = "Roll Scope · Dark", size = (320, 200), theme = "dark")]
#[preview(name = "Roll Scope · Light", size = (320, 200), theme = "light")]
pub fn scope_preview(state: model!(FlightDeck)) -> Entity {
    ui! {
        Column (frame: Dimension::FULL, padding: 4, bg_color: ColorToken::Surface) {
            scope_card (state)
        }
    }
}
