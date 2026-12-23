use crate::types::Rect;

/// Compare two framebuffers and return the minimal bounding rect of changed pixels.
/// Returns None if no change or if dimensions/buffers are insufficient.
pub fn dirty_rect(prev: &[u8], curr: &[u8], width: u16, height: u16) -> Option<Rect> {
    if width == 0 || height == 0 {
        return None;
    }
    let stride = width as usize * 4;
    let needed = (height as usize).checked_mul(stride)?;
    if prev.len() < needed || curr.len() < needed {
        return None;
    }
    let mut min_x = width as i32;
    let mut min_y = height as i32;
    let mut max_x: i32 = -1;
    let mut max_y: i32 = -1;

    for y in 0..height as usize {
        let row_offset = y * stride;
        let prev_row = &prev[row_offset..row_offset + stride];
        let curr_row = &curr[row_offset..row_offset + stride];
        if prev_row != curr_row {
            if (y as i32) < min_y {
                min_y = y as i32;
            }
            if (y as i32) > max_y {
                max_y = y as i32;
            }
            // Find x bounds in this row
            for x in 0..width as usize {
                let px = x * 4;
                if prev_row[px..px + 4] != curr_row[px..px + 4] {
                    if (x as i32) < min_x {
                        min_x = x as i32;
                    }
                    if (x as i32) > max_x {
                        max_x = x as i32;
                    }
                }
            }
        }
    }

    if max_x < 0 {
        None
    } else {
        Some(Rect::new(
            min_x,
            min_y,
            max_x - min_x + 1,
            max_y - min_y + 1,
        ))
    }
}

/// Extract a sub-region from an RGBA framebuffer into a contiguous buffer.
/// Empty, negative, or out-of-bounds regions leave `out` untouched.
pub fn extract_region(buf: &[u8], width: u16, rect: &Rect, out: &mut [u8]) {
    let stride = width as usize * 4;
    let (x0, y0, x1, y1) = rect.pixel_bounds();
    if x1 <= x0 || y1 <= y0 || x0 < 0 || y0 < 0 || x1 > i32::from(width) {
        return;
    }
    let rw = (x1 - x0) as usize * 4;
    let rh = (y1 - y0) as usize;
    let Some(dst_len) = rh.checked_mul(rw) else {
        return;
    };
    let Some(src_end) = (y0 as usize + rh - 1)
        .checked_mul(stride)
        .and_then(|o| o.checked_add(x0 as usize * 4 + rw))
    else {
        return;
    };
    if dst_len > out.len() || src_end > buf.len() {
        return;
    }
    for row in 0..rh {
        let src = (y0 as usize + row) * stride + x0 as usize * 4;
        let dst = row * rw;
        out[dst..dst + rw].copy_from_slice(&buf[src..src + rw]);
    }
}

#[cfg(kani)]
#[path = "../../proofs/kani/render/partial.rs"]
mod kani_proofs;
