//! Pixel details painted behind the regular buttons and labels.
use super::art::*;
use super::finish::Mark;
use super::layout::Layout;
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::shell_town::{Command, Fitting, Menu, Page, Pair, Town};
use crate::prelude::*;

pub(super) const PENNANT: u8 = 12;
const TICK: u8 = 13;
pub(super) const SAIL: u8 = 16;
pub(super) fn card(
    p: &mut PlayPainter<'_, '_>,
    art: &Artwork,
    r: Rect,
    icon: Rect,
    m: Menu,
    i: u8,
) {
    let rig = m.outfit.rig;
    let (id, unlocked) = match m.page {
        Page::Sails => (i, (0..6).any(|k| rig.owns(i * 6 + k))),
        Page::Patterns => {
            let id = m.outfit.pattern(i);
            (SAIL + id, rig.owns(id))
        }
        Page::Passage if i == 0 => {
            art.actors.draw(p, BOAT, icon);
            return;
        }
        Page::Passage => {
            art.actors.draw(p, URCHIN, icon);
            (PENNANT, true)
        }
        _ => (m.outfit.offers.item(i).index(), true),
    };
    let icon = if m.page == Page::Passage {
        Rect::new(icon.x + icon.w * 2 / 3, icon.y, icon.w / 2, icon.h / 2)
    } else {
        icon
    };
    art.tackle
        .overlay(p, id, icon, if unlocked { 255 } else { 122 });
    let d = (icon.h / 2).min(Fixed::from_int(18));
    let badge = Rect::new(
        r.x + r.w - d - Fixed::from_int(4),
        r.y + Fixed::from_int(4),
        d,
        d,
    );
    if !unlocked {
        art.actors.draw(p, LOCK, badge);
    } else if m.selection == i {
        art.tackle.draw(p, TICK, badge);
    }
    if m.page == Page::Refit {
        let origin = Rect::new(r.x + Fixed::from_int(7), r.y + Fixed::from_int(7), 7, 7);
        let radius = if id < 6 {
            Fixed::from_int(4)
        } else {
            Fixed::ZERO
        };
        p.border(
            origin,
            if m.selection == i { INK } else { DIM },
            Fixed::ONE,
            radius,
        );
    }
}
pub(super) fn badges(
    p: &mut PlayPainter<'_, '_>,
    art: &Artwork,
    r: Rect,
    l: Layout,
    m: Menu,
    c: Command,
) {
    let h = Fixed::from_int(i32::from(l.body));
    let mid = (r.y + (r.h - h) / 2).floor();
    let left = Rect::new(r.x + Fixed::from_int(7), mid, h, h);
    let right = Rect::new(r.x + r.w - h - Fixed::from_int(7), mid, h, h);
    let o = m.outfit.offers;
    match c {
        Command::Side => {
            let pair = m.outfit.rig.sides[o.right as usize];
            let existing = match o.item(m.selection) {
                Fitting::Trigger(_) => pair.tool.map(Fitting::Tool),
                Fitting::Tool(_) => pair.trigger.map(Fitting::Trigger),
            };
            if let Some(part) = existing {
                art.tackle.draw(p, part.index(), left);
            } else {
                p.border(left, DIM, Fixed::ONE, h / 2);
                let x = if o.right {
                    left.x + h - Fixed::from_int(2)
                } else {
                    left.x - Fixed::from_int(2)
                };
                p.fill(
                    Rect::new(x, left.y + h / 2 - Fixed::from_int(2), 4, 4),
                    CYAN,
                    Fixed::ZERO,
                );
            }
            art.marks.draw(p, Mark::Swap as u8, right);
        }
        Command::Keep if !o.more => {
            p.border(
                left,
                if o.keep { INK } else { DIM },
                Fixed::ONE,
                Fixed::ZERO,
            );
            if o.keep {
                art.tackle.draw(p, TICK, left);
            }
            let unit = Rect::new(r.x + r.w - h * 2 - Fixed::ONE, mid, h, h);
            art.actors.draw(p, WOOD, unit);
            art.tackle.draw(
                p,
                14,
                Rect::new(right.x + h / 4, mid - h / 5, h * 3 / 2, h * 3 / 2),
            );
        }
        Command::Keep => art.tackle.draw(p, TICK, left),
        _ => {}
    }
}

// Reserve the gap in the regular button text so its hit target, focus
// and press behavior stay the same as every other action in the game.
pub(super) fn price(
    p: &mut PlayPainter<'_, '_>,
    art: &Artwork,
    r: Rect,
    l: Layout,
    name: &str,
    n: u16,
) {
    let em = Fixed::from_int(i32::from(l.body));
    // The bundled font uses full-width Chinese and tabular numbers.
    let width = if name.is_ascii() {
        em * name.len() as i32 / 2
    } else {
        em * name.chars().count() as i32
    };
    let digits = em * (n.max(1).ilog10() as i32 + 1) * 5 / 9;
    let size = (em * 11 / 12).floor();
    let x = (r.x + (r.w + width - digits - size) / 2).floor();
    art.actors.draw(
        p,
        WOOD,
        Rect::new(x, (r.y + (r.h - size) / 2).floor(), size, size),
    );
}

impl Frame<'_, '_, '_> {
    pub(super) fn part(&mut self, id: u8, x: i32, y: i32, d: i32) {
        let r = self.center(x, y, d, d);
        self.art.tackle.draw(&mut self.p, id, r);
    }

    pub(super) fn ship(&mut self, g: &Town, x: i32, y: i32, d: i32) {
        self.actor(BOAT, x, y, d);
        if let Some(pattern) = g.outfit.rig.displayed.checked_sub(1) {
            self.part(SAIL + pattern, x + d / 8, y - d / 5, (d / 2).max(16));
        }
    }

    pub(super) fn inventory(&mut self, g: &Town) {
        let (w, h) = (self.w, self.h);
        let area = self.bounds(0, 0, w, h);
        self.art.faces.case(&mut self.p, Face::Inset as u8, area);
        let d = (w / 4).min(h * 2 / 3).min(114);
        self.crab(g, w / 2, h / 2 + d / 8, d);
        if g.page == Page::Hold {
            self.actor(CHEST, w / 5, h / 2, d * 3 / 4);
            self.actor(BOAT, w * 4 / 5, h / 2, d);
            for i in 0..i32::from(g.outfit.offers.bundles) {
                self.actor(WOOD, w * 4 / 5 + (i - 1) * d / 3, h / 2 + d / 3, d * 2 / 5);
            }
            return;
        }
        for (i, pair) in g.outfit.rig.sides.into_iter().enumerate() {
            let x = if i == 0 { w / 5 } else { w * 4 / 5 };
            self.side(pair, x, h / 2, d * 2 / 3, false);
        }
    }

    fn side(&mut self, pair: Pair, x: i32, y: i32, d: i32, on: bool) {
        let hue = if on { CYAN } else { DIM };
        for (k, part) in [
            pair.trigger.map(Fitting::Trigger),
            pair.tool.map(Fitting::Tool),
        ]
        .into_iter()
        .enumerate()
        {
            let y = y + if k == 0 { -d * 3 / 5 } else { d * 3 / 5 };
            let box_area = self.center(x, y, d, d);
            self.p.border(
                box_area,
                hue,
                Fixed::ONE,
                if k == 0 {
                    box_area.w / 2
                } else {
                    Fixed::from_int(2)
                },
            );
            if let Some(p) = part {
                self.part(p.index(), x, y, d * 4 / 5);
            }
        }
    }

    pub(super) fn bench(&mut self, g: &Town, l: Layout) {
        let p = l.panel(g.page);
        self.fill(0, 0, l.w, l.h, INK);
        let card = self.bounds(p.x, 0, p.width, l.h);
        self.art.faces.case(&mut self.p, Face::Panel as u8, card);
        let (x, y, w, h) = if p.x > 0 {
            (0, 0, p.x, l.h)
        } else {
            (0, l.top, l.w, p.y - l.top)
        };
        if h < 36 {
            return;
        }
        let r = self.bounds(x, y, w, h);
        self.art.water[3].region(&mut self.p, Rect::new(0, 0, 256, 256), r);
        self.fill(x, y, w, h, INK.scale_alpha(76));
        let pair = match g.page {
            Page::Refit => g.outfit.preview(g.selection),
            Page::Patterns => Pair::from_pattern(g.outfit.pattern(g.selection)),
            _ => Pair::default(),
        };
        let d = (h * 3 / 5).min(w * 2 / 5).clamp(30, 112);
        let cy = y + h / 2;
        let t = g.postcard_time();
        let bob = wobble(t, 84, 2);
        if g.page == Page::Passage {
            self.coast(
                super::scene::coast_id(
                    crate::gallery::play::shell_town::Outfit::next_sea(g.trip).route,
                ),
                x + w / 2,
                cy,
                d,
            );
            self.actor(BOAT, x + w / 2 - d / 2, cy + d / 5, d * 2 / 3);
            if g.selection == 1 {
                self.actor(URCHIN, x + w / 2 + d / 2, cy, d / 2);
                self.part(PENNANT, x + w / 2 + d / 2 + 6, cy - d / 4, d / 3);
            }
        } else if pair != Pair::default() {
            let sign = if g.page == Page::Refit && !g.outfit.offers.right {
                -1
            } else {
                1
            };
            let wide = w > 125;
            let here = x + w / 2 - if wide { sign * w / 6 } else { 0 };
            let there = x + w / 2 + if wide { sign * w / 4 } else { 0 };
            let y0 = if wide { cy } else { cy + h / 5 };
            let y1 = if wide { cy } else { cy - h / 5 };
            self.crab(g, here, y0 + bob + d / 9, d);
            self.demo(pair, (here, y0), (there, y1), d, t);
            if h >= 188 && w >= 160 {
                self.side(pair, x + w / 2 + sign * (w / 2 - 26), y + h - 47, 28, true);
            }
        } else {
            self.actor(BOAT, x + w / 2, cy, d);
            let id = if g.page == Page::Sails {
                Some(g.selection)
            } else {
                g.outfit.rig.displayed.checked_sub(1).map(|i| SAIL + i)
            };
            if let Some(i) = id {
                self.part(i, x + w / 2 + d / 4, cy - d / 3, d / 2);
            }
        }
    }
}
