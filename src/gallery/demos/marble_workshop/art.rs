//! Indexed planes live in flash. A board only retains borrowed views of
//! them. Even a rotating launcher uses the same unmodified atlas cell.
use crate::gallery::play::art::{Backdrop, Tiles};
use crate::gallery::play::marble_workshop::{Marble, Theme, Workshop};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::plane::Vec2;
use crate::prelude::*;
use crate::ui::view::PaintCtx;

pub(super) const INK: Color = Color::rgb(9, 23, 52);
pub(super) const WHITE: Color = Color::rgb(255, 252, 236);
pub(super) const GOLD: Color = Color::rgb(255, 215, 109);
pub(super) const ICE: Color = Color::rgb(111, 233, 255);
pub(super) const RED: Color = Color::rgb(255, 64, 77);

pub(super) fn f(x: i32) -> Fixed {
    Fixed::from_int(x)
}
pub(super) fn xy(x: i32, y: i32) -> Vec2 {
    Vec2::new(f(x), f(y))
}
pub(super) fn rect(v: Vec2, w: i32, h: i32) -> Rect {
    Rect::new(v.x - f(w) / 2, v.y - f(h) / 2, w, h)
}
pub(super) fn swing(t: u32, rate: u32) -> Fixed {
    Fixed::sin_deg(f((t.wrapping_mul(rate) % 360) as i32))
}

macro_rules! sheet {
    ($name:literal) => {
        include_bytes!(concat!("../assets/marble_workshop/", $name, ".mirx"))
    };
}
pub(super) struct Artwork {
    pub(super) pieces: [Tiles; 12],
    pub(super) bases: [Option<Backdrop>; 12],
    pub(super) vinyl: Backdrop,
    pub(super) barrels: Backdrop,
    pub(super) poses: Tiles,
    pub(super) plates: Tiles,
    pub(super) rails: Backdrop,
    pub(super) bends: Backdrop,
    pub(super) hud: Tiles,
    pub(super) keys: Tiles,
}

impl Artwork {
    pub(super) fn open() -> Self {
        Self {
            pieces: [
                Tiles::open(sheet!("A"), 64),
                Tiles::open(sheet!("B"), 64),
                Tiles::open(sheet!("C"), 64),
                Tiles::open(sheet!("D"), 64),
                Tiles::open(sheet!("E"), 64),
                Tiles::open(sheet!("F"), 64),
                Tiles::open(sheet!("G"), 64),
                Tiles::open(sheet!("H"), 64),
                Tiles::open(sheet!("I"), 64),
                Tiles::open(sheet!("J"), 64),
                Tiles::open(sheet!("K"), 64),
                Tiles::open(sheet!("L"), 64),
            ],
            bases: [
                Some(Backdrop::open(sheet!("A-field"))),
                Some(Backdrop::open(sheet!("B-field"))),
                Some(Backdrop::open(sheet!("C-field"))),
                Some(Backdrop::open(sheet!("D-field"))),
                None,
                Some(Backdrop::open(sheet!("F-field"))),
                Some(Backdrop::open(sheet!("G-field"))),
                Some(Backdrop::open(sheet!("H-field"))),
                Some(Backdrop::open(sheet!("I-field"))),
                None,
                Some(Backdrop::open(sheet!("K-field"))),
                None,
            ],
            vinyl: Backdrop::open(sheet!("LP")),
            barrels: Backdrop::open(sheet!("barrels")),
            poses: Tiles::open(sheet!("poses"), 48),
            plates: Tiles::open(sheet!("plates"), 40),
            rails: Backdrop::open(sheet!("rails")),
            bends: Backdrop::open(sheet!("bends")),
            hud: Tiles::open(sheet!("hud"), 64),
            keys: Tiles::open(sheet!("keys"), 48),
        }
    }

    pub(super) fn marble(
        &self,
        p: &mut PlayPainter<'_, '_>,
        theme: Theme,
        kind: Marble,
        area: Rect,
        alpha: u8,
    ) {
        if kind == Marble::Plain {
            self.pieces[theme as usize].overlay(p, 8, area, alpha);
        } else {
            self.hud.overlay(p, kind as u8 - 1, area, alpha);
        }
    }
}

pub(super) struct Frame<'a, 'b, 'c> {
    pub(super) p: PlayPainter<'a, 'b>,
    pub(super) art: &'c Artwork,
    pub(super) theme: Theme,
    pub(super) sheet: &'c Tiles,
    pub(super) t: u32,
    pub(super) tick: u32,
    pub(super) area: Rect,
    pub(super) camera: Fixed,
    bounds: Rect,
}

impl<'a, 'b, 'c> Frame<'a, 'b, 'c> {
    pub(super) fn new(paint: &'a mut PaintCtx<'b>, art: &'c Artwork, w: &Workshop) -> Self {
        let bounds = paint.rect();
        let left = f(128) - w.half;
        let top = f(256) - w.height;
        let transform = paint.transform();
        Self {
            p: PlayPainter::new(paint, transform),
            art,
            bounds,
            theme: w.run.theme,
            sheet: &art.pieces[w.run.theme as usize],
            t: w.ambient(),
            tick: w.tick,
            area: Rect::new(left, top, w.half * 2, w.height),
            camera: w.camera,
        }
    }

    pub(super) fn local(&self, v: Vec2) -> Vec2 {
        Vec2::new(v.x, v.y - self.camera)
    }
    // Place blits in widget coordinates so BASIC only ever sees translations.
    // Snap centres and extents separately to keep idle sprites from pulsing.
    pub(super) fn screen(&self, r: Rect) -> Rect {
        let x =
            self.bounds.x + ((r.x - self.area.x + r.w / 2) * self.bounds.w / self.area.w).round();
        let y =
            self.bounds.y + ((r.y - self.area.y + r.h / 2) * self.bounds.h / self.area.h).round();
        let w = (r.w * self.bounds.w / self.area.w).round().max(Fixed::ONE);
        let h = (r.h * self.bounds.h / self.area.h).round().max(Fixed::ONE);
        Rect::new(x - (w / 2).floor(), y - (h / 2).floor(), w, h)
    }
    pub(super) fn visible(&self, r: Rect) -> bool {
        self.p.visible(self.screen(r))
    }
    pub(super) fn still(&mut self, i: u8, v: Vec2, w: i32, h: i32) {
        let r = self.screen(rect(v, w, h));
        self.sheet.draw(&mut self.p, i, r);
    }
    pub(super) fn pose(&mut self, i: u8, v: Vec2, w: i32, h: i32) {
        let r = self.screen(rect(v, w, h));
        self.art.poses.draw(&mut self.p, i, r);
    }
    pub(super) fn ring(&mut self, v: Vec2, r: i32, c: Color) {
        let area = self.screen(rect(v, r * 2, r * 2));
        if self.p.visible(area) {
            self.p.border(
                area,
                c,
                (self.bounds.w / self.area.w).max(Fixed::ONE),
                area.w / 2,
            );
        }
    }
    pub(super) fn bead(&mut self, v: Vec2, r: Fixed, c: Color) {
        let b = self.screen(Rect::new(v.x - r, v.y - r, r * 2, r * 2));
        if self.p.visible(b) {
            self.p.fill(b, c, b.w / 2);
        }
    }
    // A stroke is optional on small devices. Emit one solid span per
    // rise, including the endpoints. Even a long wire is a few rectangles.
    pub(super) fn line(&mut self, a: Vec2, b: Vec2, c: Color, width: Fixed) {
        let aa = self.screen(Rect::new(a.x, a.y, 0, 0));
        let bb = self.screen(Rect::new(b.x, b.y, 0, 0));
        let mut x = aa.x.to_int();
        let mut y = aa.y.to_int();
        let mut u = bb.x.to_int();
        let mut v = bb.y.to_int();
        let steep = (v - y).abs() > (u - x).abs();
        if steep {
            core::mem::swap(&mut x, &mut y);
            core::mem::swap(&mut u, &mut v);
        }
        if x > u {
            core::mem::swap(&mut x, &mut u);
            core::mem::swap(&mut y, &mut v);
        }
        let steps = (v - y).abs();
        let fat = (width * self.bounds.w / self.area.w)
            .round()
            .to_int()
            .max(1);
        let mut prev = x;
        for j in 0..=steps {
            let end = if j == steps {
                u
            } else {
                x + ((u - x) * (2 * j + 1) + steps) / (2 * steps)
            };
            let row = y + (v - y).signum() * j - fat / 2;
            let from = prev - fat / 2;
            let span = end - prev + fat;
            let area = if steep {
                Rect::new(row, from, fat, span)
            } else {
                Rect::new(from, row, span, fat)
            };
            if self.p.visible(area) {
                self.p.fill(area, c, Fixed::ZERO);
            }
            prev = end + 1;
        }
    }
}
