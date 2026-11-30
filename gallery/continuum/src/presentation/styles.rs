//! Depth-aware screen-space stylizer invoked directly from `SceneLayers::post_tile`.
//! Runs in-place on `SceneCanvas` (`color` + `depth`) with zero heap allocations,
//! supporting both full-frame Desktop and 32×32 tiled Compact modes.

use crate::math::{clamp, floor};
use crate::sim::{StyleId, StyleTransition};
use mirui::types::Fixed;
use mirui_sprite_stack::raster::SceneCanvas;

/// 4×4 Bayer ordered dithering threshold matrix (`0..15`).
const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

#[derive(Clone, Copy, Debug)]
pub struct StylePassConfig {
    pub active: StyleId,
    pub transition: StyleTransition,
    pub split_curtain: Option<(StyleId, f32)>,
    pub far_depth: f32,
}

impl StylePassConfig {
    /// Applies the active visual style (plus optional scroll wipe or live split-curtain comparison)
    /// directly in-place onto `tile.color` using `tile.depth`.
    pub fn apply(&self, tile: &mut SceneCanvas<'_, '_>) {
        let needs_work = self.active != StyleId::Voxel
            || self.transition.progress < 0.999
            || self.split_curtain.is_some();
        if !needs_work {
            return;
        }

        let [left, top, right, bottom] = tile.color.clip;
        if left >= right || top >= bottom {
            return;
        }
        let pitch = tile.color.pitch;
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let full_w = tile.color.width.max(1) as f32;

        // Scroll wipe seam X (in virtual screen pixels) when transitioning between styles.
        let wipe_x = if self.transition.progress < 0.999 {
            Some((self.transition.progress * full_w) as i32)
        } else {
            None
        };
        let split_x = self
            .split_curtain
            .map(|(_, ratio)| (clamp(ratio, 0.05, 0.95) * full_w) as i32);

        let depth_cap = Fixed::from_f32(self.far_depth.max(60.0));

        for y in top..bottom {
            let ly = (y - oy) as usize;
            let ly_next = ((y + 1).min(bottom - 1) - oy) as usize;
            for x in left..right {
                let lx = (x - ox) as usize;
                let lx_next = ((x + 1).min(right - 1) - ox) as usize;
                let idx = ly * pitch + lx;
                let px_off = idx * 4;
                if px_off + 4 > tile.color.bytes.len() || idx >= tile.depth.len() {
                    continue;
                }

                // Draw crisp scroll-wipe vermilion seam or split-curtain divider line.
                if let Some(wx) = wipe_x
                    && (x - wx).abs() <= 1
                {
                    tile.color.bytes[px_off..px_off + 4].copy_from_slice(&[218, 66, 52, 255]);
                    continue;
                }
                if let Some(sx) = split_x
                    && (x - sx).abs() == 0
                {
                    tile.color.bytes[px_off..px_off + 4].copy_from_slice(&[246, 214, 128, 255]);
                    continue;
                }

                // Determine which style owns this pixel.
                let style = if let Some((second, _)) = self.split_curtain
                    && let Some(sx) = split_x
                    && x > sx
                {
                    second
                } else if let Some(wx) = wipe_x {
                    if x <= wx {
                        self.transition.to
                    } else {
                        self.transition.from
                    }
                } else {
                    self.active
                };

                if style == StyleId::Voxel {
                    continue;
                }

                let r = tile.color.bytes[px_off];
                let g = tile.color.bytes[px_off + 1];
                let b = tile.color.bytes[px_off + 2];

                let d_cur = tile.depth[idx];
                let is_sky = d_cur >= Fixed::MAX - Fixed::ONE;
                let d_right = tile.depth[ly * pitch + lx_next];
                let d_down = tile.depth[ly_next * pitch + lx];

                // Compute normalized depth & silhouette discontinuity edge strength.
                let depth_norm = if is_sky {
                    1.0
                } else {
                    clamp(d_cur.to_f32() / depth_cap.to_f32(), 0.0, 1.0)
                };

                let edge = depth_edge_strength(d_cur, d_right, d_down, is_sky);

                let out = match style {
                    StyleId::Voxel => [r, g, b],
                    StyleId::Ink => shade_ink(x, y, [r, g, b], depth_norm, edge, is_sky, false),
                    StyleId::Qianjiang => {
                        shade_ink(x, y, [r, g, b], depth_norm, edge, is_sky, true)
                    }
                    StyleId::Blueprint => {
                        shade_blueprint(x, y, [r, g, b], d_cur, depth_norm, edge, is_sky)
                    }
                    StyleId::Cel => shade_cel([r, g, b], edge, is_sky),
                    StyleId::Dither => shade_dither(x, y, [r, g, b], edge, is_sky),
                };

                tile.color.bytes[px_off] = out[0];
                tile.color.bytes[px_off + 1] = out[1];
                tile.color.bytes[px_off + 2] = out[2];
                tile.color.bytes[px_off + 3] = 255;
            }
        }
    }
}

#[inline]
fn depth_edge_strength(d: Fixed, dr: Fixed, dd: Fixed, is_sky: bool) -> f32 {
    let sky_thresh = Fixed::MAX - Fixed::ONE;
    let r_sky = dr >= sky_thresh;
    let d_sky = dd >= sky_thresh;
    if is_sky != r_sky || is_sky != d_sky {
        return 1.0;
    }
    if is_sky {
        return 0.0;
    }
    let jump_r = (d - dr).abs().to_f32();
    let jump_d = (d - dd).abs().to_f32();
    let max_jump = jump_r.max(jump_d);
    let threshold = (d.to_f32() * 0.11).max(2.6);
    if max_jump > threshold {
        clamp((max_jump - threshold) / (threshold * 0.9), 0.35, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn luminance(r: u8, g: u8, b: u8) -> f32 {
    (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
}

#[inline]
fn paper_grain(x: i32, y: i32) -> f32 {
    let h = ((x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u32)
        .wrapping_mul(1_274_126_177);
    let n = ((h >> 24) as f32) * (1.0 / 255.0);
    (n - 0.5) * 0.045
}

/// Traditional sumi Ink (`qianjiang = false`) and Qianjiang Light-Ochre/Indigo (`qianjiang = true`).
fn shade_ink(
    x: i32,
    y: i32,
    rgb: [u8; 3],
    depth_norm: f32,
    edge: f32,
    is_sky: bool,
    qianjiang: bool,
) -> [u8; 3] {
    let grain = paper_grain(x, y);
    // Warm Xuan paper tone.
    let paper = [
        242.0 + grain * 45.0,
        236.0 + grain * 42.0,
        222.0 + grain * 38.0,
    ];
    if is_sky {
        // Subtle misty wash gradient on Xuan paper sky.
        let lum = luminance(rgb[0], rgb[1], rgb[2]);
        let wash = clamp((1.0 - lum) * 0.24, 0.0, 0.22);
        let tint = if qianjiang {
            [188.0, 206.0, 214.0]
        } else {
            [208.0, 210.0, 204.0]
        };
        return [
            clamp(paper[0] * (1.0 - wash) + tint[0] * wash, 0.0, 255.0) as u8,
            clamp(paper[1] * (1.0 - wash) + tint[1] * wash, 0.0, 255.0) as u8,
            clamp(paper[2] * (1.0 - wash) + tint[2] * wash, 0.0, 255.0) as u8,
        ];
    }

    let lum = luminance(rgb[0], rgb[1], rgb[2]);
    // Valley mist留白 dissolves distant peaks cleanly into warm Xuan paper white!
    let mist = (depth_norm * depth_norm * 0.84).clamp(0.0, 0.86);
    // Rich Song/Yuan sumi contrast: deep pine-soot darks near, delicate mist far.
    let contrast_lum = clamp((lum - 0.12) * 1.24, 0.0, 1.0);
    let ink_density = clamp((1.0 - contrast_lum) * 0.94 + grain * 0.7, 0.04, 0.94) * (1.0 - mist);
    let ink_edge = edge * (1.0 - depth_norm * 0.35);

    let (base_r, base_g, base_b) = if qianjiang {
        // Qianjiang mineral washes: ochre (赭石) for earth/road, sap green (汁绿) for foliage, indigo (花青) for far peaks!
        let r_f = f32::from(rgb[0]);
        let g_f = f32::from(rgb[1]);
        let b_f = f32::from(rgb[2]);
        let is_green = g_f > r_f + 10.0 && g_f > b_f + 4.0;
        let is_warm = r_f > b_f + 18.0;
        let wash_rgb = if depth_norm > 0.36 {
            [72.0, 108.0, 136.0] // Mineral indigo far peaks (花青)
        } else if is_green {
            [92.0, 134.0, 86.0] // Sap green foliage (汁绿)
        } else if is_warm {
            [184.0, 122.0, 74.0] // Light ochre earth & road (赭石)
        } else {
            [74.0, 78.0, 84.0] // Pine-soot ink road/rock
        };
        let t = clamp(ink_density * 1.12, 0.0, 0.88);
        (
            paper[0] * (1.0 - t) + wash_rgb[0] * t,
            paper[1] * (1.0 - t) + wash_rgb[1] * t,
            paper[2] * (1.0 - t) + wash_rgb[2] * t,
        )
    } else {
        // Pure monochrome sumi ink wash.
        let ink = [20.0, 23.0, 28.0];
        (
            paper[0] * (1.0 - ink_density) + ink[0] * ink_density,
            paper[1] * (1.0 - ink_density) + ink[1] * ink_density,
            paper[2] * (1.0 - ink_density) + ink[2] * ink_density,
        )
    };

    // Crisp dark ink brush outline on depth ridges!
    let sumi = [20.0, 22.0, 26.0];
    let k = clamp(ink_edge * 0.92, 0.0, 0.92);
    [
        clamp(base_r * (1.0 - k) + sumi[0] * k, 0.0, 255.0) as u8,
        clamp(base_g * (1.0 - k) + sumi[1] * k, 0.0, 255.0) as u8,
        clamp(base_b * (1.0 - k) + sumi[2] * k, 0.0, 255.0) as u8,
    ]
}

/// Mirui-exclusive Civil-Engineering Cyanotype Blueprint style with 3D depth contour rings!
fn shade_blueprint(
    x: i32,
    y: i32,
    rgb: [u8; 3],
    d_cur: Fixed,
    depth_norm: f32,
    edge: f32,
    is_sky: bool,
) -> [u8; 3] {
    // Subtle CAD drafting grid every 24 px.
    let grid = if x.rem_euclid(24) == 0 || y.rem_euclid(24) == 0 {
        12.0
    } else {
        0.0
    };
    if is_sky {
        return [
            (11.0 + grid * 0.5) as u8,
            (38.0 + grid) as u8,
            (74.0 + grid * 1.4) as u8,
        ];
    }

    // Highlight vivid red/amber/cyan accents (car lightbar, hover thrusters, beacons) in engineering orange!
    let is_accent = rgb[0] > 210 && rgb[1] < 95 && rgb[2] < 95;
    if is_accent {
        return [255, 134, 58];
    }

    let lum = luminance(rgb[0], rgb[1], rgb[2]);
    // Razor-sharp 3D CAD elevation/depth contour rings every 18 meters.
    let d_f = d_cur.to_f32();
    let contour_phase = (d_f % 18.0).abs();
    let contour = if contour_phase < 0.28 && depth_norm < 0.85 {
        0.58 * (1.0 - depth_norm * 0.55)
    } else {
        0.0
    };

    let line = edge.max(contour);
    let base_r = 14.0 + lum * 32.0 + grid * 0.4;
    let base_g = 52.0 + lum * 72.0 + grid * 0.8;
    let base_b = 98.0 + lum * 88.0 + grid;

    let white = [226.0, 244.0, 255.0];
    let k = clamp(line, 0.0, 0.95);
    [
        clamp(base_r * (1.0 - k) + white[0] * k, 0.0, 255.0) as u8,
        clamp(base_g * (1.0 - k) + white[1] * k, 0.0, 255.0) as u8,
        clamp(base_b * (1.0 - k) + white[2] * k, 0.0, 255.0) as u8,
    ]
}

/// Crisp hue-preserving 4-band anime Cel shading with dark silhouette contours.
fn shade_cel(rgb: [u8; 3], edge: f32, is_sky: bool) -> [u8; 3] {
    if is_sky {
        return rgb;
    }
    let lum = luminance(rgb[0], rgb[1], rgb[2]).max(0.01);
    let q_lum = (floor(lum * 4.2) + 0.45) / 4.2;
    let ratio = clamp(q_lum / lum, 0.55, 1.45);
    let r = clamp(f32::from(rgb[0]) * ratio, 0.0, 255.0);
    let g = clamp(f32::from(rgb[1]) * ratio, 0.0, 255.0);
    let b = clamp(f32::from(rgb[2]) * ratio, 0.0, 255.0);
    let k = clamp(edge * 0.90, 0.0, 0.90);
    [
        (r * (1.0 - k) + 22.0 * k) as u8,
        (g * (1.0 - k) + 24.0 * k) as u8,
        (b * (1.0 - k) + 34.0 * k) as u8,
    ]
}

/// 1-bit E-ink / Woodcut ordered Bayer dither with bold ridge outlines.
fn shade_dither(x: i32, y: i32, rgb: [u8; 3], edge: f32, is_sky: bool) -> [u8; 3] {
    let paper = [236, 234, 224];
    let ink = [24, 26, 30];
    if edge > 0.42 {
        return ink;
    }
    let lum = luminance(rgb[0], rgb[1], rgb[2]) + if is_sky { 0.14 } else { 0.0 };
    let thresh = (f32::from(BAYER4[(y & 3) as usize][(x & 3) as usize]) + 0.5) / 16.0;
    if lum >= thresh { paper } else { ink }
}
