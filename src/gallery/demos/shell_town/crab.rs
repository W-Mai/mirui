//! The lantern, deck, shell and feet have independent pivots. Only the
//! shadow on the sand is a contact point.
use super::art::*;
use crate::gallery::play::shell_town::{Gear, Hull, Page, Town};
use crate::types::Fixed;

impl Frame<'_, '_, '_> {
    pub(super) fn crab(&mut self, g: &Town, x: i32, y: i32, size: i32) {
        let p = &g.sea.player;
        let live = matches!(
            g.page,
            Page::Sea | Page::Pause | Page::Retreat | Page::Landfall | Page::Wreck
        ) || (g.page == Page::Guide && !g.from_port);
        let t = self.t;
        let left = if live {
            p.facing.x < 0
        } else {
            g.page == Page::Haven
        };
        let facing = if left { -1 } else { 1 };
        let mirror = if left { 32 } else { 0 };
        let back = live && p.facing.y < Fixed::from_ratio(-1, 3);
        let side = live && p.facing.y.abs() < Fixed::HALF;
        let block = live && (p.guard > 0 || p.ready > 0);
        let dash = live && p.dash > 0;
        let moving = live && p.velocity.dot(p.velocity) > Fixed::from_ratio(1, 10);
        let hurting = live && p.flash > 0 && !block && !dash;
        let wet = if live { i32::from(p.draft) } else { 0 };
        let swimming = wet >= 8;
        let foot = if moving { u32::from(p.feet) } else { t / 3 };
        let lift = if swimming {
            wobble(t, 81, 1)
        } else if moving {
            wobble(foot, 74, 2).abs()
        } else {
            wobble(t, 125, 1)
        };
        let sway = if live {
            (p.sway.x * 3).round().to_int()
        } else {
            3 * facing
        };
        let pinch = if live {
            i32::from(p.pinch.saturating_sub(17))
        } else {
            0
        };
        let lag = if moving && !dash {
            sway - facing * 3
        } else {
            0
        };
        let alpha = if hurting && p.flash % 12 < 4 {
            151
        } else {
            255
        };
        let scale = |n: i32| (n * size + n.signum() * 32) / 64;
        let mut borrowed = None;
        if g.page == Page::Forge {
            borrowed = Some(g.selection);
        }
        let hull = g.home.hull();
        let shell = match hull {
            Hull::Spiral => 0,
            Hull::Jade | Hull::Swift => 1,
            _ => 2,
        };
        let bump = if live {
            i32::from(p.impact.saturating_sub(12))
        } else {
            0
        };
        let leap = if live && p.skim > 0 {
            let n = i32::from(p.airtime).max(1);
            let t = i32::from(p.skim);
            48 * t * (n - t) / (n * n)
        } else {
            0
        };
        let jump = if dash { 3 + leap } else { leap } + bump / 3;
        let y = y + scale(wet / 4);
        let line = if wet == 0 {
            y + size
        } else {
            y + scale(14 - wet * 5 / 4)
        };
        // The submerged parts share the same horizontal cut. Gear, the sail
        // and the deck stay above the foam when the feet leave the sand.
        let body = |f: &mut Self, id, x, y, w, h, alpha| {
            let dst = f.center(x, y, w, h);
            f.immersed(id, dst, line, alpha);
        };
        let y0 = y - scale(lift + jump);
        let x0 = x - scale(sway + (p.facing.x * (bump / 2)).round().to_int());
        if wet > 2 {
            let r = if block { 22 } else { 25 };
            self.shade(x, line - 1, 2 * r, 9, 86);
            for i in [-1, 1] {
                self.fill(x + i * r - 3, line - 6, 7, 1, CYAN.scale_alpha(155));
            }
        } else {
            self.shade(
                x,
                y + scale(3),
                scale(48),
                scale(12),
                if dash { 65 } else { 97 },
            );
        }
        if !block {
            let stride = wobble(foot, 56, if swimming { 1 } else { 3 });
            body(
                self,
                8 + mirror,
                x - scale(9 * facing),
                y + scale(stride - 3 - leap),
                scale(22),
                scale(22),
                alpha,
            );
        }
        let face = if back {
            5
        } else if side && (moving || pinch > 0) {
            4
        } else {
            3
        };
        let head = |f: &mut Self| {
            let stroke = if swimming && moving {
                wobble(foot, 116, 2)
            } else {
                0
            };
            let length = scale(38 + pinch);
            let height = scale(36 - lift + if t % 148 < 5 { -4 } else { 0 });
            body(
                f,
                face + mirror,
                x + scale((9 + pinch / 2) * facing),
                y0 - scale(if back { 18 } else { 5 + wet * 7 / 16 + stroke }),
                length,
                height,
                alpha,
            );
            if swimming && moving && !back && !dash && pinch == 0 {
                body(
                    f,
                    7 + mirror,
                    x + scale((21 + stroke) * facing),
                    y0 - scale(7 + stroke * 2),
                    scale(14),
                    scale(13),
                    alpha,
                );
            }
            if pinch > 0 {
                body(
                    f,
                    7 + mirror,
                    x + scale((23 + pinch) * facing),
                    y0 - scale(if back { 24 } else { 7 + wet / 4 }),
                    scale(17),
                    scale(17 + pinch / 2),
                    255,
                );
            }
        };
        if back && !block {
            head(self);
        }
        let curl = if block { 4 } else { 0 };
        let shell_x = x0 - scale(if block { 0 } else { 3 * facing });
        let shell_y = y0
            - scale(if back {
                12
            } else if block {
                16
            } else {
                19
            });
        if live && (p.ready > 0 || p.charged > 0 || p.stored > 0) {
            self.dot(
                shell_x,
                shell_y,
                scale(45 + wobble(t, 26, 3)),
                CYAN.scale_alpha(110),
            );
        }
        body(
            self,
            shell + mirror,
            shell_x,
            shell_y,
            scale(44 + curl),
            scale(44 - curl),
            alpha,
        );
        if !block && !back {
            head(self);
        }
        if wet > 2 && leap == 0 {
            let r = if block {
                19
            } else if back {
                20
            } else {
                23
            };
            let swell = if moving {
                wobble(foot, 95, 2)
            } else {
                wobble(t, 110, 1)
            };
            let foam = (80 + wet * 10) as u8;
            self.foam(x, line, r + swell, foam);
            if moving {
                for side in [-1, 1] {
                    let a = self.t.wrapping_add(if side < 0 { 9 } else { 1 }) % 18;
                    let u = x + side * (r + 1 + a as i32 / 4);
                    let v = line - 2 - (a * (18 - a) / 14) as i32;
                    self.dot(u, v, 3, WHITE.scale_alpha(foam));
                    self.fill(u + side * 3, v + 2, 2, 1, CYAN);
                }
            }
        }
        let mast_x = shell_x + scale(lag - 3 * facing);
        let mast_y = shell_y - scale(26 - curl / 2);
        let deck = if g.page == Page::Forge {
            [borrowed, None, None]
        } else {
            g.home.deck.map(|gear| gear.map(|v| v as u8))
        };
        let mounts = deck.iter().flatten().count();
        for (i, &gear) in deck.iter().flatten().enumerate() {
            let sail = gear == Gear::Sail as u8;
            let cannon = gear == Gear::Cannon as u8;
            let dx = match i {
                0 => 14,
                1 => -14,
                _ => -2,
            };
            let recoil = if live && cannon {
                i32::from(p.recoil.saturating_sub(33))
            } else {
                0
            };
            let extension = if sail {
                3 + wet / 4 + wobble(t, 73, 2)
            } else {
                0
            };
            let span = scale(if mounts <= 1 { 25 } else { 20 });
            self.sprite(
                GEAR_BASE + gear + mirror,
                shell_x + scale((dx - recoil) * facing),
                mast_y + scale(if i == 2 { -9 } else { 4 }) - scale(extension),
                span + scale(extension),
                span + scale(extension),
                255,
            );
        }
        let bob = wobble(t, 67, 1);
        self.sprite(
            MAST + mirror,
            mast_x,
            mast_y + scale(bob),
            scale(30 + wobble(t, 45, 2)),
            scale(30),
            255,
        );
        if t % 83 < 16 {
            self.glint(mast_x + scale(9 * facing), mast_y, scale(2), GOLD);
        }
        if live && g.notice == crate::gallery::play::shell_town::Notice::Parry && !block {
            self.ring(x, y, scale(22 + wobble(t, 20, 4)), GOLD);
            self.ring(x, y, scale(18), WHITE.scale_alpha(181));
        }
        if block {
            let r = scale(25 + wobble(t, 20, 1));
            self.ring(x, shell_y, r, if p.ready != 0 { GOLD } else { CYAN });
            let shine = if p.ready > 0 || p.guard > 23 {
                10
            } else {
                (26 - i32::from(p.guard)).clamp(1, 9)
            };
            for i in 0..shine {
                let angle = Fixed::from_int((i * 53 + 30) % 360);
                let distance = scale(10 - i);
                self.dot(
                    shell_x + scale(-8 * facing) + (Fixed::cos_deg(angle) * distance).to_int(),
                    shell_y + scale(4) + (Fixed::sin_deg(angle) * distance).to_int(),
                    scale(3),
                    CYAN,
                );
            }
            if p.fire {
                self.actor(FIRE, x, y - scale(48), scale(20));
            }
        }
        if dash {
            for i in 0..7 {
                let a = Fixed::from_int((i - 3) * 24);
                let dx = p.facing.x * Fixed::cos_deg(a) - p.facing.y * Fixed::sin_deg(a);
                let dy = p.facing.y * Fixed::cos_deg(a) + p.facing.x * Fixed::sin_deg(a);
                self.dot(x + (dx * 25).to_int(), y - 10 + (dy * 22).to_int(), 6, CYAN);
                self.dot(
                    x + (dx * 27).to_int(),
                    y - 10 + (dy * 24).to_int(),
                    4,
                    WHITE,
                );
            }
        }
    }
}
