//! Tab 1: Live telemetry waveform, per-core load bars, donut gauges, and interactive controls.

use alloc::format;

use crate::input::event::focus::Focusable;
use crate::prelude::*;
use crate::ui::layout::{AlignItems, JustifyContent};
use crate::ui::theme::ColorToken;
use crate::ui::widgets::CanvasFit;

use super::super::charts::{ChartKind, ChartStage};
use super::super::events::cycle_theme;
use super::super::state::WorkbenchState;

#[crate::compose]
fn core_bar_row(state: model!(WorkbenchState), idx: usize, fill: ColorToken) -> Entity {
    crate::ui! {
        Row (gap: 1, align: AlignItems::Center) {
            Text (format!("C{idx}"), width: 2, text_color: ColorToken::OnSurfaceVariant)
            ProgressBar (
                grow: Fixed::ONE,
                height: 1,
                value: ${ Fixed::from_ratio(i32::from(state.core_loads()[idx]), 100) },
                fill_color: fill,
                track_color: ColorToken::SurfaceVariant
            ) on ValueChanged { state.set_core_load(idx, event.new); }
            Text (
                ${ format!("{:>3}%", state.core_loads() [idx]) },
                width: 4,
                text_color: ColorToken::OnSurface
            )
        }
    }
}

#[crate::compose]
pub(crate) fn telemetry_tab(state: model!(WorkbenchState)) -> Entity {
    crate::ui! {
        Row (grow: Fixed::ONE, gap: 1) {
            // Left Column: Live Multi-Series Waveform + Per-Core Load + Latency Histogram.
            Column (grow: Fixed::ONE, gap: 1) {
                Column (
                    grow: Fixed::ONE,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text ("Telemetry Waveform (320x100)", text_color: ColorToken::Secondary)
                        Spacer ()
                        Text (
                            ${
                                if state.alert_active() {
                                    format!("! ALERT >{}%", state.alert_threshold().round().to_int())
                                } else {
                                    format!("CPU:{}% NET:{}%", state.cpu_pct(), state.net_pct())
                                }
                            },
                            text_color: ${ if state.alert_active() { ColorToken::Error } else { ColorToken::Primary } }
                        )
                    }
                    Canvas (
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        min_height: 5,
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (320, 100),
                        fit: CanvasFit::Stretch
                    ) [
                        ChartStage::new(ChartKind::Waveform),
                    ]
                    Row (gap: 2) {
                        Text (
                            ${
                                format!(
                                    "min:{}% avg:{}% peak:{}% | warn:{}%", state.cpu_min(), state.cpu_avg(), state
                                    .cpu_peak(), state.alert_threshold().round().to_int()
                                )
                            },
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                }
                Column (
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text (
                            "Per-Core Load (click/drag) & Latency Histogram",
                            text_color: ColorToken::Secondary
                        )
                    }
                    Row (gap: 2) {
                        Column (grow: Fixed::ONE) {
                            core_bar_row (state.clone(), 0, ColorToken::Primary)
                            core_bar_row (state.clone(), 1, ColorToken::Secondary)
                            core_bar_row (state.clone(), 2, ColorToken::Success)
                            core_bar_row (state.clone(), 3, ColorToken::Focus)
                        }
                        Canvas (
                            frame: (22, 4),
                            bg_color: ColorToken::SurfaceVariant,
                            view_box: (240, 48),
                            fit: CanvasFit::Stretch
                        ) [
                            ChartStage::new(ChartKind::Histogram),
                        ]
                    }
                }
            }

            // Right Column: Dual Circular Donut Gauges + Live Signal Controls.
            Column (width: 36, gap: 1) {
                Column (
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline
                ) {
                    Text ("Donut Gauges (Canvas::arc 1:1)", text_color: ColorToken::Secondary)
                    Canvas (
                        frame: (32, 5),
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (240, 100)
                    ) [
                        ChartStage::new(ChartKind::Donuts),
                    ]
                    Text (
                        ${
                            format!(
                                "CPU {:>2}%   MEM {:>2}%   TMP {:>2}C", state.cpu_pct(), state.mem_pct(), state
                                .temp_c()
                            )
                        },
                        text_color: ColorToken::OnSurface
                    )
                }
                Column (
                    grow: Fixed::ONE,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Text ("Controls (Slider/Switch/Check)", text_color: ColorToken::Secondary)
                    Row (gap: 1, align: AlignItems::Center) {
                        Text ("Freq", width: 4, text_color: ColorToken::OnSurfaceVariant)
                        Slider (
                            frame: (18, 1),
                            min: Fixed::ONE,
                            max: Fixed::from_int(10),
                            value: ${ state.sample_freq() }
                        ) [
                            Focusable,
                        ] on ValueChanged { state.set_sample_freq(event.new); }
                        Text (
                            ${ format!("{:>2}x", state.sample_freq().round().to_int()) },
                            width: 3,
                            text_color: ColorToken::Primary
                        )
                    }
                    Row (gap: 1, align: AlignItems::Center) {
                        Text ("Warn", width: 4, text_color: ColorToken::OnSurfaceVariant)
                        Slider (
                            frame: (18, 1),
                            min: Fixed::from_int(15),
                            max: Fixed::from_int(95),
                            value: ${ state.alert_threshold() },
                            fill_color: ColorToken::Error
                        ) [
                            Focusable,
                        ] on ValueChanged { state.set_alert_threshold(event.new); }
                        Text (
                            ${ format!("{:>2}%", state.alert_threshold().round().to_int()) },
                            width: 3,
                            text_color: ColorToken::Error
                        )
                    }
                    Row (gap: 1, align: AlignItems::Center) {
                        Switch (
                            on: ${ state.live_stream() },
                            frame: (6, 1)
                        ) [
                            Focusable,
                        ] on Toggled { state.set_live_stream(event.now); }
                        Text ("Stream", text_color: ColorToken::OnSurface)
                        Checkbox (
                            checked: ${ state.show_grid() },
                            frame: (3, 1),
                            justify: JustifyContent::Center
                        ) [
                            Focusable,
                        ] {
                            Text (
                                ${ if state.show_grid() { "✓" } else { " " } },
                                text_color: ColorToken::OnPrimary
                            )
                        } on Toggled { state.set_show_grid(event.now); }
                        Text ("Grid", text_color: ColorToken::OnSurface)
                        Checkbox (
                            checked: ${ state.show_net() },
                            frame: (3, 1),
                            justify: JustifyContent::Center
                        ) [
                            Focusable,
                        ] {
                            Text (
                                ${ if state.show_net() { "✓" } else { " " } },
                                text_color: ColorToken::OnPrimary
                            )
                        } on Toggled { state.set_show_net(event.now); }
                        Text ("Net", text_color: ColorToken::OnSurface)
                    }
                    Row (gap: 1) {
                        Button ("Palette") [
                            Focusable,
                        ] on Tap { state.toggle_modal(); }
                        Button ("Spike") [
                            Focusable,
                        ] on Tap { state.inject_spike(); }
                        Button ("Theme") [
                            Focusable,
                        ] on Tap(cycle_theme::callback(state.clone()))
                    }
                }
            }
        }
    }
}
