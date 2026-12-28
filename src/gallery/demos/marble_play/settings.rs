use super::art::Artwork;
use super::layout::layout;
use super::style::{ACTIVE, ALERT, TEXT, TRACK};
use crate::core::i18n::{Locale, locale};
use crate::gallery::fit_logical_canvas;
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

#[crate::component]
struct MarbleSettingsPanel {
    model: model!(MarbleModel),
}

struct Settings {
    left: i32,
    width: i32,
    height: i32,
}

fn settings(viewport: (u16, u16)) -> Settings {
    let l = layout(viewport);
    let left = if l.compact { 16 } else { 32 };
    Settings {
        left,
        width: l.width - 2 * left,
        height: l.page_height(Page::Settings),
    }
}

impl Settings {
    // Both switches and the native slider hit boxes use the same row centers.
    fn y(&self, row: i32) -> i32 {
        self.height * row / 264
    }
    fn label(&self, row: i32) -> i32 {
        self.y(row) - if self.height < 220 { 29 } else { 36 }
    }
}

pub(super) const CLEAR: Color = Color::rgba(0, 0, 0, 0);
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
    if width < 20 || height < 16 {
        return;
    }
    let left = rect.x.round().to_int();
    let large = height >= 26;
    let y = rect.y.round().to_int() + height / 2;
    let r = if large { 13 } else { 11 };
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
    let mut p = PlayPainter::new(paint, transform);
    p.fill(
        Rect::new(left, y - 4, x, 8),
        component.ink,
        Fixed::from_int(4),
    );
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

#[crate::view(
    component = MarbleSettingsPanel,
    name = "MarbleSettingsPanel",
    priority = 60
)]
pub(super) fn settings_panel_render(
    model: model!(component.model, watch(viewport)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let metrics = settings(model.viewport);
    let width = layout(model.viewport).width;
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, metrics.height);
    let area = paint.rect();
    let margin = Fixed::from_int(metrics.left / 2);
    art.panel(
        paint,
        Rect::new(
            area.x + margin,
            area.y + Fixed::from_int(2),
            area.w - margin * 2,
            area.h - Fixed::from_int(4),
        ),
        185,
    );
    let mut painter = PlayPainter::new(paint, transform);
    for y in [153, 201] {
        painter.fill(
            Rect::new(metrics.left, metrics.y(y), metrics.width, 1),
            TRACK.scale_alpha(125),
            Fixed::ZERO,
        );
    }
}

#[compose]
pub(super) fn marble_settings_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        View (
            id: "marble_settings_panel",
            frame: Dimension::FULL,
            clip_children: true
        ) [
            MarbleSettingsPanel {
                model: model.clone(),
            },
        ] {
            Text (
                text: ${ SettingLabel::Gravity(model.gravity().to_fixed()) },
                capacity: 18,
                id: "marble_setting_gravity",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.label(60), width : s.width)
                },
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ SettingLabel::Tempo(model.bpm()) },
                capacity: 16,
                id: "marble_setting_bpm",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.label(128), width : s.width)
                },
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "TRAILS", zh : "轨迹"),
                id: "marble_setting_trails",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.y(177) - 9, width : s.width - 64)
                },
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "HIT EFFECTS", zh : "撞击效果"),
                id: "marble_setting_feedback",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.y(225) - 9, width : s.width - 64)
                },
                height: 18,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Slider (
                id: "marble_setting_gravity_control",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.y(60) - 14, width : s.width)
                },
                height: 28,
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
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left, top : s.y(128) - 14, width : s.width)
                },
                height: 28,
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
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left + s.width - 54, top : s.y(177) - 14)
                },
                frame: (54, 28),
                on: ${ model.trails() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: Color::rgb(255, 255, 255)
            ) on Toggled {
                if model.trails() != event.now {
                    model.toggle_trails();
                }
            }
            Switch (
                id: "marble_setting_feedback_control",
                style: ${
                    let s = settings(model.viewport());
                    style!(left : s.left + s.width - 54, top : s.y(225) - 14)
                },
                frame: (54, 28),
                on: ${ model.feedback() },
                on_color: ACTIVE,
                off_color: TRACK,
                thumb_color: Color::rgb(255, 255, 255)
            ) on Toggled {
                if model.feedback() != event.now {
                    model.toggle_feedback();
                }
            }
        }
    }
}
