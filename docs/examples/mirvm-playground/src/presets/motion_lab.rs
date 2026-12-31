use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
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
        Self {
            alert_open: false,
            level: 24,
        }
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
        Scroll (frame: Dimension::FULL) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                id: "motion_shell",
                min_width: 128,
                min_height: 128,
                frame: Dimension::FULL,
                padding: 8,
                gap: 8,
                border_radius: 12,
                bg_color: ColorToken::Surface
            ) {
                Row (
                    visible: @parent.height { parent.height >= 178 },
                    gap: 6,
                    align: AlignItems::Center,
                    direction: @parent.width {
                        if parent.width >= 208 && parent.width < 300 {
                            FlexDirection::Column
                        } else {
                            FlexDirection::Row
                        }
                    }
                ) {
                    Image (id: "pulse", src: "pulse_frames", frame: 32)
                    Text (
                        font_size: @id(motion_shell).width { if motion_shell.width < 208 { 12_u16 } else { 18_u16 } },
                        t!("motion.title")
                    )
                }
                Row (
                    width: Dimension::FULL,
                    gap: 4,
                    align: AlignItems::Center,
                    direction: @parent.width { if parent.width < 208 { FlexDirection::Column } else { FlexDirection::Row } }
                ) {
                    Row (gap: 6, align: AlignItems::Center) {
                        View (
                            id: "motion_tile",
                            frame: 28,
                            bg_color: ${ if state.alert_open() { ColorToken::Error } else { ColorToken::Primary } },
                            border_radius: ${ if state.alert_open() { 16 } else { 6 } },
                            scale: ${ if state.alert_open() { 1.12 } else { 1.0 } },
                            animate: (bg_color = SNAPPY, border_radius = SMOOTH, scale = BOUNCY)
                        )
                        Text (
                            "{:02}%",
                            id: "motion_readout",
                            font_size: @id(motion_shell).height { if motion_shell.height < 180 { 20_u16 } else { 26_u16 } },
                            capacity: 8,
                            smooth.get()
                        )
                    }
                    Button (height: 32, t!("motion.toggle")) on Tap { state.toggle_alert(); }
                }
                Stack (width: Dimension::FULL, grow: 1) {
                    if ${ state.alert_open() } {
                        View (
                            id: "motion_alert",
                            frame: Dimension::FULL,
                            max_height: 42,
                            padding: (4, 2),
                            border_radius: 8,
                            bg_color: ColorToken::SurfaceVariant,
                            enter: SNAPPY.slide_px(0, 12).scale(0.94.into()).fade(),
                            exit: INTERACTIVE.scale(0.92.into()).fade()
                        ) [
                            OffscreenRender::new(),
                        ] {
                            Text (
                                font_size: @id(motion_shell).width { if motion_shell.width < 208 { 10_u16 } else { 14_u16 } },
                                t!("motion.alert")
                            )
                        }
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
    ui! {
        panel (state)
    }
}
