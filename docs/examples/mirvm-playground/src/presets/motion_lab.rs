use mirui::prelude::*;
use mirui::t;
use mirui::ui::OffscreenRender;
use mirui::ui::widgets::{Button, Image, Text};

#[model(export)]
pub struct MotionLab {
    #[observe]
    pub alert_open: bool,
    #[observe]
    pub level: i32,
}

#[model]
impl MotionLab {
    pub fn new() -> Self {
        Self { alert_open: false, level: 24 }
    }

    pub fn toggle_alert(&mut self) {
        self.alert_open = !self.alert_open;
        self.level = if self.alert_open { 86 } else { 24 };
    }
}

#[compose(export)]
pub fn panel(state: model!(MotionLab)) -> Entity {
    let smooth = animated!(SMOOTH, state.level());
    ui! {
        Column (
            container: true,
            width: Dimension::FULL,
            padding: 16,
            gap: 12,
            border_radius: 12,
            bg_color: ColorToken::Surface
        ) {
            Row (
                gap: 10,
                align: AlignItems::Center,
                direction: @width {
                    if width < Fixed::from_int(300) { FlexDirection::Column } else { FlexDirection::Row }
                }
            ) {
                Image (id: "pulse", src: "pulse_frames", frame: (32, 32))
                Text (font_size: 18, t!("motion.title"))
            }
            Row (gap: 12, align: AlignItems::Center) {
                View (
                    id: "motion_tile",
                    frame: (36, 36),
                    bg_color: ${ if state.alert_open() { ColorToken::Error } else { ColorToken::Primary } },
                    border_radius: ${ if state.alert_open() { 16 } else { 6 } },
                    scale: ${ if state.alert_open() { 1.12 } else { 1.0 } },
                    animate: (bg_color = SNAPPY, border_radius = SMOOTH, scale = BOUNCY)
                )
                Text ("{:02}%", id: "motion_readout", font_size: 26, capacity: 8, smooth.get())
                Button (height: 32, t!("motion.toggle")) on Tap { state.toggle_alert(); }
            }
            Stack (width: Dimension::FULL, height: 46) {
                if ${ state.alert_open() } {
                    View (
                        id: "motion_alert",
                        width: Dimension::FULL,
                        height: 42,
                        padding: Padding::hv_px(12, 8),
                        border_radius: 8,
                        bg_color: ColorToken::SurfaceVariant,
                        enter: SNAPPY.slide_px(0, 12).scale(Fixed::from_f32(0.94)).fade(),
                        exit: INTERACTIVE.scale(Fixed::from_f32(0.92)).fade()
                    ) [OffscreenRender::new()] {
                        Text (t!("motion.alert"))
                    }
                }
            }
        }
    }
}

#[preview(name = "Motion · Dark", size = (380, 220), theme = "dark")]
#[preview(name = "Motion · Compact", size = (240, 220), theme = "dark")]
#[preview(name = "Motion · Light", size = (380, 220), theme = "light")]
pub fn motion_preview(state: model!(MotionLab)) -> Entity {
    ui! { panel(state) }
}
