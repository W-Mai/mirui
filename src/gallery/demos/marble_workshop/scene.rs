use super::art::*;
use crate::gallery::play::marble_workshop::{
    Effect, LIMIT, Page, Phase, RISE, Theme, Workshop, offset,
};
use crate::gallery::play::plane::Vec2;
use crate::prelude::*;

#[component]
pub(super) struct Scene {
    pub(super) model: model!(Workshop),
    pub(super) guide: super::motion::Guide,
}

#[view(component=Scene,name="MarbleWorkshopBoard",priority=60)]
pub(super) fn paint_workshop(
    component: component!(),
    model: model!(component.model, watch(viewport, page)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let mut frame = Frame::new(paint, &art, model);
    frame.background();
    for i in (model.level as usize..model.run.floors() as usize).rev() {
        let room = &model.rooms[i];
        let base = frame.local(offset(i));
        if base.y + f(RISE) < frame.area.y || base.y - room.loft > f(255) {
            continue;
        }
        frame.floor(room, base, model);
        if i == model.level as usize && room.crossed(room.step) && room.targets() != 0 {
            let y = base.y + f(LIMIT);
            let line = RED.scale_alpha((174 + swing(frame.t, 5).to_int() * 50) as u8);
            frame.p.fill(
                frame.screen(Rect::new(frame.area.x, y, frame.area.w, 2)),
                line,
                Fixed::ZERO,
            );
            for x in [frame.area.x + f(7), frame.area.x + frame.area.w - f(7)] {
                frame.bead(Vec2::new(x, y), f(4), WHITE);
                frame.bead(Vec2::new(x, y), f(3), RED);
            }
        }
    }
    frame.launcher(model, &component.guide);
    frame.hits(model);
    if model.page == Page::Play {
        frame.magazine(model);
    } else {
        frame
            .p
            .fill(frame.screen(frame.area), INK.scale_alpha(170), Fixed::ZERO);
    }
}

impl Frame<'_, '_, '_> {
    fn background(&mut self) {
        use Theme::*;
        let tint = match self.theme {
            Magnet => Color::rgb(240, 243, 255),
            Windows => Color::rgb(18, 31, 233),
            Deep => Color::rgb(1, 5, 13),
            Vinyl => Color::rgb(4, 17, 89),
            _ => INK,
        };
        let area = self.area;
        if let Some(back) = &self.art.bases[self.theme as usize] {
            let shift = (-self.camera / 24).clamp(Fixed::ZERO, f(18));
            let dst = self.screen(Rect::new(
                area.x - Fixed::ONE,
                area.y - shift - Fixed::ONE,
                area.w + f(2),
                area.h + shift + f(2),
            ));
            back.draw(&mut self.p, dst);
        } else {
            self.p.fill(self.screen(area), tint, Fixed::ZERO);
        }
        match self.theme {
            Windows => {
                for i in 0..4 {
                    let x = area.x
                        + f(((self.t / 12 + i * 81) % (area.w.to_int() as u32 + 42)) as i32)
                        - f(21);
                    let y = area.y + f([29, 86, 53, 20][i as usize]);
                    let area = self.screen(rect(Vec2::new(x, y), 39, 21));
                    self.sheet.overlay(&mut self.p, 11, area, 166);
                }
            }
            Flats => {
                let span = area.h.to_int() as u32;
                for i in 0..22 {
                    let y =
                        area.y + f(((self.t.wrapping_mul(2).wrapping_add(153 * i)) % span) as i32);
                    let v = Vec2::new(f(((i * 93) % 256) as i32), y);
                    self.line(v, v + xy(-1, 7), ICE.scale_alpha(58), Fixed::HALF);
                }
            }
            Deep => {
                for (i, x) in [24, 231].into_iter().enumerate() {
                    let pos = xy(x, if i == 0 { 186 } else { 72 })
                        + Vec2::new(
                            Fixed::ZERO,
                            swing(self.t.wrapping_add(i as u32 * 145), 1) * 10,
                        );
                    let r = self.screen(rect(pos, 22, 30));
                    self.sheet.overlay(&mut self.p, 11, r, 100);
                }
            }
            Hotpot | Pond | Candy | Forge => {
                for i in 0..12 {
                    let t = self.t.wrapping_add(i * 43);
                    let x = 9 + (i * 59) % 237;
                    let y = 238 - (t / 4) % 211;
                    let a = (swing(t, 3) * 70 + f(76)).to_int() as u8;
                    let at = xy(x as i32, y as i32);
                    let color = if self.theme == Forge { GOLD } else { WHITE };
                    if self.theme == Hotpot {
                        self.ring(at, 2, color.scale_alpha(a));
                    } else {
                        self.line(
                            at - xy(2, 0),
                            at + xy(2, 0),
                            color.scale_alpha(a),
                            Fixed::ONE,
                        );
                        self.line(
                            at - xy(0, 2),
                            at + xy(0, 2),
                            color.scale_alpha(a),
                            Fixed::ONE,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn launcher(&mut self, m: &Workshop, guide: &super::motion::Guide) {
        let climbing = matches!(m.phase, Phase::Climb(_));
        let base = if climbing {
            xy(128, 239)
        } else {
            self.local(m.origin())
        };
        let top = base.y - f(11);
        let rail = self.screen(Rect::new(self.area.x, top, self.area.w, 28));
        if self.p.visible(rail) {
            self.art.rails.region(
                &mut self.p,
                Rect::new(0, self.theme as i32 * 28, 256, 28),
                rail,
            );
        }
        let tone = match self.theme {
            Theme::Candy => Color::rgb(142, 30, 167),
            Theme::Pond | Theme::Theatre => Color::rgb(3, 78, 80),
            Theme::Ink => Color::rgb(24, 22, 25),
            Theme::Magnet => Color::rgb(27, 65, 214),
            Theme::Pocket => GOLD,
            Theme::Deep => RED,
            _ => WHITE,
        };
        if m.phase == Phase::Ready && m.page == Page::Play {
            // Keep the line legible when it crosses a similarly coloured
            // rail, even on a display without antialiasing.
            let outline = match self.theme {
                Theme::Candy | Theme::Pond | Theme::Theatre | Theme::Ink | Theme::Magnet => WHITE,
                _ => INK,
            };
            guide.each(m, |pos, hit| {
                let v = self.local(pos);
                if hit {
                    if m.aiming {
                        self.ring(v, 6, outline);
                    }
                    self.ring(v, 5, tone);
                    self.bead(v, f(2), WHITE);
                } else {
                    if m.aiming {
                        self.bead(v, Fixed::from_bits(600), outline.scale_alpha(221));
                    }
                    self.bead(v, Fixed::from_bits(if m.aiming { 415 } else { 342 }), tone);
                }
            });
        }
        if matches!(m.phase, Phase::Flying | Phase::Return { .. }) {
            if m.phase == Phase::Flying && !m.reduced {
                for (i, &v) in m.trail.iter().enumerate().rev() {
                    let glow =
                        if m.current() == crate::gallery::play::marble_workshop::Marble::Ember {
                            Color::rgb(255, 117, 31)
                        } else {
                            tone
                        };
                    self.bead(
                        self.local(v),
                        Fixed::from_bits(875 - i as i32 * 96),
                        glow.scale_alpha(151 - i as u8 * 18),
                    );
                }
            }
            let at = self.local(m.shot.pos);
            self.bead(at + xy(0, 1), f(6), INK.scale_alpha(85));
            let dst = self.screen(rect(at, 12, 12));
            self.art
                .marble(&mut self.p, self.theme, m.current(), dst, 255);
            let glint = at + Vec2::heading(m.shot.spin) * f(3);
            self.bead(glint, Fixed::ONE, WHITE.scale_alpha(188));
        }
        let recoil = if m.phase == Phase::Flying {
            f(11 - i32::from(m.shot.age.min(11))) / 2
        } else {
            Fixed::ZERO
        };
        let axis = Vec2::heading(m.angle - f(90));
        let cell = (m.angle / 5).round().to_int() + 16;
        let src = Rect::new(cell * 28, self.theme as i32 * 28, 28, 28);
        let dst = self.screen(rect(base + axis * (f(12) - recoil), 28, 28));
        self.art.barrels.region(&mut self.p, src, dst);
        self.still(10, base, 24, 16);
        let dist = match m.phase {
            Phase::Ready => Some(f(24)),
            Phase::Load(n) => Some((f(14) - f(n.into())).max(Fixed::ZERO) * 24 / 14),
            _ => None,
        };
        if let Some(d) = dist {
            let v = if m.phase == Phase::Ready {
                self.local(m.muzzle())
            } else {
                base + axis * d
            };
            let dst = self.screen(rect(v, 12, 12));
            self.art
                .marble(&mut self.p, self.theme, m.current(), dst, 255);
        }
    }

    fn magazine(&mut self, g: &Workshop) {
        let n = g.run.capacity();
        let l = super::layout::size(g.viewport, g.page);
        let width = l.rack(n) + l.counter(g.run.stage);
        let h = l.small * 3 / 2 + 1;
        let root = self.screen(self.area);
        let rack = Rect::new(root.x + f(3), root.y + f(4), width - 3, h);
        self.p.fill(rack, INK.scale_alpha(186), rack.h / 2);
        for i in 0..n {
            let flying = i == g.spent && matches!(g.phase, Phase::Flying | Phase::Return { .. });
            let alpha = if i < g.spent {
                46
            } else if flying {
                (f(170) + swing(self.t, 6) * 80).to_int() as u8
            } else {
                255
            };
            let dst = Rect::new(
                rack.x + f(4 + i32::from(i) * l.small),
                rack.y + f((h - l.small) / 2),
                l.small,
                l.small,
            );
            let ball = g.run.rack[i as usize];
            self.art.marble(&mut self.p, self.theme, ball, dst, alpha);
            if g.run.upgraded(ball) {
                let side = dst.w * 5 / 8;
                let star = Rect::new(dst.x + dst.w - side, dst.y - f(2), side, side);
                self.art.hud.overlay(&mut self.p, 7, star, alpha);
            }
        }
        let floors = g.run.floors();
        if floors > 1 {
            for i in 0..floors {
                let color = if i < g.level {
                    GOLD
                } else if i == g.level {
                    WHITE
                } else {
                    INK.scale_alpha(130)
                };
                let pin = Rect::new(
                    rack.x + rack.w + f(3),
                    rack.y + f(1 + 6 * i32::from(floors - i - 1)),
                    5,
                    5,
                );
                self.p.fill(pin, INK, f(2));
                self.p
                    .fill(pin.inset_uniform(Fixed::ONE), color, Fixed::ONE);
            }
        }
    }

    fn hits(&mut self, g: &Workshop) {
        for hit in g.effects.iter().flatten() {
            if g.reduced && !matches!(hit.kind, Effect::Arc | Effect::Shield) {
                continue;
            }
            let at = self.local(hit.at);
            let end = self.local(hit.end);
            let age = 30 - i32::from(hit.life);
            let a = hit.life * 8;
            let color = match hit.kind {
                Effect::Shield | Effect::Arc | Effect::Lift => ICE,
                Effect::Star | Effect::Burst => GOLD,
                Effect::Flame => Color::rgb(255, 96, 33),
                _ => WHITE,
            };
            match hit.kind {
                Effect::Arc => {
                    let mut prev = at;
                    for i in 1..=8 {
                        let kink = if i == 8 {
                            0
                        } else if i % 2 == 0 {
                            4
                        } else {
                            -4
                        };
                        let v = at + (end - at) * Fixed::from_ratio(i, 8) + xy(kink, -kink);
                        self.line(prev, v, color.scale_alpha(a / 2), f(4));
                        self.line(prev, v, WHITE.scale_alpha(a), Fixed::ONE);
                        prev = v;
                    }
                }
                Effect::Star => {
                    for i in 0..7 {
                        let star = at
                            + Vec2::heading(f(21 + i * 51)) * f(9 + age * 2)
                            + xy(0, age * age / 18);
                        let bounds = self.screen(rect(star, 16, 16));
                        self.art.hud.overlay(&mut self.p, 7, bounds, a);
                    }
                }
                _ => {
                    let near = matches!(hit.kind, Effect::Spark | Effect::Flash);
                    let r = if near { 4 + age / 3 } else { 8 + age };
                    if !near {
                        self.ring(at, r, color.scale_alpha(a));
                    }
                    for i in 0..5 {
                        let ray = Vec2::heading(f(20 + i * 72 + age));
                        self.line(
                            at + ray * f(r),
                            at + ray * f(r + 4),
                            color.scale_alpha(a),
                            f(if near { 1 } else { 2 }),
                        );
                    }
                }
            }
        }
    }
}
