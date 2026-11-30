//! Screen-space CAD Highway Longitudinal Profile, Top-Down Route Radar,
//! and Traditional Vermilion Red Seal (`朱印`) rendered via `ViewportOverlay` with zero per-frame allocs.

use crate::app::{ContinuumApp, ContinuumAppHandle};
use crate::math::{clamp, cos, sin};
use crate::world::{RoadSample, RoadStructure};
use mirui::{core::model::ModelHandle, render::RenderError, ui::Prop};
use mirui_sprite_stack::ViewportOverlay;
use mirui_sprite_stack::raster::{Canvas, FrameOverlay, OverlayFrame};

const PROFILE_SAMPLES: usize = 64;
const RADAR_SAMPLES: usize = 48;

pub fn continuum_overlay(model: ContinuumAppHandle, compact: bool) -> ViewportOverlay {
    let obs = model.clone();
    ViewportOverlay::new(
        Prop::new(move || obs.revision()),
        HudOverlay::new(model, compact),
    )
}

struct HudOverlay {
    model: ContinuumAppHandle,
    compact: bool,
    visible: bool,
    show_radar: bool,
    show_seal: bool,
    wallpaper: bool,
    car_s: f32,
    car_x: f32,
    car_z: f32,
    car_heading: f32,
    next_boundary_s: Option<f32>,
    pin_rel: Option<[f32; 2]>,
    profile: [RoadSample; PROFILE_SAMPLES],
    radar: [RoadSample; RADAR_SAMPLES],
    frame_size: [usize; 2],
}

impl HudOverlay {
    fn new(model: ContinuumAppHandle, compact: bool) -> Self {
        Self {
            model,
            compact,
            visible: true,
            show_radar: true,
            show_seal: false,
            wallpaper: false,
            car_s: 0.0,
            car_x: 0.0,
            car_z: 0.0,
            car_heading: 0.0,
            next_boundary_s: None,
            pin_rel: None,
            profile: [RoadSample::default(); PROFILE_SAMPLES],
            radar: [RoadSample::default(); RADAR_SAMPLES],
            frame_size: [0, 0],
        }
    }
}

impl FrameOverlay<u64> for HudOverlay {
    fn prepare(&mut self, frame: OverlayFrame, _rev: &u64) -> Result<bool, RenderError> {
        self.frame_size = frame.size;
        if self.compact || frame.size[0] < 160 || frame.size[1] < 100 {
            self.visible = false;
            return Ok(false);
        }
        self.model.read(|app: &ContinuumApp| {
            let sim = &app.sim;
            self.wallpaper = sim.wallpaper_mode;
            self.show_seal = sim.style.has_colophon() && sim.colophon_timer > 0.05;
            self.show_radar = sim.inset_radar && !sim.wallpaper_mode && frame.size[0] >= 260;
            self.car_s = sim.car.s;
            self.car_x = sim.car.x;
            self.car_z = sim.car.z;
            self.car_heading = sim.car.heading;
            self.next_boundary_s = sim.schedule.next_world_boundary(sim.car.s).map(|(s, _)| s);
            self.pin_rel = sim.road.surveyor_pin.active.then(|| {
                let dx = sim.road.surveyor_pin.x - sim.car.x;
                let dz = sim.road.surveyor_pin.z - sim.car.z;
                let ch = cos(sim.car.heading);
                let sh = sin(sim.car.heading);
                [dx * ch - dz * sh, dx * sh + dz * ch]
            });

            // Profile window: -220 m behind -> +1380 m ahead (total 1.6 km engineering preview).
            sim.road
                .fill_profile_window(sim.car.s - 220.0, sim.car.s + 1380.0, &mut self.profile);
            sim.road
                .fill_profile_window(sim.car.s - 90.0, sim.car.s + 680.0, &mut self.radar);
        });
        self.visible = !self.wallpaper || self.show_seal;
        Ok(self.visible)
    }

    fn paint(&self, canvas: &mut Canvas<'_>) {
        if !self.visible {
            return;
        }
        let [w, h] = self.frame_size;
        let is_banner = (w as f32 / h.max(1) as f32) >= 2.55;

        if !self.wallpaper && !is_banner {
            self.paint_profile(canvas, w as i32, h as i32);
        }
        if self.show_radar && !is_banner {
            self.paint_radar(canvas, w as i32, h as i32);
        }
        if self.show_seal {
            self.paint_red_seal(canvas, w as i32, h as i32);
        }
    }
}

impl HudOverlay {
    /// Bottom-left CAD Highway Longitudinal Profile Blueprint.
    fn paint_profile(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        let pw = (w * 36 / 100).clamp(112, 220);
        let ph = (h * 22 / 100).clamp(44, 72);
        let x0 = 10;
        let y0 = h - ph - 10;
        let x1 = x0 + pw;
        let y1 = y0 + ph;

        // Translucent dark drafting plate + 1px architectural frame
        blend_rect(canvas, x0, y0, x1, y1, [12, 18, 28], 178);
        stroke_rect(canvas, x0, y0, x1, y1, [104, 134, 168, 220]);

        // Subtle engineering elevation grid lines
        for row in 1..4 {
            let gy = y0 + ph * row / 4;
            blend_rect(canvas, x0 + 2, gy, x1 - 2, gy + 1, [74, 102, 132], 56);
        }

        // Compute elevation bounds across the 1.6 km preview window
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for smp in &self.profile {
            min_y = min_y.min(smp.ground_y).min(smp.y);
            max_y = max_y.max(smp.ground_y).max(smp.y);
        }
        let span = (max_y - min_y).max(16.0);
        let pad_min = min_y - span * 0.18;
        let pad_span = span * 1.38;

        let map_y = |elev: f32| -> i32 {
            let t = clamp((elev - pad_min) / pad_span, 0.0, 1.0);
            y1 - 4 - ((t * (ph - 10) as f32) as i32)
        };

        // 1. Shaded terrain ground cross-section + bridge piers + design line!
        let inner_w = (pw - 8).max(1);
        for i in 0..PROFILE_SAMPLES {
            let smp = self.profile[i];
            let sx = x0 + 4 + (i as i32 * inner_w) / (PROFILE_SAMPLES as i32 - 1);
            let sy_ground = map_y(smp.ground_y);
            let sy_road = map_y(smp.y);

            // Ground cross-section fill
            blend_rect(
                canvas,
                sx,
                sy_ground,
                (sx + 3).min(x1 - 2),
                y1 - 2,
                [84, 108, 126],
                96,
            );

            // Bridge piers extending down from design line to valley floor!
            if smp.structure == RoadStructure::Bridge && i % 3 == 0 && sy_road < sy_ground {
                blend_rect(
                    canvas,
                    sx,
                    sy_road + 1,
                    sx + 1,
                    sy_ground.min(y1 - 2),
                    [124, 214, 242],
                    165,
                );
            }

            // Switchback tick marks
            if smp.is_switchback {
                blend_rect(
                    canvas,
                    sx,
                    sy_road - 4,
                    sx + 1,
                    sy_road + 4,
                    [252, 206, 98],
                    220,
                );
            }

            // Highway design line (color-coded by engineering structure!)
            let line_col = match smp.structure {
                RoadStructure::Bridge => [110, 232, 255, 255],
                RoadStructure::Tunnel => {
                    // Dashed amber line inside mountain overburden!
                    if i % 2 == 0 {
                        [255, 186, 86, 255]
                    } else {
                        continue;
                    }
                }
                RoadStructure::Corkscrew => [255, 86, 86, 255],
                _ => [246, 248, 252, 255],
            };
            put_px(canvas, sx, sy_road, line_col);
            put_px(canvas, sx + 1, sy_road, line_col);
            put_px(canvas, sx, (sy_road - 1).max(y0 + 2), line_col);
        }

        // 2. Next world boundary dashed vertical line if visible within window!
        if let Some(bs) = self.next_boundary_s {
            let frac = (bs - (self.car_s - 220.0)) / 1600.0;
            if frac > 0.02 && frac < 0.98 {
                let bx = x0 + 4 + (frac * inner_w as f32) as i32;
                let mut py = y0 + 3;
                while py < y1 - 3 {
                    put_px(canvas, bx, py, [248, 214, 122, 235]);
                    py += 3;
                }
            }
        }

        // 3. Glowing orange car station marker (`220 / 1600 = 0.1375` from left)!
        let car_x = x0 + 4 + (inner_w * 220 / 1600);
        let car_smp = self.profile[9];
        let car_y = map_y(car_smp.y);
        blend_rect(
            canvas,
            car_x - 3,
            car_y - 3,
            car_x + 4,
            car_y + 4,
            [255, 134, 48],
            130,
        );
        blend_rect(
            canvas,
            car_x - 1,
            car_y - 1,
            car_x + 2,
            car_y + 2,
            [255, 168, 72],
            255,
        );
    }

    /// Top-right live top-down contour & route alignment radar.
    fn paint_radar(&self, canvas: &mut Canvas<'_>, w: i32, _h: i32) {
        let side = (w * 15 / 100).clamp(52, 82);
        let x1 = w - 10;
        let x0 = x1 - side;
        let y0 = 36;
        let y1 = y0 + side;

        blend_rect(canvas, x0, y0, x1, y1, [12, 18, 28], 170);
        stroke_rect(canvas, x0, y0, x1, y1, [92, 126, 158, 210]);

        let cx = x0 + side / 2;
        let cy = y1 - side / 4;
        let ch = cos(self.car_heading);
        let sh = sin(self.car_heading);
        let scale = (side as f32) / 520.0;

        // Subtle radar range crosshair
        blend_rect(canvas, cx, y0 + 3, cx + 1, y1 - 3, [72, 102, 130], 50);
        blend_rect(canvas, x0 + 3, cy, x1 - 3, cy + 1, [72, 102, 130], 50);

        for smp in &self.radar {
            let dx = smp.x - self.car_x;
            let dz = smp.z - self.car_z;
            let right = dx * ch - dz * sh;
            let fwd = dx * sh + dz * ch;
            let rx = cx + (right * scale) as i32;
            let ry = cy - (fwd * scale) as i32;
            if rx > x0 + 2 && rx < x1 - 2 && ry > y0 + 2 && ry < y1 - 2 {
                let col = match smp.structure {
                    RoadStructure::Bridge => [98, 228, 255, 255],
                    RoadStructure::Tunnel => [255, 186, 78, 255],
                    RoadStructure::Corkscrew => [255, 84, 84, 255],
                    _ => [226, 234, 244, 255],
                };
                put_px(canvas, rx, ry, col);
                put_px(canvas, rx + 1, ry, col);
            }
        }

        // Surveyor pinned target crosshair!
        if let Some([pr, pf]) = self.pin_rel {
            let px = (cx + (pr * scale) as i32).clamp(x0 + 4, x1 - 4);
            let py = (cy - (pf * scale) as i32).clamp(y0 + 4, y1 - 4);
            blend_rect(canvas, px - 3, py, px + 4, py + 1, [255, 122, 48], 240);
            blend_rect(canvas, px, py - 3, px + 1, py + 4, [255, 122, 48], 240);
        }

        // Orange car marker at radar focus
        blend_rect(canvas, cx - 2, cy - 2, cx + 3, cy + 3, [255, 136, 52], 255);
    }

    /// Traditional carved vermilion square seal (`朱印`) for Ink & Qianjiang styles.
    fn paint_red_seal(&self, canvas: &mut Canvas<'_>, w: i32, _h: i32) {
        let s = 18;
        let x0 = w - 28;
        let y0 = if self.show_radar { 126 } else { 42 };
        let red = [194, 42, 34, 240];
        let paper = [242, 236, 222, 220];

        blend_rect(canvas, x0, y0, x0 + s, y0 + s, [194, 42, 34], 230);
        stroke_rect(canvas, x0 + 2, y0 + 2, x0 + s - 2, y0 + s - 2, paper);
        // Carved archaic seal strokes inside the vermilion square
        blend_rect(
            canvas,
            x0 + 5,
            y0 + 5,
            x0 + s - 5,
            y0 + 6,
            [242, 236, 222],
            225,
        );
        blend_rect(
            canvas,
            x0 + 8,
            y0 + 5,
            x0 + 10,
            y0 + s - 5,
            [242, 236, 222],
            225,
        );
        blend_rect(
            canvas,
            x0 + 5,
            y0 + 9,
            x0 + s - 5,
            y0 + 10,
            [242, 236, 222],
            225,
        );
        blend_rect(
            canvas,
            x0 + 5,
            y0 + s - 6,
            x0 + s - 5,
            y0 + s - 5,
            [242, 236, 222],
            225,
        );
        let _ = red;
    }
}

#[inline]
fn put_px(canvas: &mut Canvas<'_>, x: i32, y: i32, rgba: [u8; 4]) {
    let [left, top, right, bottom] = canvas.clip;
    if x < left || x >= right || y < top || y >= bottom {
        return;
    }
    let lx = (x - canvas.origin[0]) as usize;
    let ly = (y - canvas.origin[1]) as usize;
    let off = (ly * canvas.pitch + lx) * 4;
    if off + 4 <= canvas.bytes.len() {
        canvas.bytes[off..off + 4].copy_from_slice(&rgba);
    }
}

fn blend_rect(
    canvas: &mut Canvas<'_>,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    rgb: [u8; 3],
    alpha: u8,
) {
    let [left, top, right, bottom] = canvas.clip;
    let cx0 = x0.max(left);
    let cy0 = y0.max(top);
    let cx1 = x1.min(right);
    let cy1 = y1.min(bottom);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let a = u16::from(alpha);
    let inv = 255 - a;
    for y in cy0..cy1 {
        let ly = (y - canvas.origin[1]) as usize;
        for x in cx0..cx1 {
            let lx = (x - canvas.origin[0]) as usize;
            let off = (ly * canvas.pitch + lx) * 4;
            if off + 4 <= canvas.bytes.len() {
                canvas.bytes[off] =
                    ((u16::from(rgb[0]) * a + u16::from(canvas.bytes[off]) * inv) / 255) as u8;
                canvas.bytes[off + 1] =
                    ((u16::from(rgb[1]) * a + u16::from(canvas.bytes[off + 1]) * inv) / 255) as u8;
                canvas.bytes[off + 2] =
                    ((u16::from(rgb[2]) * a + u16::from(canvas.bytes[off + 2]) * inv) / 255) as u8;
                canvas.bytes[off + 3] = 255;
            }
        }
    }
}

fn stroke_rect(canvas: &mut Canvas<'_>, x0: i32, y0: i32, x1: i32, y1: i32, rgba: [u8; 4]) {
    for x in x0..x1 {
        put_px(canvas, x, y0, rgba);
        put_px(canvas, x, y1 - 1, rgba);
    }
    for y in y0..y1 {
        put_px(canvas, x0, y, rgba);
        put_px(canvas, x1 - 1, y, rgba);
    }
}
