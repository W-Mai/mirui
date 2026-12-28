//! The same measured geometry drives hit tests, stick travel and paint.
use crate::{
    flight::{Pad, View},
    gameplay::FlightModel,
};
use mirui::{
    render::{
        command::DrawCommand,
        path::Path,
        scene::{LineCap, LineJoin, Paint},
    },
    types::{Color, Fixed, Point, Rect, Transform},
    ui::view::PaintCtx,
};

#[derive(Clone, Copy)]
struct Disc {
    at: Point,
    r: Fixed,
}
impl Disc {
    fn at(x: Fixed, y: Fixed, r: Fixed) -> Self {
        Self {
            at: Point::new(x, y),
            r,
        }
    }
    fn offset(self, at: Point) -> [Fixed; 2] {
        [at.x - self.at.x, at.y - self.at.y]
    }
    fn contains(self, at: Point) -> bool {
        let [x, y] = self.offset(at);
        let r = self.r + Fixed::from_int(3);
        x.abs() <= r && y.abs() <= r && x * x + y * y <= r * r
    }
    fn paint(self, paint: &mut PaintCtx<'_>, alpha: u8, pressed: bool) {
        let r = if pressed { self.r - Fixed::ONE } else { self.r };
        let area = Rect::new(self.at.x - r, self.at.y - r, r * 2, r * 2);
        let transform = paint.transform();
        paint.draw(&DrawCommand::Fill {
            area,
            transform,
            quad: None,
            radius: r,
            opa: if pressed { 201 } else { alpha },
            color: if pressed {
                Color::rgb(23, 103, 205)
            } else {
                Color::rgb(8, 38, 88)
            },
        });
        paint.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            radius: r,
            opa: 218,
            color: WHITE,
            width: (r / 16).max(Fixed::ONE),
        });
    }
    fn symbol(self, paint: &mut PaintCtx<'_>, path: &Path, pressed: bool) {
        let scale = (if pressed {
            self.r - Fixed::from_int(2)
        } else {
            self.r
        }) / 16;
        let pose =
            Transform::translate(self.at.x, self.at.y).compose(&Transform::scale(scale, scale));
        paint.draw(&DrawCommand::StrokePath {
            path,
            transform: paint.transform().compose(&pose),
            paint: &Paint::Color(WHITE),
            width: Fixed::from_ratio(9, 4),
            opa: 245,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: Fixed::from_int(4),
            dash: &[],
        });
    }
}

pub(super) struct Deck {
    camera: Disc,
    pause: Disc,
    stick: Disc,
    boost: Disc,
    roll: Disc,
    room: bool,
    tiny: bool,
}

impl Deck {
    pub(super) fn new(rect: Rect) -> Self {
        let short = rect.w.min(rect.h);
        let half = (short / 20).clamp(Fixed::from_int(12), Fixed::from_int(25));
        let space = if short < Fixed::from_int(185) {
            Fixed::from_int(4)
        } else {
            Fixed::from_int(9)
        };
        let rim = half * 3 / 2;
        let left = rect.x + space;
        let right = rect.x + rect.w - space;
        let top = rect.y + space;
        let bottom = rect.y + rect.h - space;
        Self {
            pause: Disc::at(right - half, top + half, half),
            camera: if short < Fixed::from_int(160) {
                Disc::at(right - half, top + half * 3 + space, half)
            } else {
                Disc::at(right - half * 3 - space, top + half, half)
            },
            stick: Disc::at(left + half * 2, bottom - half * 2, half * 2),
            boost: Disc::at(right - rim, bottom - rim, rim),
            roll: Disc::at(right - rim * 3 - space, bottom - rim, rim),
            room: short >= Fixed::from_int(185),
            tiny: short < Fixed::from_int(96),
        }
    }
    pub(super) fn hit(&self, point: Point) -> Option<Pad> {
        if self.tiny {
            return None;
        }
        if self.pause.contains(point) {
            return Some(Pad::Pause);
        }
        if self.camera.contains(point) {
            return Some(Pad::Camera);
        }
        if self.room {
            if self.boost.contains(point) {
                return Some(Pad::Boost);
            }
            if self.roll.contains(point) {
                return Some(Pad::Roll);
            }
            if self.stick.contains(point) {
                return Some(Pad::Stick);
            }
        }
        None
    }
    pub(super) fn stick(&self, point: Point) -> [Fixed; 2] {
        let [x, y] = self
            .stick
            .offset(point)
            .map(|value| (value * 3 / (self.stick.r * 2)).clamp(-Fixed::ONE, Fixed::ONE));
        let length = (x * x + y * y).sqrt();
        if length < Fixed::from_ratio(1, 10) {
            return [Fixed::ZERO; 2];
        }
        let scale = length.max(Fixed::ONE);
        [x / scale, y / scale]
    }
    pub(super) fn draw(&self, model: &FlightModel, paint: &mut PaintCtx<'_>) {
        if model.autoplay() || self.tiny {
            return;
        }
        let controls = &model.flight.controls;
        let pad = controls.contact.map(|(_, target)| target);
        let steering = controls.stick_id.is_some();
        let button = |paint: &mut PaintCtx<'_>, disc: Disc, action: Pad, icon: &Path| {
            let active = pad == Some(action);
            disc.paint(paint, 114, active);
            disc.symbol(paint, icon, active);
        };
        if model.paused() {
            paint.draw(&DrawCommand::Fill {
                area: paint.rect(),
                transform: paint.transform(),
                quad: None,
                radius: Fixed::ZERO,
                opa: 75,
                color: Color::rgb(0, 17, 63),
            });
            button(paint, self.pause, Pad::Pause, &PLAY);
            return;
        }
        button(paint, self.pause, Pad::Pause, &PAUSE);
        button(paint, self.camera, Pad::Camera, &CAMERA);
        if !self.room {
            return;
        }
        // In the cockpit show instruments through the idle controls. Keep
        // their full tap areas and bring the active one to the foreground.
        let glass = model.view() == View::Cockpit;
        let compact = |mut d: Disc, target: Pad| {
            if glass && pad != Some(target) && !(target == Pad::Stick && steering) {
                d.r = d.r * 4 / 5;
            }
            d
        };
        button(paint, compact(self.boost, Pad::Boost), Pad::Boost, &BOOST);
        button(paint, compact(self.roll, Pad::Roll), Pad::Roll, &ROLL);
        let disc = compact(self.stick, Pad::Stick);
        disc.paint(paint, 62, false);
        disc.symbol(paint, &DIRECTIONS, false);
        let travel = disc.r * 3 / 5;
        let [x, y] = controls.stick.map(|delta| delta * travel);
        let knob = disc.r / 3;
        let at = Point::new(disc.at.x + x, disc.at.y + y);
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(at.x - knob, at.y - knob, knob * 2, knob * 2),
            transform: paint.transform(),
            quad: None,
            color: WHITE,
            opa: if steering { 235 } else { 145 },
            radius: knob,
        });
    }
}

const WHITE: Color = Color::rgb(250, 253, 255);
static CAMERA: Path = mirui::path!(
    "M -8 -4 H -4 L -2 -7 H 2 L 4 -4 H 8 V 6 H -8 Z M 3 1 C 3 5 -3 5 -3 1 C -3 -3 3 -3 3 1 Z"
);
static PAUSE: Path = mirui::path!("M -3 -6 V 6 M 3 -6 V 6");
static PLAY: Path = mirui::path!("M -4 -7 L 7 0 L -4 7 Z");
static BOOST: Path = mirui::path!("M -6 -6 L 0 0 L -6 6 M 2 -6 L 8 0 L 2 6");
static ROLL: Path = mirui::path!("M 6 -1 C 4 -10 -8 -8 -7 1 C -7 6 -1 9 4 6 M 1 -2 L 6 -1 L 7 -6");
static DIRECTIONS: Path = mirui::path!(
    "M -1 -12 L 0 -13 L 1 -12 M -1 12 L 0 13 L 1 12 M -12 -1 L -13 0 L -12 1 M 12 -1 L 13 0 L 12 1"
);
