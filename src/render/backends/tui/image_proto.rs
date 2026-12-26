//! Terminal inline image protocol encoders (Kitty Graphics Protocol & DEC Sixel)
//! with strictly bounded payloads and zero-dependency `no_std + alloc` encoding.
//!
//! Used by [`super::TuiRenderer`] when [`crate::surface::tui::TuiGraphics::Kitty`] or
//! [`crate::surface::tui::TuiGraphics::Sixel`] is active and supported by the host terminal (for
//! both direct `Blit`/`Image` passthrough and batched high-resolution vector canvases), falling
//! back automatically to [`crate::surface::tui::TuiGraphics::HalfBlock`] on unsupported terminals
//! or when the inline image budget is exceeded.

use alloc::vec::Vec;
use core::fmt::Write as _;

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const KITTY_CHUNK_RAW_BYTES: usize = 3072; // -> 4096 base64 chars per APC chunk.

/// Kitty Graphics Protocol APC sequence deleting all active images quietly (`q=2`).
pub(crate) const KITTY_DELETE_ALL: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

/// Append a 1-based cursor move (`CSI row;col H`).
fn write_move(out: &mut Vec<u8>, col: u16, row: u16) {
    let mut tmp = [0u8; 24];
    let n = {
        let mut w = StackBuf {
            buf: &mut tmp,
            len: 0,
        };
        let _ = write!(w, "\x1b[{};{}H", u32::from(row) + 1, u32::from(col) + 1);
        w.len
    };
    out.extend_from_slice(&tmp[..n]);
}

struct StackBuf<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl core::fmt::Write for StackBuf<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.len);
        let n = bytes.len().min(avail);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        Ok(())
    }
}

pub(crate) fn push_base64(out: &mut Vec<u8>, input: &[u8]) {
    out.reserve(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        let enc = [
            BASE64_TABLE[((n >> 18) & 63) as usize],
            BASE64_TABLE[((n >> 12) & 63) as usize],
            BASE64_TABLE[((n >> 6) & 63) as usize],
            BASE64_TABLE[(n & 63) as usize],
        ];
        out.extend_from_slice(&enc);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = u32::from(rem[0]) << 16;
            out.extend_from_slice(&[
                BASE64_TABLE[((n >> 18) & 63) as usize],
                BASE64_TABLE[((n >> 12) & 63) as usize],
                b'=',
                b'=',
            ]);
        }
        2 => {
            let n = (u32::from(rem[0]) << 16) | (u32::from(rem[1]) << 8);
            out.extend_from_slice(&[
                BASE64_TABLE[((n >> 18) & 63) as usize],
                BASE64_TABLE[((n >> 12) & 63) as usize],
                BASE64_TABLE[((n >> 6) & 63) as usize],
                b'=',
            ]);
        }
        _ => {}
    }
}

/// Encode an RGBA8888 pixel buffer using the Kitty Graphics Protocol (APC `\x1b_G...\x1b\\`),
/// chunked into <= 4096-byte base64 packets and placed at `(col, row)` spanning `(cols, rows)`.
///
/// Uses `q=2` (suppress terminal responses so stdout stays strictly write-only and non-blocking),
/// `C=1` (do not move the cursor after displaying the image), and `z=-1` (layer above explicit
/// cell backgrounds so card fills never hide the image, yet below foreground text so overlaid
/// cell labels remain legible).
#[allow(clippy::too_many_arguments)]
pub fn encode_kitty_rgba(
    out: &mut Vec<u8>,
    col: u16,
    row: u16,
    cols: u16,
    rows: u16,
    width: u16,
    height: u16,
    rgba: &[u8],
) {
    let Some(expected) = usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|n| n.checked_mul(4))
    else {
        return;
    };
    if expected == 0 || rgba.len() < expected || cols == 0 || rows == 0 {
        return;
    }
    let data = &rgba[..expected];
    let total_chunks = data.len().div_ceil(KITTY_CHUNK_RAW_BYTES);
    out.reserve(data.len().div_ceil(3) * 4 + total_chunks * 24 + 96);
    write_move(out, col, row);

    for (idx, chunk) in data.chunks(KITTY_CHUNK_RAW_BYTES).enumerate() {
        let more = u8::from(idx + 1 < total_chunks);
        if idx == 0 {
            let mut hdr = [0u8; 96];
            let n = {
                let mut w = StackBuf {
                    buf: &mut hdr,
                    len: 0,
                };
                let _ = write!(
                    w,
                    "\x1b_Ga=T,f=32,s={width},v={height},c={cols},r={rows},C=1,q=2,z=-1,m={more};"
                );
                w.len
            };
            out.extend_from_slice(&hdr[..n]);
        } else {
            let mut hdr = [0u8; 16];
            let n = {
                let mut w = StackBuf {
                    buf: &mut hdr,
                    len: 0,
                };
                let _ = write!(w, "\x1b_Gm={more};");
                w.len
            };
            out.extend_from_slice(&hdr[..n]);
        }
        push_base64(out, chunk);
        out.extend_from_slice(b"\x1b\\");
    }
}

/// Encode an RGBA8888 pixel buffer using DEC Sixel (`\x1bPq...\x1b\\`) with a compact
/// 6×6×6 RGB color cube (216 colors), skipping transparent pixels (`alpha < 128`).
pub fn encode_sixel_rgba(
    out: &mut Vec<u8>,
    col: u16,
    row: u16,
    width: u16,
    height: u16,
    rgba: &[u8],
) {
    let mut scratch = Vec::new();
    encode_sixel_rgba_with_scratch(out, col, row, width, height, rgba, &mut scratch);
}

/// Zero-steady-state-allocation variant of [`encode_sixel_rgba`] reusing caller-owned
/// `band_scratch` whenever `width > 256`.
pub(crate) fn encode_sixel_rgba_with_scratch(
    out: &mut Vec<u8>,
    col: u16,
    row: u16,
    width: u16,
    height: u16,
    rgba: &[u8],
    band_scratch: &mut Vec<u8>,
) {
    let w = usize::from(width);
    let h = usize::from(height);
    let Some(expected) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
        return;
    };
    if expected == 0 || rgba.len() < expected {
        return;
    }
    write_move(out, col, row);
    // Start Sixel DCS (`P0;1;0q` -> transparent background, 1:1 pixel aspect).
    let mut hdr = [0u8; 40];
    let n = {
        let mut sb = StackBuf {
            buf: &mut hdr,
            len: 0,
        };
        let _ = write!(sb, "\x1bP0;1;0q\"1;1;{width};{height}");
        sb.len
    };
    out.extend_from_slice(&hdr[..n]);

    // Track which 6x6x6 cube colors (0..216) are actually used so only needed registers are emitted.
    let mut defined = [false; 216];
    let quantize = |r: u8, g: u8, b: u8| -> u8 {
        let rq = ((u16::from(r) * 5 + 127) / 255) as u8;
        let gq = ((u16::from(g) * 5 + 127) / 255) as u8;
        let bq = ((u16::from(b) * 5 + 127) / 255) as u8;
        rq * 36 + gq * 6 + bq
    };

    const TRANSPARENT_SENTINEL: u8 = 0xFF;
    const STACK_BAND_PIXELS: usize = 6 * 128;
    const RETAINED_BAND_CAP: usize = 6 * 1024;
    let mut stack_q = [TRANSPARENT_SENTINEL; STACK_BAND_PIXELS];
    let needed_band_pixels = w.saturating_mul(h.min(6));
    if needed_band_pixels > STACK_BAND_PIXELS && band_scratch.len() < needed_band_pixels {
        band_scratch.resize(needed_band_pixels, TRANSPARENT_SENTINEL);
    }

    let mut band_y = 0usize;
    let mut used_in_band = [false; 216];
    let mut band_colors = [0u8; 216];

    while band_y < h {
        used_in_band.fill(false);
        let mut band_color_count = 0usize;
        let band_h = (h - band_y).min(6);
        let band_q: &mut [u8] = if needed_band_pixels <= STACK_BAND_PIXELS {
            &mut stack_q[..band_h * w]
        } else {
            &mut band_scratch[..band_h * w]
        };

        for dy in 0..band_h {
            let row_off = (band_y + dy) * w * 4;
            let q_off = dy * w;
            for x in 0..w {
                let p = row_off + x * 4;
                if rgba[p + 3] < 128 {
                    band_q[q_off + x] = TRANSPARENT_SENTINEL;
                    continue;
                }
                let ci = quantize(rgba[p], rgba[p + 1], rgba[p + 2]);
                band_q[q_off + x] = ci;
                let idx = usize::from(ci);
                if !defined[idx] {
                    defined[idx] = true;
                    let rq = u16::from(ci / 36) * 20;
                    let gq = u16::from((ci / 6) % 6) * 20;
                    let bq = u16::from(ci % 6) * 20;
                    let mut reg = [0u8; 32];
                    let n = {
                        let mut rw = StackBuf {
                            buf: &mut reg,
                            len: 0,
                        };
                        let _ = write!(rw, "#{ci};2;{rq};{gq};{bq}");
                        rw.len
                    };
                    out.extend_from_slice(&reg[..n]);
                }
                if !used_in_band[idx] {
                    used_in_band[idx] = true;
                    band_colors[band_color_count] = ci;
                    band_color_count += 1;
                }
            }
        }

        for (c_pos, &ci) in band_colors[..band_color_count].iter().enumerate() {
            if c_pos > 0 {
                out.push(b'$'); // carriage return to start of same 6-row band
            }
            let mut sel = [0u8; 8];
            let n = {
                let mut sw = StackBuf {
                    buf: &mut sel,
                    len: 0,
                };
                let _ = write!(sw, "#{ci}");
                sw.len
            };
            out.extend_from_slice(&sel[..n]);

            let mut run_ch: Option<u8> = None;
            let mut run_len = 0usize;
            let flush_run = |out: &mut Vec<u8>, ch: u8, count: usize| {
                if count >= 4 {
                    let mut rle = [0u8; 16];
                    let n = {
                        let mut rw = StackBuf {
                            buf: &mut rle,
                            len: 0,
                        };
                        let _ = write!(rw, "!{count}");
                        rw.len
                    };
                    out.extend_from_slice(&rle[..n]);
                    out.push(ch);
                } else {
                    for _ in 0..count {
                        out.push(ch);
                    }
                }
            };

            for x in 0..w {
                let mut bits = 0u8;
                for dy in 0..band_h {
                    if band_q[dy * w + x] == ci {
                        bits |= 1u8 << dy;
                    }
                }
                let sixel_ch = b'?' + bits;
                if run_ch == Some(sixel_ch) {
                    run_len += 1;
                } else {
                    if let Some(prev) = run_ch {
                        flush_run(out, prev, run_len);
                    }
                    run_ch = Some(sixel_ch);
                    run_len = 1;
                }
            }
            if let Some(prev) = run_ch {
                flush_run(out, prev, run_len);
            }
        }

        band_y += 6;
        if band_y < h {
            out.push(b'-'); // graphics newline (advance 6 pixel rows)
        }
    }

    // String Terminator (ST).
    out.extend_from_slice(b"\x1b\\");
    if band_scratch.capacity() > RETAINED_BAND_CAP {
        band_scratch.clear();
        band_scratch.shrink_to(RETAINED_BAND_CAP);
    }
}
