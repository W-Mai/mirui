//! A narrow surface highlight crosses the actor, leaving a muted silhouette
//! below the water. Wavelets and footprints are drawn in world space.
use super::art::*;
use crate::gallery::play::shell_town::{Arena, Burst, Effect, RIPPLE, SWELL};
use crate::prelude::{Color, Rect};

const GLASS: Color = Color::rgb(96, 232, 255);
const CREST: Color = Color::rgb(241, 255, 255);
const DEEP: Color = Color::rgb(6, 107, 169);

impl Frame<'_, '_, '_> {
    pub(super) fn immersed(&mut self, id: u8, area: Rect, waterline: i32, opacity: u8) {
        let y = self.bounds(0, waterline, 1, 1).y;
        self.art
            .actors
            .split(&mut self.p, id, area, y, [opacity, opacity / 5]);
    }

    // Broken glints curve up around each side, with a cool shadow under
    // the hull. The two ends break at different times.
    pub(super) fn foam(&mut self, x: i32, y: i32, r: i32, alpha: u8) {
        let tick = self.t.wrapping_add(x.unsigned_abs() / 2);
        let dy = wobble(tick, 63, 1);
        let pale = GLASS.scale_alpha(alpha);
        let light = CREST.scale_alpha(alpha);
        let q = (r / 3).max(2);
        self.fill(x - r + 2, y, r * 2 - 4, 2, DEEP.scale_alpha(alpha / 2));
        self.fill(x - q - 1, y + 1, 2 * q + 3, 1, pale);
        self.fill(x - q / 2 + dy * 2, y + 2, q + 1, 1, light);
        for i in [-1, 1] {
            let sway = dy * i;
            let flank = x + i * (r - 2);
            self.fill(flank - 3, y - 1, 6, 2, pale);
            self.fill(flank - 2, y - 2, 4, 1, light);
            let side = x + i * (r * 2 / 3);
            self.fill(side - q / 2 - 1, y, q + 3, 1, light);
            self.fill(side - q / 2 - i * 2, y + 1, q, 1, pale);
            self.fill(flank + i * (4 + sway) - 1, y - 3 + sway, 3, 1, pale);
            if r >= 15 {
                self.fill(flank + i * (6 - sway) - 1, y - 5, 2, 1, light);
            }
        }
    }

    pub(super) fn breaker(&mut self, sea: &Arena, line: i32) {
        let band = SWELL + 20;
        if !self
            .p
            .visible(self.bounds(0, line - band, self.w, band * 2))
        {
            return;
        }
        let mut x = (-sea.coast.x).rem_euclid(RIPPLE) - RIPPLE;
        while x < self.w {
            let y = sea.crest(x, line);
            if self.p.visible(self.bounds(x - 15, y - 16, 34, 37)) {
                let key = (x + sea.coast.x).div_euclid(RIPPLE);
                let f = sea.coast.variant(key, 93);
                let phase = i32::from(sea.elapsed);
                let spray = (key + phase / 2).rem_euclid(7);
                let crest = (f & 3) as i32;
                let wash = 6 + ((f >> 9) & 7) as i32;
                self.fill(x, y - 5, RIPPLE, 5, GLASS.scale_alpha(118));
                self.fill(x, y - 3, RIPPLE, 6, GLASS.scale_alpha(216));
                self.fill(x, y + 3, RIPPLE, wash, GLASS.scale_alpha(89));
                self.fill(
                    x,
                    y - 3 - crest / 2,
                    RIPPLE,
                    3 + crest,
                    CREST.scale_alpha(225),
                );
                self.fill(x, y + 3 + crest, RIPPLE, 1, CREST.scale_alpha(169));
                if key.rem_euclid(4) == 0 {
                    let sprite = self.center(x + 3, y, 20 + wash, 9 + crest);
                    self.art.strand.overlay(&mut self.p, 13, sprite, 204);
                }
                if spray <= 2 {
                    self.fill(x, y - 5 - spray - crest, 2, 2, CREST);
                    self.fill(x + 1, y + wash + 3, 3, 1, CREST.scale_alpha(180));
                }
            }
            x += RIPPLE;
        }
    }

    pub(super) fn tracks(&mut self, b: &Burst) {
        let (x, y) = xy(b.pos);
        let ttl = i32::from(b.ttl);
        match b.effect {
            Effect::Scuff => {
                let ink = Color::rgba(128, 57, 57, b.ttl * 3);
                self.fill(x - 2, y, 4, 2, ink);
                self.fill(x - 2, y - 2, 1, 1, ink);
                self.fill(x + 1, y - 2, 1, 1, ink);
            }
            Effect::Wake => {
                let age = 27 - ttl;
                let a = b.ttl * 8;
                let [dx, dy] = b.heading.map(i32::from);
                // A widening V, shortened on the vertical axis by the
                // perspective of the board. The centre settles first.
                for sign in [-1, 1] {
                    let span = (14 + age / 2) * sign;
                    let drift = age / 3;
                    let u = x - (dy * span + dx * drift) / 32;
                    let v = y + (dx * span - dy * drift) / 52;
                    self.fill(u - 3, v, 7, 2, GLASS.scale_alpha(a / 2));
                    self.fill(u - 2, v, 5, 1, CREST.scale_alpha(a));
                    self.fill(u - 2 + dx / 6, v + dy / 8, 3, 1, GLASS.scale_alpha(a));
                    self.fill(
                        u - 1 - dx / 8,
                        v - 2 - dy / 12,
                        2,
                        1,
                        CREST.scale_alpha(a / 2),
                    );
                }
            }
            Effect::Ripple => {
                let age = 22 - ttl;
                let r = 13 + age;
                let a = b.ttl * 9;
                let rise = age * (22 - age) / 11;
                for i in [-1, 1] {
                    let u = x + i * r;
                    self.fill(u - 2, y - 2, 4, 3, GLASS.scale_alpha(a));
                    self.fill(u - 3, y, 6, 1, CREST.scale_alpha(a));
                    self.fill(u - 5 * i - 3, y + 2 + age / 6, 7, 1, GLASS.scale_alpha(a));
                    self.fill(u + 3 * i - 1, y - 3 - age / 6, 3, 1, CREST.scale_alpha(a));
                    self.dot(u, y - 6 - rise, 4, CREST.scale_alpha(a));
                    self.dot(u - 4 * i, y - 12 - rise, 2, GLASS.scale_alpha(a));
                }
                self.fill(x - 7, y + 3 + age / 6, 15, 1, CREST.scale_alpha(a));
            }
            _ => {}
        }
    }
}
