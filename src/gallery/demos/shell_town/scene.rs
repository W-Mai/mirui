use super::art::*;
use super::layout::{Layout, layout};
use crate::gallery::play::shell_town::{Page, Route, Town};
use crate::prelude::*;

#[component]
pub(super) struct Scene {
    pub model: model!(Town),
}

#[view(component=Scene,name="ShellTownSea",priority=60)]
pub(super) fn scene_render(
    model: model!(component.model, watch(viewport, page, selection)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let plan = layout(model.viewport);
    let water = matches!(
        model.page,
        Page::Sea | Page::Pause | Page::Retreat | Page::Wreck | Page::Landfall
    ) || model.page == Page::Guide && !model.from_port;
    let (w, h) = if water {
        (model.sea.size.width, model.sea.size.height)
    } else {
        (plan.w, plan.h)
    };
    let mut canvas = Frame::new(paint, &art, w, h, model.frame_time());
    match model.page {
        page if page.outfitting() => canvas.bench(model, plan),
        Page::Sea => canvas.paint_tide_pool(model),
        Page::Pier => canvas.pier_view(model, plan),
        Page::Pastime => canvas.play(model, plan),
        Page::Album => canvas.album(model, plan),
        Page::Prize => {
            canvas.pier_view(model, plan);
            canvas.fill(0, 0, w, h, INK.scale_alpha(132));
        }
        Page::Haven => canvas.haven(model, plan),
        Page::Chart => canvas.chart(model, plan),
        Page::Atlas => canvas.atlas(model, plan),
        Page::Found | Page::Fleet | Page::Forge => canvas.workshop(model, plan),
        _ => {
            if water {
                canvas.paint_tide_pool(model)
            } else {
                canvas.haven(model, plan)
            }
            canvas.fill(0, 0, w, h, INK.scale_alpha(147));
        }
    }
}

pub(super) fn coast_id(route: Route) -> u8 {
    let id = route as u8;
    if id > 3 { id + 1 } else { id }
}

pub(super) fn port_id(i: u8) -> u8 {
    [0, 1, 4][i as usize]
}

impl Frame<'_, '_, '_> {
    fn atlas(&mut self, g: &Town, l: Layout) {
        use crate::gallery::play::shell_town::Job;
        self.sea(3);
        self.fill(0, l.top, l.w, l.h - l.top, INK.scale_alpha(161));
        self.sparkle(false);
        let chart = Route::chart(&g.home);
        for (i, route) in Route::ALL.into_iter().enumerate() {
            let a = l.atlas(i);
            let (w, h) = (a.width, a.height);
            let x = a.x + w / 2;
            let current = i == usize::from(g.selection);
            let can_sail = chart.contains(&route) || g.ledger.surveyed(route);
            let ring = if current {
                GOLD
            } else if can_sail {
                CYAN
            } else {
                DIM.scale_alpha(66)
            };
            let area = self.bounds(a.x, a.y, w, h);
            let r = Fixed::from_int(6);
            self.p.fill(
                area,
                if current {
                    Color::rgb(35, 104, 156)
                } else {
                    INK.scale_alpha(191)
                },
                r,
            );
            self.p
                .border(area, ring, Fixed::from_int(if current { 2 } else { 1 }), r);
            let s = ((w - 5) / 4).min(h / 4).min(24);
            let side = (h - s - 6).min(w - 6).min(125);
            let y = a.y + (h - s) / 2 + if current { wobble(self.t, 98, 1) } else { 0 };
            let to = self.center(x, y, side, side);
            self.art.coasts.overlay(
                &mut self.p,
                coast_id(route),
                to,
                if can_sail { 255 } else { 144 },
            );
            let bits = g.ledger.sealed(route);
            for job in Job::ALL {
                let locked = bits & job.bit() == 0;
                let to = self.bounds(x - 2 * s + job as i32 * s, a.y + h - s - 3, s, s);
                self.art.actors.overlay(
                    &mut self.p,
                    contract_icon(job),
                    to,
                    if locked { 80 } else { 255 },
                );
            }
            if g.ledger.surveyed(route) {
                self.item(0, a.x + w - 10, a.y + 10, 18, 255);
            }
        }
    }

    fn chart(&mut self, g: &Town, l: Layout) {
        self.sea(3);
        self.sparkle(false);
        let choices = Route::chart(&g.home);
        let points = choices.map(coast_id);
        let center = |i| {
            let s = l.chart(i);
            (s.left + s.side / 2, s.top + s.side / 2)
        };
        let (a, b) = center(0);
        let selected = g.selection as usize;
        for i in [1, 2] {
            let (c, d) = center(i);
            let color = if i == selected { WHITE } else { DIM };
            let count = ((c - a).abs().max((d - b).abs()) / 7).max(2);
            for j in 0..=count {
                let x = a + (c - a) * j / count;
                let y = b + (d - b) * j / count + 22 * j * (count - j) * 4 / (count * count);
                self.dot(x, y + 1, 4, INK.scale_alpha(130));
                self.dot(x, y, 3, color);
            }
        }
        for (i, island) in points.into_iter().enumerate() {
            let side = l.chart(i).side;
            let (x, y) = center(i);
            let bob = wobble(self.t.wrapping_add(i as u32 * 17), 116, 2);
            self.shade(x, y + side / 4, side * 8 / 10, side / 4, 86);
            self.coast(
                island,
                x,
                y + bob,
                if selected == i { side } else { side * 9 / 10 },
            );
            let seals = g.ledger.sealed(choices[i]);
            if seals != 0 {
                let d = (side / 5).clamp(10, 21);
                for n in 0..4 {
                    self.item(
                        0,
                        x + (2 * n - 3) * d / 2,
                        y + side / 3,
                        d,
                        if seals & (1 << n) != 0 { 255 } else { 95 },
                    );
                }
            }
            if selected == i {
                let reach = side / 2 - 2 + wobble(self.t, 84, 1);
                for dx in [-1, 1] {
                    for dy in [-1, 1] {
                        let (x, y) = (x + dx * reach, y + dy * reach);
                        let ox = x - 5 * (dx + 1);
                        let oy = y - 5 * (dy + 1);
                        self.fill(ox - 1, y - 2, 13, 5, INK);
                        self.fill(x - 2, oy - 1, 5, 13, INK);
                        self.fill(ox, y - 1, 11, 3, GOLD);
                        self.fill(x - 1, oy, 3, 11, GOLD);
                    }
                }
            }
        }
        let (cx, cy) = center(selected);
        let side = l.chart(selected).side;
        let direction = if cx > l.w / 2 { -1 } else { 1 };
        let x = cx + direction * (side / 2 + 14);
        let y = cy + side / 4 + wobble(self.t, 110, 2);
        self.actor(
            BOAT + if direction > 0 { 32 } else { 0 },
            x,
            y,
            (side / 3).clamp(23, 50),
        );
    }

    fn haven(&mut self, g: &Town, l: Layout) {
        self.sea(3);
        self.sparkle(false);
        let h = l.h - l.top - l.key - l.margin();
        let y = l.top + h / 2;
        let x = l.w / 2;
        let size = (l.w - l.margin()).min(h * 112 / 100);
        let built = g.home.towns() != 0;
        if built {
            let to = self.center(x, y, size, size);
            self.art.haven.draw(&mut self.p, to);
            let glow = 4 + wobble(self.t, 83, 2);
            self.glint(x + size / 100, y - size * 38 / 100, glow, GOLD);
            self.crab(g, x + size / 4, y + size * 30 / 100, (size / 4).max(39));
        } else {
            self.coast(0, x, y, size);
            self.crab(g, x + size / 7, y + size / 4, (size / 3).max(47));
        }
        let boat = l.harbor();
        let bx = boat.left + boat.side / 2;
        let by = boat.top + boat.side / 2;
        let d = (size / 5).max(29);
        if built {
            self.shade(bx, by + boat.side / 3, boat.side - 3, boat.side / 4, 158);
            if g.focus == Some(crate::gallery::play::shell_town::Command::Sails) {
                self.ring(bx, by, boat.side / 2, GOLD);
            }
            // A little chevron follows the mast and stays inside the
            // touch target, even as the boat bobs on the tide.
            let a = boat.top + 3 + wobble(self.t, 46, 2);
            for j in 0..3 {
                self.fill(bx - 6 + j * 2, a + 2 * j - 1, 13 - 4 * j, 4, INK);
                self.fill(bx - 5 + j * 2, a + 2 * j, 11 - 4 * j, 2, GOLD);
            }
        }
        self.ship(
            g,
            bx + wobble(self.t, 230, 4),
            by + wobble(self.t, 100, 2) + 3,
            d,
        );
        if l.w > size * 3 / 2 {
            self.school((x - size / 2) / 2, y + 12, 1);
            let side = (x - size / 2).min(size / 2);
            self.coast(1, l.w - side / 2 - 8, y - side / 5, side * 3 / 4);
        }
    }

    fn workshop(&mut self, g: &Town, l: Layout) {
        let (x, y, w, h) = l.preview(g.page);
        let deck = self.bounds(x, y, w, h);
        let cx = x + w / 2;
        let cy = y + h / 2;
        self.fill(0, 0, self.w, self.h, INK);
        if g.page == Page::Forge {
            // Keep the deck horizon behind the shell even on a phone in portrait.
            let span = w.max(h);
            let width = Fixed::from_ratio(256 * w, span);
            let height = Fixed::from_ratio(256 * h, span);
            let excess = Fixed::from_int(256) - height;
            self.art.water[4].region(
                &mut self.p,
                Rect::new(
                    (Fixed::from_int(256) - width) / 2,
                    excess / 3,
                    width,
                    height,
                ),
                deck,
            );
            let side = ((h - 5) * 23 / 25).min(w * 2 / 3);
            self.crab(g, cx, cy + side * 4 / 10, side + g.changed as i32 / 2);
        } else {
            let span = w.max(h);
            let width = Fixed::from_ratio(256 * w, span);
            let height = Fixed::from_ratio(256 * h, span);
            let mid = Fixed::from_int(128);
            self.art.water[3].region(
                &mut self.p,
                Rect::new(mid - width / 2, mid - height / 2, width, height),
                deck,
            );
            let side = (h * 11 / 10).min(w * 3 / 4);
            self.coast(port_id(g.selection), cx, cy + wobble(self.t, 100, 2), side);
            self.ship(
                g,
                cx - side / 2,
                cy + side / 6 + wobble(self.t, 93, 3),
                side / 3,
            );
            self.crab(g, cx + side / 3, cy + side / 3, side / 2);
        }
        if l.wide {
            let area = self.bounds(w, y, l.controls(), h);
            self.art.faces.case(&mut self.p, Face::Panel as u8, area);
        } else {
            let area = self.bounds(0, y + h, self.w, l.band(g.page));
            self.art.faces.case(&mut self.p, Face::Panel as u8, area);
        }
    }
}
