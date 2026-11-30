//! Pure integer / fixed-point depth-aware screen-space stylizer invoked from `SceneLayers::post_tile`.
//! Runs in-place on `SceneCanvas` (`color` + `depth`) with zero heap allocations and zero floats.

use crate::math::{clamp, fx};
use crate::sim::{StyleId, StyleTransition};
use mirui::types::Fixed;
use mirui_sprite_stack::raster::SceneCanvas;

/// 4×4 Bayer ordered dithering threshold matrix (`0..15`).
const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

#[derive(Clone, Copy, Debug)]
pub struct StylePassConfig {
    pub active: StyleId,
    pub transition: StyleTransition,
    pub split_curtain: Option<(StyleId, Fixed)>,
    pub far_depth: Fixed,
}

impl StylePassConfig {
    /// Applies the active visual style (plus optional scroll wipe or live split-curtain comparison)
    /// directly in-place onto `tile.color` using `tile.depth`.
    pub fn apply(&self, tile: &mut SceneCanvas<'_, '_>) {
        let needs_work = self.active != StyleId::Voxel
            || self.transition.progress < fx(255, 256)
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
        let full_w = tile.color.width.max(1) as i32;

        let wipe_x = if self.transition.progress < fx(255, 256) {
            Some((self.transition.progress * full_w).to_int())
        } else {
            None
        };
        let split_x = self
            .split_curtain
            .map(|(_, ratio)| (clamp(ratio, fx(5, 100), fx(95, 100)) * full_w).to_int());

        let depth_cap_i = self.far_depth.to_int().max(60);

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

                if let Some(wx) = wipe_x
                    && (x - wx).abs() <= 1
                {
                    tile.color.bytes[px_off..px_off + 4].copy_from_slice(&[218, 66, 52, 255]);
                    continue;
                }
                if let Some(sx) = split_x
                    && x == sx
                {
                    tile.color.bytes[px_off..px_off + 4].copy_from_slice(&[246, 214, 128, 255]);
                    continue;
                }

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

                // Normalized depth in `0..=256`.
                let depth_256 = if is_sky {
                    256
                } else {
                    ((d_cur.to_int().max(0) * 256) / depth_cap_i).clamp(0, 256)
                };

                // Edge strength in `0..=256`.
                let edge_256 = depth_edge_256(d_cur, d_right, d_down, is_sky);

                let out = match style {
                    StyleId::Voxel => [r, g, b],
                    StyleId::Ink => shade_ink(x, y, [r, g, b], depth_256, edge_256, is_sky, false),
                    StyleId::Qianjiang => {
                        shade_ink(x, y, [r, g, b], depth_256, edge_256, is_sky, true)
                    }
                    StyleId::Blueprint => {
                        shade_blueprint(x, y, [r, g, b], d_cur, depth_256, edge_256, is_sky)
                    }
                    StyleId::Cel => shade_cel([r, g, b], edge_256, is_sky),
                    StyleId::Woodblock => {
                        shade_woodblock(x, y, [r, g, b], depth_256, edge_256, is_sky)
                    }
                    StyleId::Pixel => {
                        let bx = (x & !1).max(left);
                        let by = (y & !1).max(top);
                        if x == bx && y == by {
                            shade_pixel(x, y, [r, g, b])
                        } else {
                            let b_off = (((by - oy) as usize) * pitch + ((bx - ox) as usize)) * 4;
                            if b_off + 3 <= tile.color.bytes.len() {
                                [
                                    tile.color.bytes[b_off],
                                    tile.color.bytes[b_off + 1],
                                    tile.color.bytes[b_off + 2],
                                ]
                            } else {
                                shade_pixel(x, y, [r, g, b])
                            }
                        }
                    }
                    StyleId::Dither => shade_dither(x, y, [r, g, b], edge_256, is_sky),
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
fn depth_edge_256(d: Fixed, dr: Fixed, dd: Fixed, is_sky: bool) -> i32 {
    let sky_thresh = Fixed::MAX - Fixed::ONE;
    let r_sky = dr >= sky_thresh;
    let d_sky = dd >= sky_thresh;
    if is_sky != r_sky || is_sky != d_sky {
        return 256;
    }
    if is_sky {
        return 0;
    }
    let jump = (d - dr).abs().max((d - dd).abs());
    let thresh = (d / 7).max(fx(34, 10));
    if jump > thresh {
        let excess = (jump - thresh) * 256;
        let denom = thresh.max(Fixed::ONE);
        (excess / denom).to_int().clamp(84, 256)
    } else {
        0
    }
}

/// Pure integer BT.601 luminance in `0..=255`.
#[inline]
const fn lum_255(r: u8, g: u8, b: u8) -> i32 {
    (77 * (r as i32) + 150 * (g as i32) + 29 * (b as i32)) >> 8
}

/// Subtle deterministic Xuan paper grain in `-6..=6`.
#[inline]
const fn paper_grain_i(x: i32, y: i32) -> i32 {
    let h = ((x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u32)
        .wrapping_mul(1_274_126_177);
    (((h >> 24) as i32) * 12 / 255) - 6
}

#[inline]
const fn mix_u8(a: i32, b: i32, k_256: i32) -> u8 {
    let k = if k_256 < 0 {
        0
    } else if k_256 > 256 {
        256
    } else {
        k_256
    };
    let v = (a * (256 - k) + b * k) >> 8;
    if v < 0 {
        0
    } else if v > 255 {
        255
    } else {
        v as u8
    }
}

/// Traditional sumi Ink (`qianjiang = false`) & Qianjiang mineral washes (`qianjiang = true`).
fn shade_ink(
    x: i32,
    y: i32,
    rgb: [u8; 3],
    depth_256: i32,
    edge_256: i32,
    is_sky: bool,
    qianjiang: bool,
) -> [u8; 3] {
    let grain = paper_grain_i(x, y);
    let paper = [
        (242 + grain).clamp(0, 255),
        (236 + grain).clamp(0, 255),
        (222 + grain).clamp(0, 255),
    ];
    let lum = lum_255(rgb[0], rgb[1], rgb[2]);

    if is_sky {
        let wash = (((255 - lum) * 62) >> 8).clamp(0, 56);
        let tint = if qianjiang {
            [188, 206, 214]
        } else {
            [208, 210, 204]
        };
        return [
            mix_u8(paper[0], tint[0], wash),
            mix_u8(paper[1], tint[1], wash),
            mix_u8(paper[2], tint[2], wash),
        ];
    }

    // Valley mist留白 dissolves distant peaks cleanly into Xuan paper!
    let d2 = (depth_256 * depth_256) >> 8;
    let mist = ((d2 * 215) >> 8).clamp(0, 220);
    let contrast_lum = (((lum - 30) * 316) >> 8).clamp(0, 255);
    let raw_ink = (((255 - contrast_lum) * 240) >> 8) + grain;
    let ink_density = (raw_ink.clamp(10, 240) * (256 - mist)) >> 8;
    let ink_edge = (edge_256 * (256 - ((depth_256 * 90) >> 8))) >> 8;

    let (base_r, base_g, base_b) = if qianjiang {
        let r_i = i32::from(rgb[0]);
        let g_i = i32::from(rgb[1]);
        let b_i = i32::from(rgb[2]);
        let is_green = g_i > r_i + 8 && g_i > b_i + 6;
        let is_warm = r_i > b_i + 16;
        let wash_rgb = if depth_256 > 86 {
            [68, 104, 134] // Mineral indigo far peaks (花青)
        } else if is_green {
            [86, 124, 78] // Mineral sap-green foliage (汁绿)
        } else if is_warm {
            [178, 120, 74] // Warm light-ochre earth & sandstone (赭石)
        } else {
            [72, 76, 84] // Pine-soot ink road & slate
        };
        let t = ((ink_density * 276) >> 8).clamp(0, 224);
        (
            i32::from(mix_u8(paper[0], wash_rgb[0], t)),
            i32::from(mix_u8(paper[1], wash_rgb[1], t)),
            i32::from(mix_u8(paper[2], wash_rgb[2], t)),
        )
    } else {
        (
            i32::from(mix_u8(paper[0], 24, ink_density)),
            i32::from(mix_u8(paper[1], 27, ink_density)),
            i32::from(mix_u8(paper[2], 32, ink_density)),
        )
    };

    let k = ((ink_edge * 224) >> 8).clamp(0, 224);
    [
        mix_u8(base_r, 24, k),
        mix_u8(base_g, 26, k),
        mix_u8(base_b, 30, k),
    ]
}

/// Mirui-exclusive Civil-Engineering Cyanotype Blueprint style with 3D depth contour rings.
fn shade_blueprint(
    x: i32,
    y: i32,
    rgb: [u8; 3],
    d_cur: Fixed,
    depth_256: i32,
    edge_256: i32,
    is_sky: bool,
) -> [u8; 3] {
    let grid = if x.rem_euclid(24) == 0 || y.rem_euclid(24) == 0 {
        12
    } else {
        0
    };
    if is_sky {
        return [
            (11 + grid / 2) as u8,
            (38 + grid) as u8,
            (74 + (grid * 7) / 5) as u8,
        ];
    }

    // Highlight crimson accents (car lightbar, beacons) in vibrant engineering orange!
    if rgb[0] > 210 && rgb[1] < 95 && rgb[2] < 95 {
        return [255, 134, 58];
    }

    let lum = lum_255(rgb[0], rgb[1], rgb[2]);
    // 3D depth contour ring every 18 meters (`d % 18 < 0.28`).
    let d_mod = d_cur - (d_cur / 18).floor() * 18;
    let contour = if d_mod < fx(28, 100) && depth_256 < 218 {
        (148 * (256 - ((depth_256 * 140) >> 8))) >> 8
    } else {
        0
    };

    let line = edge_256.max(contour).clamp(0, 244);
    let base_r = 14 + ((lum * 32) >> 8) + (grid * 2) / 5;
    let base_g = 52 + ((lum * 72) >> 8) + (grid * 4) / 5;
    let base_b = 98 + ((lum * 88) >> 8) + grid;

    [
        mix_u8(base_r, 226, line),
        mix_u8(base_g, 244, line),
        mix_u8(base_b, 255, line),
    ]
}

/// Hue-preserving 4-band Cel shading with dark silhouette contours.
fn shade_cel(rgb: [u8; 3], edge_256: i32, is_sky: bool) -> [u8; 3] {
    if is_sky {
        return rgb;
    }
    let lum = lum_255(rgb[0], rgb[1], rgb[2]).max(3);
    let band = (lum * 4) / 256; // 0..3
    let q_lum = band * 64 + 30;
    let scale_256 = ((q_lum * 256) / lum).clamp(140, 370);
    let r = ((i32::from(rgb[0]) * scale_256) >> 8).clamp(0, 255);
    let g = ((i32::from(rgb[1]) * scale_256) >> 8).clamp(0, 255);
    let b = ((i32::from(rgb[2]) * scale_256) >> 8).clamp(0, 255);
    let k = ((edge_256 * 230) >> 8).clamp(0, 230);
    [mix_u8(r, 22, k), mix_u8(g, 24, k), mix_u8(b, 34, k)]
}

/// 6-ink Ukiyo-e / Japanese woodblock print (`版画`) on warm fibrous washi paper
/// with carved sumi key-block contours and registration ink blocks.
fn shade_woodblock(
    x: i32,
    y: i32,
    rgb: [u8; 3],
    depth_256: i32,
    edge_256: i32,
    is_sky: bool,
) -> [u8; 3] {
    // Subtle horizontal woodblock grain fiber texture (`-5..=5`).
    let fiber = paper_grain_i(x / 4, y);
    let washi = [
        (242 + fiber).clamp(0, 255) as u8,
        (233 + fiber).clamp(0, 255) as u8,
        (212 + fiber).clamp(0, 255) as u8,
    ];
    let key_ink = [26u8, 28, 34];

    if edge_256 > 96 {
        return key_ink;
    }

    // 7 print plates: washi paper, indigo, cerulean, moss green, ochre, vermilion, key ink.
    const PRINT_PLATES: [[u8; 3]; 7] = [
        [242, 233, 212], // Washi paper
        [34, 62, 108],   // Prussian indigo
        [98, 148, 184],  // Cerulean sky/sea
        [76, 114, 72],   // Moss pine green
        [194, 138, 78],  // Warm ochre
        [208, 66, 52],   // Vermilion seal red
        [44, 48, 56],    // Soft charcoal slate
    ];

    let r = i32::from(rgb[0]);
    let g = i32::from(rgb[1]);
    let b = i32::from(rgb[2]);
    let lum = lum_255(rgb[0], rgb[1], rgb[2]);

    // Bold vermilion callout for taillights / beacons / red accents.
    if r > 185 && r > g + 70 && r > b + 70 {
        return PRINT_PLATES[5];
    }

    // Sky prints as clean flat washi -> cerulean -> prussian indigo horizontal woodblock gradation.
    if is_sky {
        let bayer = i32::from(BAYER4[(y & 3) as usize][(x & 3) as usize]) * 3 - 24;
        let sky_l = lum + bayer;
        return if sky_l > 192 {
            washi
        } else if sky_l > 118 {
            PRINT_PLATES[2]
        } else {
            PRINT_PLATES[1]
        };
    }

    // Nearest print plate in weighted integer RGB space, with distant peak indigo fade.
    let mut best = PRINT_PLATES[0];
    let mut best_d = i32::MAX;
    for plate in PRINT_PLATES {
        let dr = r - i32::from(plate[0]);
        let dg = g - i32::from(plate[1]);
        let db = b - i32::from(plate[2]);
        let dist = dr * dr * 2 + dg * dg * 4 + db * db;
        if dist < best_d {
            best_d = dist;
            best = plate;
        }
    }
    if depth_256 > 135 && best != PRINT_PLATES[5] {
        best = [
            mix_u8(i32::from(best[0]), i32::from(PRINT_PLATES[2][0]), 110),
            mix_u8(i32::from(best[1]), i32::from(PRINT_PLATES[2][1]), 110),
            mix_u8(i32::from(best[2]), i32::from(PRINT_PLATES[2][2]), 110),
        ];
    }
    [
        (i32::from(best[0]) + fiber).clamp(0, 255) as u8,
        (i32::from(best[1]) + fiber).clamp(0, 255) as u8,
        (i32::from(best[2]) + fiber).clamp(0, 255) as u8,
    ]
}

/// Curated 24-color retro pixel-art studio palette (`像素`) spanning all 12 worlds.
const PIXEL_PALETTE_24: [[u8; 3]; 24] = [
    [14, 18, 28],    // Deep obsidian night
    [36, 42, 54],    // Dark slate asphalt
    [76, 82, 92],    // Mid asphalt / stone
    [136, 138, 136], // Concrete / limestone
    [198, 196, 188], // Pale stone / silver
    [244, 242, 234], // Crisp snow / pearl
    [28, 66, 136],   // Deep sky blue
    [76, 136, 196],  // Mid sky cerulean
    [164, 206, 232], // Pale mist sky
    [22, 72, 92],    // Deep sea teal
    [52, 146, 160],  // Turquoise shelf
    [88, 230, 242],  // Luminous cyan hover/crystal
    [34, 58, 32],    // Deep pine canopy
    [72, 106, 52],   // Alpine meadow olive
    [122, 142, 74],  // Sunlit pasture green
    [194, 172, 96],  // Golden wheat / sand
    [220, 186, 134], // Warm dune sand
    [176, 114, 72],  // Terracotta sandstone
    [114, 68, 46],   // Cedar bark / dark rock
    [224, 58, 46],   // Stratos crimson accent
    [252, 148, 54],  // Magma / sunset amber
    [254, 224, 126], // Sun / headlight gold
    [68, 42, 88],    // Twilight violet / amethyst
    [176, 98, 198],  // Cavern crystal violet
];

fn shade_pixel(x: i32, y: i32, rgb: [u8; 3]) -> [u8; 3] {
    // Subtle ordered 2x2 Bayer dither nudge (`-4..=4`) for crisp retro pixel gradients.
    let dither = match ((x >> 1) & 1, (y >> 1) & 1) {
        (0, 0) => -4,
        (1, 1) => 4,
        (1, 0) => 1,
        _ => -1,
    };
    let r = (i32::from(rgb[0]) + dither).clamp(0, 255);
    let g = (i32::from(rgb[1]) + dither).clamp(0, 255);
    let b = (i32::from(rgb[2]) + dither).clamp(0, 255);
    let mut best = PIXEL_PALETTE_24[0];
    let mut best_d = i32::MAX;
    for p in PIXEL_PALETTE_24 {
        let dr = r - i32::from(p[0]);
        let dg = g - i32::from(p[1]);
        let db = b - i32::from(p[2]);
        let dist = dr * dr * 3 + dg * dg * 4 + db * db * 2;
        if dist < best_d {
            best_d = dist;
            best = p;
        }
    }
    best
}

/// 1-bit E-ink / Woodcut ordered Bayer dither with bold ridge outlines.
fn shade_dither(x: i32, y: i32, rgb: [u8; 3], edge_256: i32, is_sky: bool) -> [u8; 3] {
    let paper = [238, 236, 226];
    let ink = [24, 26, 30];
    if edge_256 > 120 {
        return ink;
    }
    let lum = lum_255(rgb[0], rgb[1], rgb[2]) + if is_sky { 52 } else { 24 };
    let thresh = i32::from(BAYER4[(y & 3) as usize][(x & 3) as usize]) * 16 + 8;
    if lum >= thresh { paper } else { ink }
}
