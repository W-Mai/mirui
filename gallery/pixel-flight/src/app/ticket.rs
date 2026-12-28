//! Pause over the last frame. The ticket is a normal set of buttons, so
//! cancelling a touch or sliding off one never turns into a control input.
use super::view::FLIGHT_FONT;
use crate::{flight::View as Camera, gameplay::FlightModel, presentation::palette::Daylight};
use mirui::types::Transform;
use mirui::{
    core::i18n::Phrase,
    prelude::*,
    render::{command::DrawCommand, path::Path, scene::Paint, texture::Texture},
    tr,
    ui::{
        IgnoreHitTest,
        theme::WidgetState,
        view::{BlitOptions, PaintCtx},
        widgets::{ButtonSize, ParagraphStyle},
    },
};
const INK: Color = Color::rgb(20, 53, 98);
const BLUE: Color = Color::rgb(11, 93, 205);
const WATER: Color = Color::rgb(86, 186, 246);
const PAPER: Color = Color::rgb(245, 251, 255);
const CLEAR: Color = Color::rgba(0, 0, 0, 0);

pub(super) struct Postcards(Texture<'static>);
impl Postcards {
    pub(super) fn open() -> Self {
        Self(
            Texture::from_mirx(include_bytes!("../../assets/coastlight.mirx"))
                .expect("flight postcard strips"),
        )
    }
}

#[derive(Clone, Copy)]
struct Ticket {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    head: i32,
    gap: i32,
    row: i32,
    font: u16,
}
fn ticket([width, height]: [u16; 2]) -> Ticket {
    let (w, h) = (i32::from(width), i32::from(height));
    let short = w.min(h);
    let (limit, gap, row, font) = match short {
        ..=109 => (180, 2, 16, 9),
        110..=159 => (220, 4, 22, 9),
        160..=209 => (240, 6, 28, 10),
        210..=269 => (308, 7, 32, 12),
        270..=399 => (354, 9, 37, 12),
        400..=559 => (422, 11, 44, 14),
        _ => (522, 14, 54, 18),
    };
    let width = (w - 2 * gap - 4).min(limit).max(0);
    let head = if short >= 210 {
        (width * 2 / 9).min(h - row * 3 - 4 * gap - 48)
    } else {
        0
    }
    .max(0);
    let height = head + 3 * row + 4 * gap;
    let top = ((h - height) / 2)
        .max((h / 20).clamp(12, 25) * 2 + if short < 185 { 6 } else { 12 })
        .min(h - height - gap);
    Ticket {
        left: (w - width) / 2,
        top,
        width,
        height,
        head,
        gap,
        row,
        font,
    }
}
impl Ticket {
    fn inner(self) -> i32 {
        self.width - 2 * self.gap
    }
    fn cell(self) -> i32 {
        (self.inner() - self.gap) / 2
    }
    fn title_size(self) -> u16 {
        if self.font <= 12 { 18 } else { 24 }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    View,
    Light,
    Formation,
    Layers,
    Fly,
}
impl Control {
    fn text(self, view: Camera, day: Daylight, count: u8, exploded: bool, tiny: bool) -> Phrase {
        match self {
            Self::View => match view {
                Camera::Overhead if tiny => tr!(en:"Top",zh:"俯瞰"),
                Camera::Overhead => tr!(en:"Overhead",zh:"俯瞰视角"),
                Camera::Chase => tr!(en:"Chase",zh:"跟随"),
                Camera::Cockpit => tr!(en:"Cockpit",zh:"座舱"),
            },
            Self::Light => match day {
                Daylight::Day => tr!(en:"Day",zh:"晴空"),
                Daylight::Sunset => tr!(en:"Sunset",zh:"黄昏"),
                Daylight::Night => tr!(en:"Night",zh:"夜晚"),
            },
            Self::Formation => match count {
                1 => tr!(en:"Solo",zh:"单机"),
                2 => tr!(en:"Pair",zh:"双机"),
                _ => tr!(en:"Trio",zh:"三机"),
            },
            Self::Layers if exploded && tiny => tr!(en:"Layers",zh:"分层"),
            Self::Layers if exploded => tr!(en:"Exploded",zh:"机身分层"),
            Self::Layers if tiny => tr!(en:"Solid",zh:"整机"),
            Self::Layers => tr!(en:"Whole jet",zh:"完整机身"),
            Self::Fly if tiny => tr!(en:"Fly",zh:"继续"),
            Self::Fly => tr!(en:"Resume",zh:"继续飞行"),
        }
    }
}
#[component]
pub(super) struct Scene {
    model: model!(FlightModel),
}

#[component]
pub(super) struct Key {
    model: model!(FlightModel),
    control: Control,
}

fn fill(p: &mut PaintCtx<'_>, area: Rect, color: Color, radius: Fixed) {
    p.draw(&DrawCommand::Fill {
        area,
        color,
        transform: p.transform(),
        radius,
        quad: None,
        opa: 255,
    });
}
#[view(component=Scene,name="Flight ticket",priority=61)]
pub(super) fn render(
    model: model!(component.model, watch(daylight, deck_size)),
    art: res!(Postcards),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let a = paint.rect();
    let layout = ticket(model.deck_size());
    let r = Fixed::from_int(layout.gap);
    fill(
        paint,
        Rect::new(a.x, a.y + Fixed::from_int(3), a.w, a.h),
        Color::rgba(3, 19, 59, 116),
        r,
    );
    fill(paint, a, PAPER, r);
    if layout.head == 0 {
        return;
    }
    let source = match model.daylight() {
        Daylight::Day => 0,
        Daylight::Sunset => 64,
        Daylight::Night => 128,
    };
    let h = Fixed::from_int(layout.head);
    let inset = Fixed::from_int(2);
    // Sample between texel centres. A clipped redraw of just the translated
    // title must choose the same row of the sky as a full ticket redraw.
    let strip = Rect::new(0, source, 288, 64).inset_uniform(Fixed::HALF);
    paint.blit_with(
        &art.0,
        Rect::new(a.x + inset, a.y + inset, a.w - inset * 2, h - inset),
        BlitOptions::new()
            .with_src_rect(strip)
            .with_radius((r - inset).max(Fixed::ZERO)),
    );
}

fn shape(p: &mut PaintCtx<'_>, path: &Path, x: Fixed, y: Fixed, k: Fixed, color: Color) {
    let pose = Transform::translate(x, y).compose(&Transform::scale(k, k));
    p.draw(&DrawCommand::FillPath {
        path,
        transform: p.transform().compose(&pose),
        paint: &Paint::Color(color),
        fill_rule: mirui::render::raster::FillRule::NonZero,
        opa: 255,
    });
}

static WING: Path = mirui::path!(
    "M 0 -10 L 2 -6 V -2 L 9 3 V 5 L 2 3 V 7 L 4 9 V 10 L 0 9 L -4 10 V 9 L -2 7 V 3 L -9 5 V 3 L -2 -2 V -6 Z"
);
static ARROW: Path = mirui::path!("M -2 -5 L 3 0 L -2 5 L -4 3 L -1 0 L -4 -3 Z");
static TRIANGLE: Path = mirui::path!("M -4 -6 L 6 0 L -4 6 Z");
static LENS: Path = mirui::path!("M -10 -5 H -5 L -3 -8 H 3 L 5 -5 H 10 V 7 H -10 Z");
static PLATE: Path = mirui::path!("M -11 0 L 0 -4 L 11 0 L 0 4 Z");
static RIDGE: Path = mirui::path!("M -11 -1 L 0 3 L 11 -1 V 2 L 0 6 L -11 2 Z");

#[view(component=Key,name="Flight switch",priority=62)]
pub(super) fn badge(
    component: component!(),
    model: model!(component.model, watch(daylight, formation, exploded)),
    paint: paint!(),
) {
    let a = paint.rect();
    let key = component.control;
    let down = paint.state() == WidgetState::Pressed;
    let fly = key == Control::Fly;
    let radius = a.h / 5;
    let body = if fly {
        if down { INK } else { BLUE }
    } else if down {
        Color::rgb(190, 222, 255)
    } else {
        Color::rgb(226, 240, 253)
    };
    let ink = if fly { PAPER } else { BLUE };
    let foot = if fly { INK } else { Color::rgb(173, 203, 235) };
    let step = (a.h / 16).max(Fixed::ONE);
    fill(paint, a, foot, radius);
    let top = if down { step } else { Fixed::ZERO };
    fill(
        paint,
        Rect::new(a.x, a.y + top, a.w, a.h - step),
        body,
        radius,
    );
    if a.w < Fixed::from_int(83) || a.h < Fixed::from_int(27) {
        return;
    }
    let k = a.h / 40;
    let x = a.x + a.h / 2;
    let y = a.y + a.h / 2 + top - step / 2;
    if !fly {
        shape(paint, &ARROW, a.x + a.w - a.h / 3, y, k, BLUE);
    }
    let dot = |p: &mut PaintCtx<'_>, x: Fixed, y: Fixed, r: Fixed, c: Color| {
        fill(p, Rect::new(x - r, y - r, r * 2, r * 2), c, r)
    };
    match key {
        Control::View => {
            shape(paint, &LENS, x, y, k, ink);
            dot(paint, x, y, k * 5, PAPER);
            dot(paint, x, y, k * 3, ink);
        }
        Control::Layers => {
            if model.exploded() {
                shape(paint, &RIDGE, x, y + k * 6, k, ink);
                shape(paint, &RIDGE, x, y - k, k, WATER);
                shape(paint, &PLATE, x, y - k * 7, k, ink);
            } else {
                shape(paint, &WING, x, y, k, ink);
                fill(paint, Rect::new(x - k, y + k * 6, k * 2, k * 5), WATER, k);
            }
        }
        Control::Light => match model.daylight() {
            Daylight::Night => {
                dot(paint, x, y, k * 9, ink);
                dot(paint, x + k * 4, y - k * 3, k * 8, body);
                dot(paint, x + k * 5, y - k * 4, k * 2, ink);
            }
            Daylight::Sunset => {
                dot(paint, x, y, k * 8, Color::rgb(234, 72, 53));
                fill(
                    paint,
                    Rect::new(x - k * 10, y + k * 2, k * 20, k * 8),
                    body,
                    Fixed::ZERO,
                );
                fill(
                    paint,
                    Rect::new(x - k * 11, y + k * 2, k * 22, k * 2),
                    ink,
                    k,
                );
                fill(
                    paint,
                    Rect::new(x - k * 7, y + k * 6, k * 14, k * 2),
                    WATER,
                    k,
                );
            }
            Daylight::Day => {
                dot(paint, x, y, k * 6, Color::rgb(249, 129, 25));
                for (dx, dy) in [
                    (0, 10),
                    (7, 7),
                    (10, 0),
                    (7, -7),
                    (0, -10),
                    (-7, -7),
                    (-10, 0),
                    (-7, 7),
                ] {
                    dot(
                        paint,
                        x + k * dx,
                        y + k * dy,
                        k * 3 / 2,
                        Color::rgb(249, 129, 25),
                    );
                }
            }
        },
        Control::Formation => {
            let n = model.formation();
            if n == 1 {
                shape(paint, &WING, x, y, k * 4 / 5, ink);
                for side in [-1, 1] {
                    dot(paint, x + k * 9 * side, y + k * 7, k * 2, WATER);
                }
            } else {
                let shift = if n == 2 { k * 5 } else { Fixed::ZERO };
                shape(paint, &WING, x + shift, y - k * 5, k * 3 / 5, ink);
                shape(paint, &WING, x - k * 7 + shift / 2, y + k * 5, k / 2, ink);
                if n == 3 {
                    shape(paint, &WING, x + k * 7, y + k * 5, k / 2, ink);
                }
            }
        }
        Control::Fly => shape(paint, &TRIANGLE, x, y, k, ink),
    }
}
#[compose]
fn setting(model: model!(FlightModel), key: Control) -> Entity {
    let ink = if key == Control::Fly { PAPER } else { INK };
    ui! {
        Button (
            id: match key {
                Control::View => "flight_camera",
                Control::Light => "flight_time",
                Control::Formation => "flight_team",
                Control::Layers => "flight_layers",
                Control::Fly => "flight_resume",
            },
            text: ${
                key.text(
                    model.view(),
                    model.daylight(),
                    model.formation(),
                    model.exploded(),
                    model.deck_size()[0] < 256,
                )
            },
            capacity: 16,
            width: ${
                if key == Control::Fly {
                    ticket(model.deck_size()).inner()
                } else {
                    ticket(model.deck_size()).cell()
                }
            },
            height: ${ ticket(model.deck_size()).row },
            shrink: 0,
            size: ButtonSize::Compact,
            padding: 0,
            font: FLIGHT_FONT,
            font_size: ${ ticket(model.deck_size()).font },
            text_color: ink,
            pressed_text_color: ink,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            border_radius: 5
        ) [
            Key {
                model: model.clone(),
                control: key,
            },
        ] on Tap {
            if model.paused() {
                match key {
                    Control::View => model.cycle_view(),
                    Control::Light => model.cycle_light(),
                    Control::Formation => model.cycle_formation(),
                    Control::Layers => model.toggle_layers(),
                    Control::Fly => model.toggle_pause(),
                }
            }
        }
    }
}

#[compose]
pub(super) fn flight_ticket(model: model!(FlightModel)) -> Entity {
    ui! {
        Column (
            id: "flight_ticket",
            visible: ${ model.paused() && model.deck_size().into_iter().min().unwrap_or(0) >= 96 },
            left: ${ ticket(model.deck_size()).left },
            top: ${ ticket(model.deck_size()).top },
            width: ${ ticket(model.deck_size()).width },
            height: ${ ticket(model.deck_size()).height },
            row_gap: ${ ticket(model.deck_size()).gap },
            justify: JustifyContent::Center,
            align: AlignItems::Center
        ) [
            Scene { model: model.clone() },
        ] {
            Text (
                tr!(en : "Flight paused", zh : "暂停飞行"),
                id: "flight_paused",
                visible: ${ ticket(model.deck_size()).head != 0 },
                width: ${ ticket(model.deck_size()).width - ticket(model.deck_size()).gap * 4 },
                height: ${ (ticket(model.deck_size()).head - ticket(model.deck_size()).gap).max(0) },
                font: FLIGHT_FONT,
                font_size: ${ ticket(model.deck_size()).title_size() },
                shrink: 0,
                text_color: Color::rgb(255, 255, 255),
                paragraph: ParagraphStyle::label_start()
            ) [
                IgnoreHitTest,
            ]
            Row (
                width: ${ ticket(model.deck_size()).inner() },
                height: ${ ticket(model.deck_size()).row },
                shrink: 0,
                justify: JustifyContent::SpaceBetween
            ) {
                setting (model.clone(), Control::View)
                setting (model.clone(), Control::Light)
            }
            Row (
                width: ${ ticket(model.deck_size()).inner() },
                height: ${ ticket(model.deck_size()).row },
                shrink: 0,
                justify: JustifyContent::SpaceBetween
            ) {
                setting (model.clone(), Control::Formation)
                setting (model.clone(), Control::Layers)
            }
            setting (model, Control::Fly)
        } on Tap { }
    }
}
