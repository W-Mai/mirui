use super::art::{Artwork, Finish, Part};
use super::layout::{layout, settings_inset};
use super::style::{ACTIVE, ALERT, CLEAR, CONTROL, TEXT, TRACK, symmetric_padding};
use crate::core::i18n::{Locale, locale};
use crate::gallery::play::marble::{MarbleModel, Page};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::render::NineSlice;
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

fn settings_style(viewport: (u16, u16)) -> StylePreset {
    let layout = layout(viewport);
    // Six lines: each slider follows its caption, then two switch rows.
    let extra = layout.page_height(Page::Settings) - 2 * 18 - 4 * 28;
    let gap = (extra / 10).clamp(3, 18);
    let padding = symmetric_padding((extra - 5 * gap) / 2, settings_inset(layout.width) * 2);
    style!(padding: padding, row_gap: gap)
}

const MAX_GRAVITY: Fixed = Fixed::from_ratio(16, 10);
const MIN_TEMPO: Fixed = Fixed::from_int(55);
const MAX_TEMPO: Fixed = Fixed::from_int(160);

/// The native slider owns the value, focus, hit area and input. Draw its
/// scale in the same rectangle so a wider control needs no new coordinates.
#[component]
pub(super) struct Ruler {
    pub(super) ink: ThemedColor,
    pub(super) divisions: i32,
}

#[view(component = Ruler, name = "MarbleRuler", priority = 61)]
pub(super) fn ruler_render(
    component: component!(),
    node: entity!(),
    sliders: query!(Slider),
    theme: res!(Theme),
    art: res!(Artwork),
    paint: paint!(),
) {
    let Some(slider) = sliders.get(node) else {
        return;
    };
    let rect = paint.padding_rect();
    let transform = paint.transform();
    let width = rect.w.round().to_int();
    let height = rect.h.round().to_int();
    let left = rect.x.round().to_int();
    let large = height >= 26;
    let y = rect.y.round().to_int() + height / 2;
    let r = if large { 13 } else { 11 };
    if width < 2 * r || height < 16 {
        return;
    }
    let x = (slider.ratio() * width)
        .round()
        .to_int()
        .clamp(r, width - r);
    let rail = |paint: &mut crate::ui::view::PaintCtx<'_>, src: Rect, w: i32| {
        paint.blit_nine_slice(
            &art.controls,
            Some(src),
            Rect::new(left, y - 4, w, 8),
            NineSlice::hv_px(6, 3),
            255,
        );
    };
    rail(paint, Rect::new(72, 140, 24, 10), width);
    let ink = component.ink.resolve_in(&theme, paint.state());
    let mut p = PlayPainter::new(paint, transform);
    p.fill(Rect::new(left, y - 4, x, 8), ink, Fixed::from_int(4));
    if large {
        for i in (0..=component.divisions).step_by(4) {
            let tick = left + i * (width - 2) / component.divisions;
            p.fill(Rect::new(tick, y + 8, 2, 2), TRACK, Fixed::ONE);
        }
    }
    let size = if large { 22 } else { 18 };
    let origin = Rect::new(left + x - size / 2, y - size / 2, size, size);
    paint.blit_subrect(
        &art.controls,
        Rect::new(128, 28, 64, 64),
        Rect::new(
            origin.x - Fixed::from_int(2),
            origin.y - Fixed::from_int(2),
            size + 4,
            size + 4,
        ),
        162,
    );
    paint.blit_subrect(
        &art.controls,
        Rect::new(if large { 120 } else { 142 }, 140, size, size),
        origin,
        255,
    );
}

#[compose]
pub(super) fn marble_settings_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        Row (
            id: "marble_settings_panel",
            frame: Dimension::FULL,
            style: ${ settings_style(model.viewport()) },
            wrap: FlexWrap::Wrap,
            align: AlignItems::Center,
            clip_children: true
        ) [
            Finish { part: Part::Settings },
        ] {
            Text (
                text: ${ SettingLabel::Gravity(model.gravity().to_fixed()) },
                capacity: 18,
                id: "marble_setting_gravity",
                width: Dimension::FULL,
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Slider (
                id: "marble_setting_gravity_control",
                width: Dimension::FULL,
                height: 28,
                min: Fixed::ZERO,
                max: MAX_GRAVITY,
                value: ${ model.gravity().to_fixed() },
                track_color: CLEAR,
                fill_color: CLEAR,
                thumb_color: CLEAR
            ) [
                Ruler {
                    ink: ACTIVE.into(),
                    divisions: 32,
                },
            ] on ValueChanged { model.set_gravity(Fixed64::from_fixed(event.new)); }
            Text (
                text: ${ SettingLabel::Tempo(model.bpm()) },
                capacity: 16,
                id: "marble_setting_bpm",
                width: Dimension::FULL,
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Slider (
                id: "marble_setting_bpm_control",
                width: Dimension::FULL,
                height: 28,
                min: MIN_TEMPO,
                max: MAX_TEMPO,
                value: ${ Fixed::from_int(i32::from(model.bpm())) },
                track_color: CLEAR,
                fill_color: CLEAR,
                thumb_color: CLEAR
            ) [
                Ruler {
                    ink: ALERT.into(),
                    divisions: 32,
                },
            ] on ValueChanged { model.set_bpm(Fixed64::from_fixed(event.new)); }
            Text (
                tr!(en : "TRAILS", zh : "轨迹"),
                id: "marble_setting_trails",
                min_width: Dimension::percent(50),
                grow: 1,
                height: 28,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            ) on Tap { model.toggle_trails(); }
            Switch (
                id: "marble_setting_trails_control",
                frame: (54, 28),
                on: ${ model.trails() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: CONTROL
            ) on Toggled {
                if model.trails() != event.now {
                    model.toggle_trails();
                }
            }
            Text (
                tr!(en : "HIT EFFECTS", zh : "撞击效果"),
                id: "marble_setting_feedback",
                min_width: Dimension::percent(50),
                grow: 1,
                height: 28,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            ) on Tap { model.toggle_feedback(); }
            Switch (
                id: "marble_setting_feedback_control",
                frame: (54, 28),
                on: ${ model.feedback() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: CONTROL
            ) on Toggled {
                if model.feedback() != event.now {
                    model.toggle_feedback();
                }
            }
        }
    }
}
