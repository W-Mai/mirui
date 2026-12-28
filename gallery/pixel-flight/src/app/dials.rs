//! Labels, moving compass card and the two thumb legends. The dial has
//! no retained frame buffer; its ticks move underneath the fixed index.
use super::{pad::Deck, view::FLIGHT_FONT};
use crate::{flight::View as Camera, gameplay::FlightModel};
use mirui::{
    core::i18n::Phrase,
    prelude::*,
    render::command::DrawCommand,
    tr,
    ui::{IgnoreHitTest, view::PaintCtx, widgets::ParagraphStyle},
};

pub(super) fn cardinal(degrees: i32) -> &'static str {
    ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][((degrees.rem_euclid(360) + 22) / 45 % 8) as usize]
}
fn name(camera: Camera, auto: bool) -> Phrase {
    if auto {
        return tr!(en:"Auto",zh:"自动");
    }
    match camera {
        Camera::Overhead => tr!(en:"Top",zh:"俯瞰"),
        Camera::Chase => tr!(en:"Chase",zh:"跟随"),
        Camera::Cockpit => tr!(en:"Cockpit",zh:"座舱"),
    }
}

#[derive(Clone, Copy)]
struct Bar {
    inset: i32,
    h: i32,
    tag: i32,
    dial: i32,
    course: i32,
    font: u16,
}
fn bar([w, h]: [u16; 2]) -> Bar {
    let short = w.min(h);
    let (inset, h, tag, dial, course, font) = match short {
        ..=109 => (3, 16, 41, 0, 0, 9),
        110..=159 => (4, 18, 42, 0, 28, 9),
        160..=209 => (4, 19, 43, 0, 40, 10),
        210..=255 => (9, 23, 48, 32, 47, 10),
        256..=399 => (9, 26, 56, 48, 57, 12),
        400..=559 => (9, 32, 64, 62, 66, 14),
        _ => (10, 38, 82, 80, 84, 18),
    };
    Bar {
        inset,
        h,
        tag,
        dial,
        course,
        font,
    }
}
impl Bar {
    fn label_x(self) -> i32 {
        self.inset + self.tag + self.dial
    }
    fn tip_x(self) -> i32 {
        self.label_x() + self.course + 6
    }
    fn tip_space(self, size: [u16; 2]) -> i32 {
        // Keep the cockpit's instrument row clear, including when resizing.
        (Deck::camera_left(size) - self.tip_x() - 14) / i32::from(self.font)
    }
}
fn chip(p: &mut PaintCtx<'_>, area: Rect, color: Color, radius: Fixed) {
    p.draw(&DrawCommand::Fill {
        area,
        transform: p.transform(),
        color,
        opa: 255,
        quad: None,
        radius,
    });
}

pub(super) fn instrument(model: &FlightModel, p: &mut PaintCtx<'_>) {
    let b = bar(model.deck_size());
    let r = p.rect();
    let x = r.x + Fixed::from_int(b.inset);
    let y = r.y + Fixed::from_int(b.inset);
    let w = b.tag + b.dial + b.course;
    let mid = y + Fixed::from_int(b.h) / 2;
    chip(
        p,
        Rect::new(x, y, w, b.h),
        Color::rgba(5, 31, 76, 183),
        Fixed::from_int(b.h / 3),
    );
    if b.dial == 0 {
        return;
    }
    let a = model.heading();
    let step = Fixed::from_int(b.dial) / 6;
    let center = x + Fixed::from_int(b.tag + b.dial / 2);
    let height = Fixed::from_int(b.h);
    let tick = (height / 19).round().max(Fixed::ONE);
    chip(
        p,
        Rect::new(center - step * 3, mid, step * 6, 1),
        Color::rgba(195, 238, 255, 165),
        Fixed::ZERO,
    );
    for i in -3..=3 {
        let offset = step * i - step * (a % 15) / 15;
        if offset.abs() <= step * 3 {
            let tall = (a / 15 + i).rem_euclid(3) == 0;
            let length = if tall { height / 4 } else { height / 8 };
            chip(
                p,
                Rect::new((center + offset).round(), mid - length / 2, tick, length),
                Color::rgb(195, 235, 255),
                Fixed::ZERO,
            );
        }
    }
    let top = mid - height / 3;
    for row in 0..3 {
        let half = tick * (2 - row);
        chip(
            p,
            Rect::new(center - half, top + tick * row, half * 2 + tick, tick),
            Color::rgb(255, 129, 92),
            Fixed::ZERO,
        );
    }
}
fn tip(view: Camera, auto: bool, exploded: bool, size: [u16; 2]) -> Phrase {
    let narrow = bar(size).tip_space(size) < 16;
    if exploded {
        return if narrow {
            tr!(en:"Layer view", zh:"机身分层")
        } else {
            tr!(en:"Layers · Pause to reassemble",zh:"机身分层 · 暂停可合拢")
        };
    }
    if narrow {
        return match view {
            _ if auto => tr!(en:"View · 12s",zh:"每 12 秒切换"),
            Camera::Overhead => tr!(en:"Tap to roll",zh:"轻点翻滚"),
            Camera::Chase => tr!(en:"Drag to climb",zh:"滑动升降"),
            Camera::Cockpit => tr!(en:"Tap camera",zh:"点相机切换"),
        };
    }
    if auto {
        return tr!(en:"Camera changes every 12s",zh:"每 12 秒切换镜头");
    }
    match view {
        Camera::Overhead => tr!(en:"Tap to roll · Hold to boost",zh:"轻点翻滚 · 长按加速"),
        Camera::Chase => tr!(en:"Slide to turn or climb",zh:"左右转向 · 上下升降"),
        Camera::Cockpit => tr!(en:"WASD · Space for view",zh:"WASD 操纵 · 空格切换镜头"),
    }
}

#[compose]
pub(super) fn instruments(model: model!(FlightModel)) -> Entity {
    ui! {
        View (left: 0, top: 0, frame: (Dimension::FULL, Dimension::FULL)) [
            IgnoreHitTest,
        ] {
            Text (
                text: ${ name(model.view(), model.autoplay()) },
                capacity: 14,
                id: "flight_mode",
                left: ${ bar(model.deck_size()).inset },
                top: ${ bar(model.deck_size()).inset },
                width: ${ bar(model.deck_size()).tag },
                height: ${ bar(model.deck_size()).h },
                font: FLIGHT_FONT,
                font_size: ${ bar(model.deck_size()).font },
                text_color: Color::rgb(250, 253, 255),
                paragraph: ParagraphStyle::label()
            ) [
                IgnoreHitTest,
            ]
            Text (
                text: ${ Bearing(model.heading(), bar(model.deck_size()).dial != 0) },
                capacity: 15,
                id: "flight_course",
                visible: ${ bar(model.deck_size()).course > 0 },
                left: ${ bar(model.deck_size()).label_x() },
                top: ${ bar(model.deck_size()).inset },
                width: ${ bar(model.deck_size()).course },
                height: ${ bar(model.deck_size()).h },
                font: FLIGHT_FONT,
                font_size: ${ bar(model.deck_size()).font },
                text_color: Color::rgb(217, 246, 255),
                paragraph: ParagraphStyle::label()
            ) [
                IgnoreHitTest,
            ]
            Text (
                text: ${ tip(model.view(), model.autoplay(), model.exploded(), model.deck_size()) },
                capacity: 48,
                id: "flight_tip",
                visible: ${
                    !model.paused() && model.deck_size()[1] >= 190
                        && bar(model.deck_size()).tip_space(model.deck_size()) >= 7
                },
                left: ${ bar(model.deck_size()).tip_x() },
                top: ${ bar(model.deck_size()).inset },
                height: ${ bar(model.deck_size()).h },
                bg_color: ${ Color::rgba(8, 32, 75, model.hint_color().a / 4 * 3) },
                font: FLIGHT_FONT,
                font_size: ${ bar(model.deck_size()).font },
                padding: Padding::horizontal(4),
                border_radius: 4,
                text_color: ${ model.hint_color() },
                paragraph: ParagraphStyle::label()
            ) [
                IgnoreHitTest,
            ]
            legend (model.clone(), false)
            legend (model, true)
        }
    }
}

struct Bearing(i32, bool);
impl core::fmt::Display for Bearing {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.1 {
            write!(f, "{:03}° ", self.0)?;
        }
        f.write_str(cardinal(self.0))
    }
}
#[compose]
fn legend(model: model!(FlightModel), thrust: bool) -> Entity {
    ui! {
        Text (
            text: ${
                if thrust {
                    tr!(en : "Boost", zh : "加速")
                } else {
                    tr!(en : "Roll", zh : "翻滚")
                }
            },
            capacity: 10,
            id: if thrust { "flight_boost" } else { "flight_roll" },
            visible: ${
                !model.paused() && !model.autoplay() && model.view() != Camera::Cockpit
                    && Deck::labelled(model.deck_size())
            },
            left: ${ Deck::caption(model.deck_size(), thrust).x },
            top: ${ Deck::caption(model.deck_size(), thrust).y },
            width: ${ Deck::caption(model.deck_size(), thrust).w },
            height: ${ Deck::caption(model.deck_size(), thrust).h },
            font: FLIGHT_FONT,
            font_size: ${ bar(model.deck_size()).font },
            text_color: Color::rgb(246, 252, 255),
            paragraph: ParagraphStyle::label()
        ) [
            IgnoreHitTest,
        ]
    }
}
