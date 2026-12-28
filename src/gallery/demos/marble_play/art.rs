//! The playfield is small and its shapes repeat. Keep their coverage and
//! highlights as packed, read-only indices. Colour changes select a palette,
//! and the software renderer can copy only the rows in the current strip.
use super::board::Rows;
use super::painter::BoardPainter;
use crate::gallery::play::marble::{Field, MARBLE_COLORS, ORIGIN_Y, PALETTE, RAILS};
use crate::prelude::*;
use crate::render::texture::{IndexedFormat, Texture};

type Table = [[u8; 4]; 16];

fn indexed(pixels: &'static [u8], w: usize, h: usize, palette: &'static Table) -> Texture<'static> {
    Texture::from_indexed(
        pixels,
        w as u16,
        h as u16,
        IndexedFormat::I4,
        palette.as_flattened(),
    )
    .expect("packed playfield sprite")
    .with_transient(false)
}

// The widest field is just under 664 board units at 479 × 240.
const DOT_WIDTH: usize = 40 * 16 + 1;
static DOTS: [u8; DOT_WIDTH.div_ceil(2)] = {
    let mut data = [0; DOT_WIDTH.div_ceil(2)];
    let mut x = 0;
    while x < DOT_WIDTH {
        data[x / 2] = 0x10;
        x += 16;
    }
    data
};

pub(super) fn grid(p: &mut BoardPainter<'_, '_>, rows: Rows, field: Field, editing: bool) {
    static INK: [Table; 2] = {
        let mut tables = [[[0; 4]; 16]; 2];
        tables[0][1] = [172, 180, 204, 43];
        tables[1][1] = [172, 180, 204, 102];
        tables
    };
    let w = (field.width - 46).max(1) as usize;
    let texture = indexed(&DOTS, w.min(DOT_WIDTH), 1, &INK[usize::from(editing)]);
    for y in (10..field.height - 4).step_by(16) {
        if rows.contains(y, y + 1) {
            p.blit(&texture, Rect::new(23, y, w.min(DOT_WIDTH) as i32, 1));
        }
    }
}

static RAIL_COLOURS: Table = [
    [0; 4],
    [0, 4, 23, 160],
    [69, 101, 200, 56],
    [101, 145, 240, 135],
    [123, 164, 242, 214],
    [91, 134, 224, 255],
    [164, 201, 255, 255],
    [251, 254, 255, 255],
    [125, 173, 255, 255],
    [55, 90, 195, 255],
    [0; 4],
    [0; 4],
    [0; 4],
    [0; 4],
    [0; 4],
    [0; 4],
];

const fn put(data: &mut [u8], stride: usize, x: usize, y: usize, ink: u8) {
    data[y * stride + x / 2] |= if x & 1 == 0 { ink << 4 } else { ink };
}

const fn rail<const N: usize>(width: usize, height: usize, descending: bool) -> [u8; N] {
    // Distance along and across the rail in eighths of a pixel.
    let dx = width as i32 - 8;
    let dy = if descending {
        height as i32 - 10
    } else {
        10 - height as i32
    };
    let len = ((dx * dx + dy * dy) * 64).isqrt();
    let mut pixels = [0; N];
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let u = x as i32 * 8 + 4 - 32;
            let v = y as i32 * 8 + 4 - 32 + if descending { 0 } else { dy * 8 };
            let along = (u * dx + v * dy) * 8 / len;
            let across = (v * dx - u * dy) * 8 / len;
            let end = if along < len - along {
                along
            } else {
                len - along
            };
            let d = if end < 0 {
                (end * end + across * across).isqrt()
            } else {
                across.abs()
            };
            let ink = if d > 26 {
                if across > 0 && d < 41 && end >= -17 {
                    1
                } else {
                    0
                }
            } else if d > 23 {
                2
            } else if d > 20 {
                3
            } else if d > 18 {
                4
            } else if end < 10 {
                5
            } else if across < -14 {
                6
            } else if across < -3 {
                7
            } else if across < 10 {
                8
            } else {
                9
            };
            put(&mut pixels, width.div_ceil(2), x, y, ink);
            x += 1;
        }
        y += 1;
    }
    pixels
}

pub(super) fn rails(p: &mut BoardPainter<'_, '_>, rows: Rows, field: Field) {
    macro_rules! draw_rail {
        ($i:literal) => {{
            const R: (i64, i64, i64, i64) = RAILS[$i];
            const W: usize = (R.2 - R.0) as usize + 8;
            const H: usize = (R.3 - R.1).unsigned_abs() as usize + 10;
            const BYTES: usize = W.div_ceil(2) * H;
            static PIXELS: [u8; BYTES] = rail(W, H, R.3 > R.1);
            let (ax, ay, _, by) = field.rail($i);
            let y = ay.min(by) as i32 - ORIGIN_Y - 4;
            if rows.contains(y, y + H as i32) {
                let texture = indexed(&PIXELS, W, H, &RAIL_COLOURS);
                p.blit(&texture, Rect::new(ax as i32 - 4, y, W as i32, H as i32));
            }
        }};
    }
    draw_rail!(0);
    draw_rail!(1);
    draw_rail!(2);
    draw_rail!(3);
}

const fn shade(value: u32, amount: i32, alpha: u8) -> [u8; 4] {
    let mut out = [0, 0, 0, alpha];
    let mut i = 0;
    while i < 3 {
        let c = ((value >> (16 - i * 8)) & 255) as i32;
        let other = if amount > 0 { 255 } else { [3, 6, 41][i] };
        out[i] = (c + (other - c) * amount.abs() / 100) as u8;
        i += 1;
    }
    out
}

const fn cap_colours(value: u32) -> Table {
    [
        [0; 4],
        [0, 3, 20, 160],
        shade(value, 16, 72),
        shade(value, 24, 185),
        shade(value, -63, 255),
        shade(value, -38, 255),
        shade(value, -22, 255),
        shade(value, -9, 255),
        shade(value, 0, 255),
        shade(value, 5, 255),
        shade(value, 14, 255),
        shade(value, 23, 255),
        shade(value, 36, 255),
        shade(value, 57, 255),
        shade(value, 78, 255),
        [255, 255, 255, 255],
    ]
}

static CAP_COLOURS: [Table; PALETTE.len()] = {
    let mut out = [[[0; 4]; 16]; PALETTE.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = cap_colours(PALETTE[i]);
        i += 1;
    }
    out
};

const fn cap_pixel(x: i32, y: i32, r: i32) -> u8 {
    // A bright raised lip, shadow underneath, then the domed enamel face.
    // x/y sample pixel centres in half pixels. Edge distance is in eighths.
    let edge = r * 8 - ((x * x + y * y) * 16).isqrt();
    let u = x * 50 / r;
    let v = y * 50 / r;
    let sun = -v - u / 2;
    if edge < -3 {
        return if x * x + (y - 5) * (y - 5) < r * r * 4 {
            1
        } else {
            0
        };
    }
    if edge < 0 {
        return 2;
    }
    if edge < 3 {
        return 3;
    }
    if edge < 10 {
        return if sun > 75 {
            14
        } else if sun > 0 {
            11
        } else {
            7
        };
    }
    if edge < 20 {
        return if sun > 70 { 7 } else { 4 };
    }
    if edge < 26 {
        return if sun > 68 {
            13
        } else if sun > 15 {
            11
        } else if sun < -55 {
            8
        } else {
            6
        };
    }
    let d = (u + 31) * (u + 31) + (v + 43) * (v + 43);
    if d < 90 {
        15
    } else if d < 175 {
        13
    } else if (u + 4) * (u + 4) + (v + 52) * (v + 52) < 16 {
        14
    } else if (u + 12) * (u + 12) + (v + 55) * (v + 55) * 4 < 1990 {
        if v < -55 { 12 } else { 11 }
    } else if u * u + (v + 5) * (v + 5) < 3100 && v > 37 {
        9
    } else if d < 1450 {
        10
    } else if d < 4300 {
        9
    } else if d < 7400 {
        8
    } else if d < 10400 {
        7
    } else if d < 13900 {
        6
    } else {
        5
    }
}

// Integer sizes from the editor plus the expanded sizes during a hit.
const MIN: usize = 13;
const MAX: usize = 25;
const fn cap_offset(radius: usize) -> usize {
    let mut size = 0;
    let mut r = MIN;
    while r < radius {
        size += (r + 1) * (2 * r + 5);
        r += 1;
    }
    size
}
static CAPS: [u8; cap_offset(MAX + 1)] = {
    let mut packed = [0; cap_offset(MAX + 1)];
    let mut r = MIN;
    while r <= MAX {
        let mut y = 0;
        let start = cap_offset(r);
        while y < 2 * r + 5 {
            let mut x = 0;
            while x < 2 * r + 2 {
                let u = x as i32 * 2 - 2 * r as i32 - 1;
                let v = y as i32 * 2 - 2 * r as i32 - 1;
                let i = start + y * (r + 1) + x / 2;
                packed[i] |= cap_pixel(u, v, r as i32) << if x & 1 == 0 { 4 } else { 0 };
                x += 1;
            }
            y += 1;
        }
        r += 1;
    }
    packed
};

pub(super) fn pad(p: &mut BoardPainter<'_, '_>, center: Point, radius: Fixed, face: u32) {
    let r = (radius.round().to_int() as usize).clamp(MIN, MAX);
    let slot = PALETTE
        .iter()
        .position(|&v| v == face)
        .expect("pad palette");
    let w = 2 * r + 2;
    let h = 2 * r + 5;
    let texture = indexed(
        &CAPS[cap_offset(r)..cap_offset(r + 1)],
        w,
        h,
        &CAP_COLOURS[slot],
    );
    let offset = radius + Fixed::ONE;
    p.blit(
        &texture,
        Rect::new(
            center.x - offset,
            center.y - offset,
            offset * 2,
            offset * 2 + Fixed::from_int(3),
        ),
    );
}

// A tiny RGBA sprite keeps the moving highlight smooth between pixels.
static BALLS: [[[[u8; 4]; 16]; 16]; MARBLE_COLORS.len()] = {
    let mut out = [[[[0; 4]; 16]; 16]; MARBLE_COLORS.len()];
    let mut i = 0;
    while i < MARBLE_COLORS.len() {
        let c = MARBLE_COLORS[i];
        let mut y = 0;
        while y < 16 {
            let mut x = 0;
            while x < 16 {
                let u = x as i32 * 2 - 15;
                let v = y as i32 * 2 - 15;
                let d = u * u + v * v;
                let g = (u + 3) * (u + 3) + (v + 3) * (v + 3);
                out[i][y][x] = if d >= 256 {
                    [0; 4]
                } else if d > 75 {
                    shade(c, 0, ((256 - d) / 4) as u8)
                } else if d > 56 {
                    shade(c, 33, ((90 - d) * 7) as u8)
                } else if g < 7 {
                    [255, 255, 255, 255]
                } else if g < 22 {
                    shade(c, 70, 255)
                } else if g > 82 {
                    shade(c, -25, 255)
                } else {
                    shade(c, 0, 255)
                };
                x += 1;
            }
            y += 1;
        }
        i += 1;
    }
    out
};

pub(super) fn marble(p: &mut BoardPainter<'_, '_>, center: Point, colour: u32) {
    let i = MARBLE_COLORS
        .iter()
        .position(|&c| c == colour)
        .expect("marble palette");
    let texture = Texture::from_static(
        BALLS[i].as_flattened().as_flattened(),
        16,
        16,
        crate::render::texture::ColorFormat::RGBA8888,
    )
    .expect("marble sprite");
    p.blit(
        &texture,
        Rect::new(
            center.x - Fixed::from_int(8),
            center.y - Fixed::from_int(8),
            16,
            16,
        ),
    );
}
