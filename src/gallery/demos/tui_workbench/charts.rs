//! 60 FPS `Canvas` telemetry waveform, donut gauges, latency histogram, and emblem animations.

use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::prelude::*;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::Canvas;

use super::data::{HISTOGRAM_BINS, WAVE_SAMPLES, WAVE_WINDOW_MS};
use super::state::{WorkbenchState, eval_signals, phase_deg};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChartKind {
    Waveform,
    Donuts,
    Histogram,
    Emblem,
}

#[crate::component]
#[derive(Clone, Copy)]
pub(crate) struct ChartStage {
    kind: ChartKind,
    painted_rev: u64,
}

impl ChartStage {
    pub(crate) const fn new(kind: ChartKind) -> Self {
        Self {
            kind,
            painted_rev: 0,
        }
    }
}

#[crate::system(order = Animation)]
pub(crate) fn tick_telemetry(dt: res!(DeltaTimeMs), state: model!(WorkbenchState)) {
    state.advance_telemetry(dt.0);
}

#[crate::system(order = Animation)]
pub(crate) fn paint_charts(
    state: model!(WorkbenchState),
    stages: query!(mut Canvas, mut ChartStage),
) {
    // Snapshot smooth telemetry once per frame (0 heap allocations, pure Q24.8 Fixed).
    let (
        active_tab,
        chart_rev,
        sim_t_ms,
        wall_t_ms,
        spikes,
        bins,
        cpu_smooth,
        mem_smooth,
        thresh,
        show_grid,
        show_net,
        alert,
    ) = state.read(|s| {
        (
            s.active_tab,
            s.chart_rev,
            s.sim_time_ms,
            s.wall_time_ms,
            s.spikes,
            s.latency_bins,
            s.cpu_smooth,
            s.mem_smooth,
            s.alert_threshold
                .clamp(Fixed::from_int(10), Fixed::from_int(95)),
            s.show_grid,
            s.show_net,
            s.alert_active,
        )
    });

    for (mut canvas, mut stage) in stages {
        let visible_tab = match stage.kind {
            ChartKind::Waveform | ChartKind::Donuts | ChartKind::Histogram => 0,
            ChartKind::Emblem => 1,
        };
        if active_tab != visible_tab || stage.painted_rev == chart_rev {
            continue;
        }
        stage.painted_rev = chart_rev;
        canvas.clear();
        match stage.kind {
            ChartKind::Waveform => {
                if show_grid {
                    // Clean dotted tick grid (15 light lines for fast 60 FPS even in debug builds).
                    let grid_col = ColorToken::Outline;
                    for y in [28, 52, 76] {
                        for col in 0..5 {
                            let x = 14 + col * 62;
                            canvas.line(x, y, x + 16, y, 1, grid_col);
                        }
                    }
                }
                // Interactive Alert Threshold horizontal marker (10 crisp red dashes).
                let y_scale = Fixed::from_ratio(84, 100);
                let y_base = Fixed::from_int(92);
                let ty = (y_base - thresh * y_scale).clamp(Fixed::from_int(8), y_base);
                for seg in 0..10 {
                    let tx = 8 + seg * 31;
                    canvas.line(
                        tx,
                        ty,
                        (tx + 15).min(314),
                        ty,
                        Fixed::from_ratio(3, 2),
                        ColorToken::Error,
                    );
                }

                let mut cpu_pts = [Fixed::ZERO; WAVE_SAMPLES];
                let mut net_pts = [Fixed::ZERO; WAVE_SAMPLES];
                let denom = (WAVE_SAMPLES - 1) as i64;
                for i in 0..WAVE_SAMPLES {
                    let sample_t_ms = sim_t_ms - ((denom - i as i64) * WAVE_WINDOW_MS) / denom;
                    let (c, n, _) = eval_signals(sample_t_ms, spikes);
                    cpu_pts[i] = c;
                    net_pts[i] = n;
                }

                let x_origin = Fixed::from_int(6);
                let step_x = Fixed::from_ratio(308, (WAVE_SAMPLES - 1) as i32);
                if show_net {
                    for i in 0..(WAVE_SAMPLES - 1) {
                        let x1 = x_origin + Fixed::from_int(i as i32) * step_x;
                        let y1 = y_base - net_pts[i] * y_scale;
                        let x2 = x_origin + Fixed::from_int((i + 1) as i32) * step_x;
                        let y2 = y_base - net_pts[i + 1] * y_scale;
                        canvas.line(x1, y1, x2, y2, Fixed::from_int(2), ColorToken::Secondary);
                    }
                }

                let cpu_color = if alert {
                    ColorToken::Error
                } else {
                    ColorToken::Primary
                };
                for i in 0..(WAVE_SAMPLES - 1) {
                    let x1 = x_origin + Fixed::from_int(i as i32) * step_x;
                    let y1 = y_base - cpu_pts[i] * y_scale;
                    let x2 = x_origin + Fixed::from_int((i + 1) as i32) * step_x;
                    let y2 = y_base - cpu_pts[i + 1] * y_scale;
                    canvas.line(x1, y1, x2, y2, Fixed::from_ratio(28, 10), cpu_color);
                }
            }
            ChartKind::Donuts => {
                let deg_per_pct = Fixed::from_ratio(36, 10);
                let cpu_sweep =
                    (cpu_smooth * deg_per_pct).clamp(Fixed::from_int(8), Fixed::from_int(359));
                let mem_sweep =
                    (mem_smooth * deg_per_pct).clamp(Fixed::from_int(8), Fixed::from_int(359));
                let pulse_r = Fixed::from_ratio(95, 10)
                    + Fixed::from_ratio(22, 10) * Fixed::sin_deg(phase_deg(wall_t_ms, 241, 0));
                let cpu_color = if alert {
                    ColorToken::Error
                } else {
                    ColorToken::Primary
                };
                // Left donut: CPU %
                canvas.arc(62, 50, 35, 0, 360, 11, ColorToken::Outline);
                canvas.arc(
                    62,
                    50,
                    35,
                    -90,
                    Fixed::from_int(-90) + cpu_sweep,
                    11,
                    cpu_color,
                );
                canvas.fill_circle(62, 50, pulse_r, ColorToken::Focus);
                // Right donut: MEM %
                canvas.arc(178, 50, 35, 0, 360, 11, ColorToken::Outline);
                canvas.arc(
                    178,
                    50,
                    35,
                    -90,
                    Fixed::from_int(-90) + mem_sweep,
                    11,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(178, 50, 10, ColorToken::Success);
            }
            ChartKind::Histogram => {
                let slot_w = Fixed::from_ratio(240, HISTOGRAM_BINS as i32);
                let bar_w = slot_w * Fixed::from_ratio(68, 100);
                let pad = (slot_w - bar_w) / Fixed::from_int(2);
                for (i, &val) in bins.iter().enumerate() {
                    let h = (val * Fixed::from_ratio(44, 100))
                        .clamp(Fixed::from_int(4), Fixed::from_int(44));
                    let x = Fixed::from_int(i as i32) * slot_w + pad;
                    let y = Fixed::from_int(46) - h;
                    let color = if i >= 6 {
                        ColorToken::Error
                    } else if i >= 4 {
                        ColorToken::Secondary
                    } else {
                        ColorToken::Primary
                    };
                    canvas.fill_rect(x, y, bar_w, h, color);
                }
            }
            ChartKind::Emblem => {
                let theta = phase_deg(wall_t_ms, 120, 0);
                let half_theta = phase_deg(wall_t_ms, 60, 0);
                let tilt = Fixed::from_int(36) + Fixed::from_int(8) * Fixed::sin_deg(half_theta);
                let mid_y = Fixed::from_int(50);
                canvas.line(
                    12,
                    mid_y + tilt,
                    228,
                    mid_y - tilt,
                    5,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(120, 50, 36, ColorToken::Primary);
                canvas.stroke_circle(120, 50, 36, 5, ColorToken::Focus);
                // Orbiting moon gliding smoothly along the tilted ring at 60 FPS.
                let phase = Fixed::cos_deg(theta);
                let mx = Fixed::from_int(120) + phase * Fixed::from_int(96);
                let my = mid_y - phase * tilt;
                canvas.fill_circle(mx, my, 9, ColorToken::Success);
            }
        }
    }
}
