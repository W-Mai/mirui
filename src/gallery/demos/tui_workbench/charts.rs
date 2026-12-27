//! 60 FPS `Canvas` telemetry waveform, donut gauges, latency histogram, and emblem animations.

use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::prelude::*;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::Canvas;

use super::data::{HISTOGRAM_BINS, WAVE_SAMPLES, WAVE_WINDOW_SEC};
use super::state::WorkbenchState;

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
    // Snapshot smooth telemetry once per frame (0 heap allocations).
    let (
        active_tab,
        chart_rev,
        sim_t,
        wall_t,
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
            s.sim_time_sec,
            s.wall_time_sec,
            s.spikes,
            s.latency_bins_f,
            s.cpu_smooth,
            s.mem_smooth,
            s.alert_threshold.to_f32().clamp(10.0, 95.0),
            s.show_grid,
            s.show_net,
            s.alert_active,
        )
    });

    let eval_at = |t: f64| -> (f32, f32) {
        let tf = t as f32;
        let mut spike = 0.0f32;
        for pulse in spikes {
            if pulse.amplitude > 0.1 {
                let dt = (t - pulse.time_sec) as f32;
                if dt.abs() < 2.2 {
                    spike += pulse.amplitude * libm::expf(-dt * dt * 3.8);
                }
            }
        }
        let cpu = (48.0
            + 20.0 * libm::sinf(tf * 1.15)
            + 11.0 * libm::cosf(tf * 2.6 + 0.7)
            + 5.0 * libm::sinf(tf * 4.3)
            + spike)
            .clamp(6.0, 98.0);
        let net = (32.0
            + 18.0 * libm::sinf(tf * 0.85 + 1.4)
            + 10.0 * libm::cosf(tf * 2.1)
            + spike * 0.42)
            .clamp(4.0, 95.0);
        (cpu, net)
    };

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
                let ty = (92.0 - thresh * 0.84).clamp(8.0, 92.0);
                for seg in 0..10 {
                    let tx = 8 + seg * 31;
                    canvas.line(
                        tx,
                        Fixed::from_f32(ty),
                        (tx + 15).min(314),
                        Fixed::from_f32(ty),
                        Fixed::from_f32(1.5),
                        ColorToken::Error,
                    );
                }

                let mut cpu_pts = [0.0f32; WAVE_SAMPLES];
                let mut net_pts = [0.0f32; WAVE_SAMPLES];
                for i in 0..WAVE_SAMPLES {
                    let frac = i as f64 / (WAVE_SAMPLES - 1) as f64;
                    let sample_t = sim_t - (1.0 - frac) * WAVE_WINDOW_SEC;
                    let (c, n) = eval_at(sample_t);
                    cpu_pts[i] = c;
                    net_pts[i] = n;
                }

                let step_x = 308.0 / (WAVE_SAMPLES - 1) as f32;
                if show_net {
                    for i in 0..(WAVE_SAMPLES - 1) {
                        let x1 = 6.0 + i as f32 * step_x;
                        let y1 = 92.0 - net_pts[i] * 0.84;
                        let x2 = 6.0 + (i + 1) as f32 * step_x;
                        let y2 = 92.0 - net_pts[i + 1] * 0.84;
                        canvas.line(
                            Fixed::from_f32(x1),
                            Fixed::from_f32(y1),
                            Fixed::from_f32(x2),
                            Fixed::from_f32(y2),
                            Fixed::from_f32(2.0),
                            ColorToken::Secondary,
                        );
                    }
                }

                let cpu_color = if alert {
                    ColorToken::Error
                } else {
                    ColorToken::Primary
                };
                for i in 0..(WAVE_SAMPLES - 1) {
                    let x1 = 6.0 + i as f32 * step_x;
                    let y1 = 92.0 - cpu_pts[i] * 0.84;
                    let x2 = 6.0 + (i + 1) as f32 * step_x;
                    let y2 = 92.0 - cpu_pts[i + 1] * 0.84;
                    canvas.line(
                        Fixed::from_f32(x1),
                        Fixed::from_f32(y1),
                        Fixed::from_f32(x2),
                        Fixed::from_f32(y2),
                        Fixed::from_f32(2.8),
                        cpu_color,
                    );
                }
            }
            ChartKind::Donuts => {
                let cpu_sweep = (cpu_smooth * 3.6).clamp(8.0, 359.0);
                let mem_sweep = (mem_smooth * 3.6).clamp(8.0, 359.0);
                let pulse_r = 9.5 + 2.2 * libm::sinf(wall_t as f32 * 4.2);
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
                    Fixed::from_f32(-90.0 + cpu_sweep),
                    11,
                    cpu_color,
                );
                canvas.fill_circle(62, 50, Fixed::from_f32(pulse_r), ColorToken::Focus);
                // Right donut: MEM %
                canvas.arc(178, 50, 35, 0, 360, 11, ColorToken::Outline);
                canvas.arc(
                    178,
                    50,
                    35,
                    -90,
                    Fixed::from_f32(-90.0 + mem_sweep),
                    11,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(178, 50, 10, ColorToken::Success);
            }
            ChartKind::Histogram => {
                let slot_w = 240.0 / HISTOGRAM_BINS as f32;
                let bar_w = slot_w * 0.68;
                let pad = (slot_w - bar_w) * 0.5;
                for (i, &val) in bins.iter().enumerate() {
                    let h = (val * 0.44).clamp(4.0, 44.0);
                    let x = i as f32 * slot_w + pad;
                    let y = 46.0 - h;
                    let color = if i >= 6 {
                        ColorToken::Error
                    } else if i >= 4 {
                        ColorToken::Secondary
                    } else {
                        ColorToken::Primary
                    };
                    canvas.fill_rect(
                        Fixed::from_f32(x),
                        Fixed::from_f32(y),
                        Fixed::from_f32(bar_w),
                        Fixed::from_f32(h),
                        color,
                    );
                }
            }
            ChartKind::Emblem => {
                let theta = wall_t as f32 * 2.1;
                let tilt = 36.0 + 8.0 * libm::sinf(theta * 0.5);
                canvas.line(
                    12,
                    Fixed::from_f32(50.0 + tilt),
                    228,
                    Fixed::from_f32(50.0 - tilt),
                    5,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(120, 50, 36, ColorToken::Primary);
                canvas.stroke_circle(120, 50, 36, 5, ColorToken::Focus);
                // Orbiting moon gliding smoothly along the tilted ring at 60 FPS.
                let phase = libm::cosf(theta);
                let mx = 120.0 + phase * 96.0;
                let my = 50.0 - phase * tilt;
                canvas.fill_circle(
                    Fixed::from_f32(mx),
                    Fixed::from_f32(my),
                    9,
                    ColorToken::Success,
                );
            }
        }
    }
}
