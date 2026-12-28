use super::art::{Finish, Part};
use super::layout::layout;
use super::settings::Ruler;
use super::style::{ACTIVE, ALERT, CLEAR, CONTROL, MUTED, PANEL, TEXT};
use crate::gallery::play::marble::{MarbleModel, PAD_PITCHES, PALETTE};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::types::Fixed64;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

/// A ring around the swatch of the selected pad's colour.
const SWATCH_RING: Color = TEXT;

fn swatch_border(selected: u32, index: usize) -> i32 {
    if selected == PALETTE[index] { 2 } else { 0 }
}

fn pitch_label(pitch: u8) -> &'static str {
    const LABELS: [&str; 10] = ["C4", "D4", "E4", "G4", "A4", "C5", "D5", "E5", "G5", "A5"];
    PAD_PITCHES
        .iter()
        .position(|candidate| *candidate == pitch)
        .map(|index| LABELS[index])
        .unwrap_or("—")
}

struct PadValue {
    radius: bool,
    number: Fixed,
}

impl core::fmt::Display for PadValue {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.radius {
            write!(
                out,
                "{}  {}",
                tr!(en:"SIZE",zh:"大小"),
                self.number.to_int()
            )
        } else {
            write!(
                out,
                "{}  {:.2}",
                tr!(en:"BOUNCE",zh:"弹性"),
                self.number.to_f32()
            )
        }
    }
}

#[compose]
fn swatch(model: model!(MarbleModel), index: usize, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            grow: 1,
            height: 28,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            outline_color: SWATCH_RING,
            outline_width: ${ swatch_border(model.selected_color(), index) },
            border_radius: 14
        ) [
            Finish {
                part: Part::Swatch(index),
            },
        ] on Tap { model.set_color(index); }
    }
}

#[compose]
pub(super) fn marble_inspector(model: model!(MarbleModel)) -> Entity {
    ui! {
        View (
            id: "marble_inspector",
            visible: ${ model.inspector() },
            left: 0,
            top: 0,
            frame: Dimension::FULL,
            bg_color: Color::rgba(31, 30, 100, 95)
        ) [
            TouchAction::None,
        ] {
            Column (
                id: "marble_editor_panel",
                style: ${ layout(model.viewport()).inspector() },
                padding: 8,
                gap: 3,
                justify: JustifyContent::SpaceBetween,
                bg_color: PANEL,
                border_radius: 14
            ) [
                Finish { part: Part::Panel },
            ] {
                Row (height: 28, align: AlignItems::Center) {
                    Text (
                        tr!(en : "PAD SETTINGS", zh : "音盘设置"),
                        grow: 1,
                        height: 20,
                        font_size: 12,
                        text_color: TEXT,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Button (
                        "×",
                        id: "marble_inspector_close",
                        size: ButtonSize::Compact,
                        frame: (32, 28),
                        font_size: 12,
                        normal_color: CONTROL,
                        pressed_color: ACTIVE,
                        pressed_text_color: CONTROL,
                        text_color: TEXT,
                        border_radius: 14
                    ) [
                        Finish { part: Part::Key },
                    ] on Tap { model.set_inspector(false); }
                }
                Row (height: 28, gap: 6) {
                    swatch (model, 0, "marble_color_0")
                    swatch (model, 1, "marble_color_1")
                    swatch (model, 2, "marble_color_2")
                    swatch (model, 3, "marble_color_3")
                    swatch (model, 4, "marble_color_4")
                    swatch (model, 5, "marble_color_5")
                }
                Row (height: 28, align: AlignItems::Center, gap: 6) {
                    Text (
                        tr!(en : "PITCH", zh : "音高"),
                        frame: (50, 18),
                        font_size: 12,
                        text_color: MUTED,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Button (
                        "-",
                        id: "marble_pitch_down",
                        size: ButtonSize::Compact,
                        frame: (38, 28),
                        font_size: 12,
                        normal_color: CONTROL,
                        pressed_color: ACTIVE,
                        pressed_text_color: CONTROL,
                        text_color: TEXT,
                        border_radius: 14
                    ) [
                        Finish { part: Part::Key },
                    ] on Tap { model.adjust_pitch(-1); }
                    Text (
                        text: ${ pitch_label(model.selected_pitch()) },
                        capacity: 4,
                        id: "marble_pitch",
                        grow: 1,
                        height: 18,
                        font_size: 12,
                        text_color: TEXT,
                        paragraph: ParagraphStyle::label()
                    )
                    Button (
                        "+",
                        id: "marble_pitch_up",
                        size: ButtonSize::Compact,
                        frame: (38, 28),
                        font_size: 12,
                        normal_color: CONTROL,
                        pressed_color: ACTIVE,
                        pressed_text_color: CONTROL,
                        text_color: TEXT,
                        border_radius: 14
                    ) [
                        Finish { part: Part::Key },
                    ] on Tap { model.adjust_pitch(1); }
                }
                Row (height: 28, align: AlignItems::Center, gap: 6) {
                    Text (
                        tr!(en : "SOUND", zh : "音色"),
                        frame: (50, 18),
                        font_size: 12,
                        text_color: MUTED,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Button (
                        text: ${ model.selected_timbre().label() },
                        capacity: 6,
                        id: "marble_timbre",
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 28,
                        font_size: 12,
                        normal_color: CONTROL,
                        pressed_color: ACTIVE,
                        pressed_text_color: CONTROL,
                        text_color: TEXT,
                        border_radius: 14
                    ) [
                        Finish { part: Part::Key },
                    ] on Tap { model.cycle_timbre(); }
                }
                Text (
                    text: ${
                        PadValue {
                            radius: false,
                            number: model.selected_bounce().to_fixed(),
                        }
                    },
                    capacity: 18,
                    height: 13,
                    font_size: 12,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label_start()
                )
                Slider (
                    id: "marble_bounce",
                    frame: (Dimension::FULL, 26),
                    min: Fixed::from_ratio(7, 10),
                    max: Fixed::from_ratio(14, 10),
                    value: ${ model.selected_bounce().to_fixed() },
                    track_color: CLEAR,
                    fill_color: CLEAR,
                    thumb_color: CLEAR
                ) [
                    Ruler {
                        ink: ACTIVE.into(),
                        divisions: 7,
                    },
                ] on ValueChanged { model.set_bounce(Fixed64::from_fixed(event.new)); }
                Text (
                    text: ${
                        PadValue {
                            radius: true,
                            number: model.selected_radius().to_fixed(),
                        }
                    },
                    capacity: 12,
                    height: 13,
                    font_size: 12,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label_start()
                )
                Slider (
                    id: "marble_radius",
                    frame: (Dimension::FULL, 26),
                    min: Fixed::from_int(13),
                    max: Fixed::from_int(23),
                    value: ${ model.selected_radius().to_fixed() },
                    track_color: CLEAR,
                    fill_color: CLEAR,
                    thumb_color: CLEAR
                ) [
                    Ruler {
                        ink: ALERT.into(),
                        divisions: 10,
                    },
                ] on ValueChanged { model.set_radius(Fixed64::from_fixed(event.new)); }
            }
        } on Tap { }
    }
}
