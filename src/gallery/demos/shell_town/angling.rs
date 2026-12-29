use super::art::*;
use super::layout::Layout;
use crate::gallery::play::shell_town::{Cast, Fishing, Town};
use crate::prelude::{Color, Rect};

struct CastPose {
    pole: (i32, i32),
    bob_x: i32,
    bob_y: i32,
    size: i32,
    fx: i32,
    fy: i32,
    flight: i32,
}

fn waterline(l: Layout) -> i32 {
    l.top + ((l.h - l.top) * 28 / 100).clamp(54, l.w.min(l.h) * 2 / 5)
}

fn pose(l: Layout, f: &Fishing, t: u32) -> CastPose {
    let (w, h) = (l.w, l.h);
    let short = w.min(h);
    let water = waterline(l);
    let sky = water - l.top;
    let depth = h - water;
    let swell = wobble(t, 88, 2);
    let crab = (short * 17 / 100).clamp(38, 78);
    let dock = (w / 4).min(short / 3);
    let plank = (short / 22).clamp(10, 20);
    let flick = match f.stage {
        Cast::Bite => 5,
        Cast::Reeling if f.held => -3,
        Cast::Landed => -8,
        _ => 0,
    };
    let pole = (
        dock + crab * 3 / 5,
        water - plank - crab * 3 / 4 + flick + wobble(t, 96, 1),
    );
    let pull = i32::from(f.progress);
    let biting = f.stage == Cast::Bite;
    let fighting = f.stage == Cast::Reeling;
    let wait = i32::from(f.ticks);
    let delay = i32::from(f.delay).max(1);
    let flight = if f.stage == Cast::Ready {
        0
    } else if f.stage == Cast::Waiting {
        (delay - wait).clamp(0, 17)
    } else {
        17
    };
    let line_x = w * 3 / 5;
    let bob_x = pole.0 + 5 + (line_x - pole.0 - 5) * flight / 17;
    let bob_y = water + swell + if biting { 8 + wobble(t, 10, 4) } else { 0 }
        - flight * (17 - flight) * sky / 160;
    let size = if f.stage == Cast::Landed {
        (short / 3).min(145)
    } else {
        (short / 5 + i32::from(f.fish % 3) * 3).min(108)
    };
    let hide = match f.stage {
        Cast::Missed | Cast::Escaped | Cast::Snapped => wait.min(24) * w / 27,
        _ => 0,
    };
    let shy = match f.stage {
        Cast::Ready => 100,
        Cast::Waiting => wait * 100 / delay,
        _ => 0,
    };
    let dart = wobble(
        t,
        if f.dart() { 16 } else { 68 },
        if f.dart() { 12 } else { 3 },
    );
    let sway = if fighting {
        wobble(t, 87, w / 14) * (1000 - pull) / 1000
    } else {
        0
    };
    let fx = if f.stage == Cast::Landed {
        w / 2
    } else {
        line_x + size / 3 + shy * w / 850 + dart + sway - hide
    };
    let hook_y = water + depth / 4;
    let fy = if f.stage == Cast::Landed {
        hook_y - (wait * depth / 90).min(depth / 6)
    } else if fighting {
        hook_y + (depth * (1000 - pull) / 4400) - depth / 7 + wobble(t, 49, 5)
    } else if biting {
        hook_y + swell
    } else {
        hook_y + shy * depth / 740 + wobble(t, 116, 4)
    };

    CastPose {
        pole,
        bob_x,
        bob_y,
        size,
        fx,
        fy,
        flight,
    }
}

// Two vents in the seabed keep the air moving without dirtying the whole
// ocean. The area between these columns only changes around the hook.
fn vents(w: i32) -> [i32; 2] {
    [w / 12, w * 11 / 12]
}

pub(super) fn moving_water(
    g: &Town,
    l: Layout,
    f: &Fishing,
    mut mark: impl FnMut(i32, i32, i32, i32),
) {
    let (w, h) = (l.w, l.h);
    let water = waterline(l);
    let depth = h - water;
    let short = w.min(h);
    let p = pose(l, f, g.frame_time());
    let shore = water + (short / 22).clamp(10, 20) + 10;
    mark(0, l.top, w, shore - l.top);
    if depth > 240 {
        mark(w / 5 - 40, water + depth / 4 - 8, 80, 28);
    }
    for x in vents(w) {
        mark(x - 9, water, 18, depth);
    }
    let r = p.size / 2 + 4;
    let bubbles = f.dart() || f.stage == Cast::Landed;
    let dx = if bubbles { r.max(p.size / 4 + 32) } else { r };
    let left = p.fx - dx;
    let top = p.fy - (r + 14).max(if bubbles { 44 } else { 0 });
    mark(left, top, dx * 2 + 1, p.fy + r - top);
    if matches!(f.stage, Cast::Reeling | Cast::Bite) {
        let hook = p.fx - p.size / 3;
        mark(
            p.bob_x.min(hook) - 12,
            water,
            (p.bob_x - hook).abs() + 24,
            (p.fy + 9).max(water + 22) - water,
        );
        let bar = (w * 3 / 4).min(380);
        let bh = (short / 35).clamp(6, 14);
        mark(
            (w - bar) / 2 - 25,
            h - short / 7 - 12,
            bar + 28,
            2 * bh + 31,
        );
    }
}

// Trace the small curved line in pixel runs. No paths or temporary buffers
// on the software renderer, and the hook always follows the mouth.
impl Frame<'_, '_, '_> {
    fn twine(&mut self, start: (i32, i32), end: (i32, i32), bow: i32, ink: Color) {
        let (x, y) = start;
        let (dx, dy) = (end.0 - x, end.1 - y);
        let length = dx.abs().max(dy.abs()).clamp(1, 210);
        let mut last = (x, y);
        for i in 1..=length {
            let u = x + dx * i / length;
            let v = y + dy * i / length + 4 * bow * i * (length - i) / (length * length);
            self.fill(
                last.0.min(u),
                last.1.min(v),
                (u - last.0).abs() + 1,
                (v - last.1).abs() + 1,
                ink,
            );
            last = (u, v);
        }
    }

    fn gauge(&mut self, x: i32, y: i32, w: i32, h: i32, n: u16, filled: Color) {
        self.fill(x - 2, y - 2, w + 4, h + 4, INK);
        self.fill(x, y, w, h, Color::rgb(42, 72, 120));
        let len = w * i32::from(n) / 1000;
        if len > 0 {
            self.fill(x, y, len, h, filled);
            self.fill(x, y, len, 1, WHITE.scale_alpha(142));
        }
    }

    // The pier, the float and the horizon share one waterline. Use the
    // existing coral, clouds and deep-water tiles across all three grounds.
    fn horizon(&mut self, l: Layout, spot: usize, water: i32) {
        let w = l.w;
        let sky = water - l.top;
        let zone = self.bounds(0, l.top, w, sky);
        if !self.p.visible(zone) {
            return;
        }
        let (zenith, haze, orb) = match spot {
            0 => (
                Color::rgb(17, 123, 244),
                Color::rgb(157, 252, 249),
                Color::rgb(255, 252, 198),
            ),
            1 => (
                Color::rgb(81, 56, 159),
                Color::rgb(255, 149, 130),
                Color::rgb(255, 223, 132),
            ),
            _ => (
                Color::rgb(2, 11, 61),
                Color::rgb(62, 113, 196),
                Color::rgb(193, 255, 248),
            ),
        };
        self.fill(0, l.top, w, sky, zenith);
        for i in 1..12 {
            let h = l.top + i * sky / 12;
            self.fill(
                0,
                h,
                w,
                l.top + (i + 1) * sky / 12 - h,
                haze.scale_alpha((i * 22) as u8),
            );
        }
        let sun = (sky / 2).clamp(17, w / 6);
        let x = w * 56 / 100;
        let y = l.top + sky * 2 / 5;
        for s in [sun * 3 / 2, sun * 5 / 4, sun] {
            self.dot(x, y, s, if s == sun { orb } else { orb.scale_alpha(49) });
        }
        if spot == 2 {
            for i in 0..17 {
                let j = l.top + 5 + i * 83 % (sky - 11);
                let k = (i * 73 + 14) % w;
                self.glint(k, j, 1 + i % 2, DIM);
            }
        } else {
            for (base, off) in [(1, 3), (4, 1), (9, 2)] {
                let x = w * base / 10 + wobble(self.t, 460, sky / 8);
                let y = l.top + off * sky / 6;
                let len = (sky * 2 / 3).min(66);
                let r = self.center(x, y, len, len / 2);
                self.art
                    .strand
                    .overlay(&mut self.p, 12, r, if spot == 0 { 235 } else { 142 });
            }
        }
        let x = w * 81 / 100;
        let side = (sky * 9 / 10).min(w / 3);
        self.coast([0, 6, 7][spot], x, water - side * 2 / 5, side);
    }

    fn undersea(&mut self, l: Layout, spot: usize, water: i32) {
        let (w, h) = (l.w, l.h);
        let depth = h - water;
        let short = w.min(h);
        let water_area = self.bounds(0, water, w, depth);
        if !self.p.visible(water_area) {
            return;
        }
        let (top, bottom) = match spot {
            0 => (Color::rgb(2, 229, 248), Color::rgb(2, 42, 127)),
            1 => (Color::rgb(51, 185, 188), Color::rgb(14, 22, 69)),
            _ => (Color::rgb(51, 120, 247), Color::rgb(20, 14, 75)),
        };
        let span = w.max(depth);
        let u = 124 * w / span;
        let v = 124 * depth / span;
        self.art.water[3].region(
            &mut self.p,
            Rect::new((256 - u) / 2, (224 - v) / 2, u, v),
            water_area,
        );
        self.fill(0, water, w, depth, bottom.scale_alpha(214));
        for i in 0..20 {
            let y = water + i * depth / 20;
            let ink = if i < 13 {
                top.scale_alpha((175 - i * 13) as u8)
            } else {
                bottom.scale_alpha(((i - 12) * 17) as u8)
            };
            self.fill(0, y, w, water + (i + 1) * depth / 20 - y, ink);
        }
        // Shafts of refracted light get thinner with depth.
        for i in 0..14 {
            let y = water + i * depth / 18;
            for (x, s) in [(4, 4), (5, 2), (9, 5)] {
                let x = x * w / 10 - i * short / 55;
                self.fill(
                    x,
                    y,
                    short * s * (18 - i) / 1000,
                    water + (i + 1) * depth / 18 - y,
                    top.scale_alpha((42 - i * 3) as u8),
                );
            }
        }
        let span = (short / 3).clamp(61, 134);
        for (x, slot) in [(0, [1, 12, 4][spot]), (w, [11, 5, 5][spot])] {
            let to = self.center(x, h - span / 9, span, span);
            self.art.outcrops.overlay(&mut self.p, slot, to, 172);
        }
        for (i, id) in [6, 7, 6, 6, 7, 6, 7].into_iter().enumerate() {
            let x = w * i as i32 / 6;
            let r = span / (3 + i as i32 % 2);
            let to = self.center(x, h - r / 6, r, r);
            self.art.strand.overlay(&mut self.p, id, to, 125);
        }
        if depth > 240 {
            self.school(w / 5, water + depth / 4, 1);
            let size = (short / 4).min(124);
            let r = self.center(w * 7 / 8, h - size * 3 / 4, size, size);
            self.art
                .outcrops
                .overlay(&mut self.p, [4, 12, 1][spot], r, 87);
        }
        for (i, vent) in vents(w).into_iter().enumerate() {
            for j in 0..6u32 {
                let tick = self.t.wrapping_add(89 * i as u32 + j * 47);
                let y = h - (tick / 2 % ((depth - 6) as u32)) as i32;
                let x = vent + wobble(tick, 109, 4);
                self.ring(x, y, (j % 3 + 1) as i32, WHITE.scale_alpha(115));
            }
        }
    }

    pub(super) fn fishery(&mut self, g: &Town, l: Layout, f: &Fishing) {
        let (w, h) = (l.w, l.h);
        let short = w.min(h);
        let water = waterline(l);
        let spot = usize::from(f.spot);
        let surface = [
            Color::rgb(147, 246, 237),
            Color::rgb(255, 191, 174),
            Color::rgb(140, 193, 254),
        ][spot];
        self.horizon(l, spot, water);
        self.undersea(l, spot, water);
        let mut wave = wobble(self.t, 90, 2);
        let wave_step = (short / 17).max(12);
        for x in (0..w).step_by(wave_step as usize) {
            let y = water + wave;
            self.fill(x, y, wave_step, 3, surface.scale_alpha(165));
            self.fill(x, y, wave_step, 1, WHITE);
            wave = wobble(self.t.wrapping_add(x as u32 / 2), 90, 2);
        }
        let dock = (w / 4).min(short / 3);
        let plank = (short / 22).clamp(10, 20);
        for x in [dock / 4, dock * 5 / 6] {
            self.fill(x - 3, water - 7, 6, plank * 2, Color::rgb(90, 47, 54));
            self.fill(x - 2, water - 7, 2, plank * 2, Color::rgb(173, 100, 67));
            self.foam(x, water + plank, 9, 160);
        }
        let post = self.bounds(0, water - plank, dock, plank + 1);
        self.art.water[4].region(&mut self.p, Rect::new(36, 120, 112, 22), post);
        self.fill(0, water - 1, dock, 3, Color::rgb(68, 30, 50));
        let crab = (short * 17 / 100).clamp(38, 78);
        self.crab(g, dock / 2, water - plank + 2, crab);
        let tension = f.tension;
        let CastPose {
            pole,
            bob_x,
            bob_y,
            size,
            fx,
            fy,
            flight,
        } = pose(l, f, self.t);
        let grip = (dock * 3 / 4, water - plank - 4);
        self.twine(grip, pole, -3, INK);
        self.twine((grip.0, grip.1 + 1), (pole.0, pole.1 + 1), -3, GOLD);
        let biting = f.stage == Cast::Bite;
        let fighting = f.stage == Cast::Reeling;
        let wait = i32::from(f.ticks);
        if !f.finished() {
            let line = if f.tight() || f.dart() { RED } else { WHITE };
            self.twine(
                pole,
                (bob_x, bob_y),
                if fighting && f.held { 1 } else { 7 },
                line,
            );
            if fighting || biting {
                self.twine(
                    (bob_x, bob_y),
                    (fx - size / 3, fy),
                    if f.held { 0 } else { 4 },
                    line.scale_alpha(191),
                );
            }
            if flight == 0 || flight == 17 {
                self.foam(bob_x, bob_y + 3, 11, if biting { 255 } else { 149 });
            }
            self.dot(bob_x, bob_y, 14, INK);
            self.dot(bob_x, bob_y, 12, WHITE);
            self.dot(bob_x, bob_y - 3, 8, RED);
            self.fill(bob_x - 1, bob_y - 10, 2, 6, RED);
        }

        self.shade(fx, fy + size / 3, size, size / 4, 115);
        if f.dart() || f.stage == Cast::Landed {
            for n in 0..6 {
                let j = (self.t % 28) as i32;
                let x = fx + (if n % 2 == 0 { 1 } else { -1 }) * (size / 4 + (j + 7 * n) % 28);
                self.ring(x, fy - (j + 11 * n) % 40, 1 + n % 3, DIM.scale_alpha(180));
            }
        }
        self.item(
            9 + f.fish,
            fx,
            fy,
            size,
            if f.stage == Cast::Ready || f.stage == Cast::Waiting {
                214
            } else {
                255
            },
        );
        if biting || f.warning() || f.dart() {
            let v = if biting {
                bob_y - 23
            } else {
                fy - size / 2 - 7
            };
            let u = if biting { bob_x } else { fx };
            self.dot(u, v, 21, INK);
            self.dot(u, v, 18, if biting { GOLD } else { RED });
            self.fill(u - 1, v - 6, 3, 8, INK);
            self.fill(u - 1, v + 4, 3, 3, INK);
        }
        let bar = (w * 3 / 4).min(380);
        let x = (w - bar) / 2;
        let base = h - short / 7;
        let bh = (short / 35).clamp(6, 14);
        if fighting {
            self.item(9 + f.fish, x - 14, base, 20, 255);
            self.gauge(x, base - bh / 2, bar, bh, f.progress, CYAN);
            let col = if f.tight() || f.dart() { RED } else { GOLD };
            self.item(7, x - 14, base + bh + 8, 20, 255);
            self.gauge(x, base + bh / 2 + 8, bar, bh, tension, col);
            self.fill(x + bar * 68 / 100, base + bh / 2 + 6, 2, bh + 4, WHITE);
        } else if biting {
            self.gauge(
                x,
                base,
                bar,
                bh,
                (wait * 1000 / if f.gentle { 140 } else { 83 }) as u16,
                GOLD,
            );
        } else if f.stage == Cast::Ready {
            for i in 0..3 {
                let spot = l.fishing_spot(i);
                let x = spot.left + spot.side / 2;
                let p = self.center(x, base, crab * 2 / 3, crab * 2 / 3);
                self.socket(
                    x,
                    base,
                    spot.side - 3,
                    Color::rgba(4, 26, 78, 218),
                    if i == i32::from(f.spot) {
                        CYAN
                    } else {
                        DIM.scale_alpha(98)
                    },
                );
                self.art.coasts.overlay(
                    &mut self.p,
                    [0, 6, 7][i as usize],
                    p,
                    if i == i32::from(f.spot) { 255 } else { 193 },
                );
                if i == i32::from(f.spot) {
                    self.brackets(x, base, spot.side - 7, CYAN);
                }
            }
        } else if f.stage == Cast::Landed {
            self.glint(fx + size / 3, fy - size / 3, 6, GOLD);
            self.glint(fx - size / 3, fy + size / 4, 4, CYAN);
        }
    }
}
