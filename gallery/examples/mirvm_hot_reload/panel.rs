//! Dual-mode mirui module compiled BOTH natively (AOT via `rustc + mirui-macros`)
//! and dynamically at runtime (`mirc` -> `.mirx` -> `mirvm`).
//!
//! Edit and save this file while `mirvm_hot_reload_demo` is running to observe
//! sub-5ms atomic hot reload on the `mirvm` pane with preserved model state.

use mirui::prelude::*;
use mirui::render::font::FontToken;
use mirui::t;
use mirui::ui::widgets::{Button, Image, Text};

const PANEL_CARD: StylePreset = style! {
    padding: 12,
    gap: 8,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
};

const GAUGE_TRACK: StylePreset = style! {
    padding: 4,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
};

#[allow(dead_code)]
const BUNDLE_STRIP: StylePreset = style! {
    padding: 8,
    gap: 14,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveMode {
    Eco,
    Sport,
    Boost,
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
}

impl Default for Telemetry {
    fn default() -> Self {
        Self::new()
    }
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self {
            rpm: 1200,
            mode: DriveMode::Eco,
        }
    }

    pub fn rev(&mut self, delta: i32) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => 250,
            DriveMode::Boost => 500,
        };
        self.rpm = (self.rpm + delta + bonus).clamp(0, 9999);
    }

    pub fn cycle_mode(&mut self) {
        self.mode = match self.mode {
            DriveMode::Eco => DriveMode::Sport,
            DriveMode::Sport => DriveMode::Boost,
            DriveMode::Boost => DriveMode::Eco,
        };
    }

    pub fn reset(&mut self) {
        self.rpm = 1200;
        self.mode = DriveMode::Eco;
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (style: PANEL_CARD, frame: (292, 182)) {
            Row (gap: 8) {
                Image (src: "emblem_img", frame: (18, 18))
                Text (font: FontToken::dynamic("hud_mono"), t!("hud.banner"))
            }
            Text (
                capacity: 32,
                ${ format_args!("RPM  {:04}", state.rpm()) }
            )
            Text (
                capacity: 32,
                ${ match state.mode() {
                    DriveMode::Eco => "MODE  ECO   (+0)",
                    DriveMode::Sport => "MODE  SPORT (+250)",
                    DriveMode::Boost => "MODE  BOOST (+500)",
                }}
            )
            Column (style: GAUGE_TRACK, width: @(width) { width - Fixed::from_int(24) }, height: 22) {
                Row (gap: 4) {
                    walk 0..6 with _bar {
                        Column (frame: (18, 12), bg_color: ColorToken::Primary) {}
                    }
                }
            }
            Row (gap: 6) {
                Button (capacity: 12, "+250") on Tap {
                    state.rev(250);
                }
                Button (capacity: 12, "MODE") on Tap {
                    state.cycle_mode();
                }
                Button (capacity: 12, "RESET") on Tap {
                    state.reset();
                }
            }
        }
    }
}

#[allow(dead_code)]
#[compose(export)]
pub fn bundle_strip() -> Entity {
    ui! {
        Row (style: BUNDLE_STRIP, frame: (628, 42)) {
            Row (gap: 6) {
                Image (src: "emblem_img", frame: (20, 20))
                Text ("IMAGE 16x16")
            }
            Row (gap: 6) {
                Image (src: "bolt_vec", frame: (20, 20), color: ColorToken::Primary)
                Text ("VECTOR 24vb")
            }
            Row (gap: 6) {
                Text (font: FontToken::dynamic("hud_mono"), "FONT hud_mono")
            }
            Row (gap: 6) {
                Text (t!("bundle.tag"))
            }
        }
    }
}
