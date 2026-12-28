use super::style::{ACTIVE, ALERT, BOARD_HEIGHT, BOARD_WIDTH, INK, TEXT, TRACK};
use crate::core::i18n::{Locale, locale};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::marble::MarbleModel;
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::tr;
use crate::types::Fixed64;
use crate::ui::widgets::{ParagraphStyle, Slider};
use core::fmt;

/// `GRAVITY · 0.80 g` and `TEMPO · 96 BPM`, or `重力 0.80 g` and
/// `速度 96 BPM` in Chinese.
enum SettingLabel {
    Gravity(Fixed),
    Tempo(u16),
}

impl fmt::Display for SettingLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let zh = locale() == Locale::ZhCn;
        match (self, zh) {
            (Self::Gravity(value), true) => write!(out, "重力 {:.2} g", value.to_f32()),
            (Self::Gravity(value), false) => write!(out, "GRAVITY · {:.2} g", value.to_f32()),
            (Self::Tempo(bpm), true) => write!(out, "速度 {bpm} BPM"),
            (Self::Tempo(bpm), false) => write!(out, "TEMPO · {bpm} BPM"),
        }
    }
}

#[crate::component]
struct MarbleSettingsPanel;

const LEFT: i32 = 32;
const WIDTH: i32 = BOARD_WIDTH - 2 * LEFT;
pub(super) const CLEAR: Color = Color::rgba(0, 0, 0, 0);
const GRAVITY_Y: i32 = 60;
const TEMPO_Y: i32 = 128;
const MAX_GRAVITY: Fixed = Fixed::from_ratio(16, 10);
const MIN_TEMPO: Fixed = Fixed::from_int(55);
const MAX_TEMPO: Fixed = Fixed::from_int(160);

/// The native slider owns the value, focus, hit area and input. Draw its
/// scale in the same rectangle so a wider control needs no new coordinates.
#[crate::component]
pub(super) struct Ruler {
    pub(super) ink: Color,
    pub(super) divisions: i32,
}

#[crate::view(component = Ruler, name = "MarbleRuler", priority = 61)]
pub(super) fn ruler_render(
    component: component!(),
    node: entity!(),
    sliders: query!(Slider),
    paint: paint!(),
) {
    let Some(slider) = sliders.get(node) else {
        return;
    };
    let rect = paint.padding_rect();
    let transform = paint.transform();
    let mut p = PlayPainter::new(paint, transform);
    let width = rect.w.round().to_int();
    let height = rect.h.round().to_int();
    if width < 20 || height < 16 {
        return;
    }
    let left = rect.x.round().to_int();
    let large = height >= 26;
    let y = rect.y.round().to_int() + height / 2;
    let r = if large { 8 } else { 6 };
    let x = (slider.ratio() * width)
        .round()
        .to_int()
        .clamp(r, width - r);
    let ink = component.ink;
    p.fill(Rect::new(left, y - 2, width, 4), TRACK, Fixed::ZERO);
    p.fill(Rect::new(left, y - 2, x, 4), ink, Fixed::ZERO);
    for i in 0..=component.divisions {
        let h = if large && i % 4 == 0 { 5 } else { 2 };
        let tick = left + i * (width - 1) / component.divisions;
        p.fill(Rect::new(tick, y + 7, 1, h), TRACK, Fixed::ZERO);
    }
    let center = Point::new(left + x, y);
    p.circle(center, Fixed::from_int(r), TEXT);
    p.circle(center, Fixed::from_int(3), ink);
}

#[crate::view(
    component = MarbleSettingsPanel,
    name = "MarbleSettingsPanel",
    priority = 60
)]
pub(super) fn settings_panel_render(paint: paint!()) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), BOARD_WIDTH, BOARD_HEIGHT);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(Rect::new(0, 0, BOARD_WIDTH, BOARD_HEIGHT), INK, Fixed::ZERO);
    for y in [153, 201] {
        painter.fill(Rect::new(LEFT, y, WIDTH, 1), TRACK, Fixed::ZERO);
    }
}

#[compose]
pub(super) fn marble_settings_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        View (
            id: "marble_settings_panel",
            frame: (BOARD_WIDTH, BOARD_HEIGHT),
            clip_children: true
        ) [
            MarbleSettingsPanel,
        ] {
            Text (
                text: ${ SettingLabel::Gravity(model.gravity().to_fixed()) },
                capacity: 18,
                id: "marble_setting_gravity",
                left: LEFT,
                top: 24,
                frame: (240, 18),
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ SettingLabel::Tempo(model.bpm()) },
                capacity: 16,
                id: "marble_setting_bpm",
                left: LEFT,
                top: 92,
                frame: (240, 18),
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "TRAILS", zh : "轨迹"),
                id: "marble_setting_trails",
                left: LEFT,
                top: 168,
                frame: (260, 18),
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "HIT EFFECTS", zh : "撞击效果"),
                id: "marble_setting_feedback",
                left: LEFT,
                top: 216,
                frame: (260, 18),
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Slider (
                id: "marble_setting_gravity_control",
                left: LEFT,
                top: GRAVITY_Y - 14,
                frame: (WIDTH, 28),
                min: Fixed::ZERO,
                max: MAX_GRAVITY,
                value: ${ model.gravity().to_fixed() },
                track_color: CLEAR,
                fill_color: CLEAR,
                thumb_color: CLEAR
            ) [
                Ruler {
                    ink: ACTIVE,
                    divisions: 32,
                },
            ] on ValueChanged { model.set_gravity(Fixed64::from_fixed(event.new)); }
            Slider (
                id: "marble_setting_bpm_control",
                left: LEFT,
                top: TEMPO_Y - 14,
                frame: (WIDTH, 28),
                min: MIN_TEMPO,
                max: MAX_TEMPO,
                value: ${ Fixed::from_int(i32::from(model.bpm())) },
                track_color: CLEAR,
                fill_color: CLEAR,
                thumb_color: CLEAR
            ) [
                Ruler { ink: ALERT, divisions: 32 },
            ] on ValueChanged { model.set_bpm(Fixed64::from_fixed(event.new)); }
            Switch (
                id: "marble_setting_trails_control",
                left: LEFT + WIDTH - 54,
                top: 165,
                frame: (54, 24),
                on: ${ model.trails() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: TEXT
            ) on Toggled {
                if model.trails() != event.now {
                    model.toggle_trails();
                }
            }
            Switch (
                id: "marble_setting_feedback_control",
                left: LEFT + WIDTH - 54,
                top: 213,
                frame: (54, 24),
                on: ${ model.feedback() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: TEXT
            ) on Toggled {
                if model.feedback() != event.now {
                    model.toggle_feedback();
                }
            }
        }
    }
}
