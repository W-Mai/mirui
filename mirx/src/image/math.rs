#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            bits_per_element == 1 || bits_per_element == 2 || bits_per_element == 4
                || bits_per_element == 8 || bits_per_element == 16 || bits_per_element == 24
                || bits_per_element == 32 || bits_per_element == 64,
        ensures
            ({
                let used = ((width as int) * (bits_per_element as int)) % 8;
                if used == 0 {
                    ret == 0xffu8
                } else {
                    ret == (0xffu8 << ((8 - used) as u8))
                }
            }),
))]
#[inline(always)]
pub(crate) const fn row_tail_mask(width: u32, bits_per_element: u8) -> u8 {
    let w = width % 8;
    let b = (bits_per_element as u32) % 8;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_small_mul_u32(w, b);
    }
    let used = (w * b) % 8;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_row_tail_used_eq(width, bits_per_element, used);
    }
    if used == 0 { 0xff } else { 0xff << (8 - used) }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(r) => {
                    multiple != 0
                        && r >= value
                        && (r as int) % (multiple as int) == 0
                        && (r as int) - (value as int) < (multiple as int)
                        && ((value as int) % (multiple as int) == 0 ==> r == value)
                },
                None => {
                    multiple == 0
                        || (((value as int) + (multiple as int) - 1) / (multiple as int))
                            * (multiple as int) > u32::MAX as int
                },
            },
))]
#[inline(always)]
pub(crate) const fn round_up_u32(value: u32, multiple: u32) -> Option<u32> {
    if multiple == 0 {
        return None;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_div_ceil_no_overflow(value, multiple);
    }
    let blocks = value / multiple + if value % multiple != 0 { 1 } else { 0 };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_round_up_u32(value, multiple, blocks);
    }
    blocks.checked_mul(multiple)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            ax as int + aw as int <= u32::MAX as int,
            ay as int + ah as int <= u32::MAX as int,
            bx as int + bw as int <= u32::MAX as int,
            by as int + bh as int <= u32::MAX as int,
        ensures
            ret <==> (
                aw > 0 && ah > 0 && bw > 0 && bh > 0
                    && ax < bx + bw && bx < ax + aw
                    && ay < by + bh && by < ay + ah
            ),
))]
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) const fn region_intersects(
    ax: u32,
    ay: u32,
    aw: u32,
    ah: u32,
    bx: u32,
    by: u32,
    bw: u32,
    bh: u32,
) -> bool {
    aw != 0
        && ah != 0
        && bw != 0
        && bh != 0
        && ax < bx + bw
        && bx < ax + aw
        && ay < by + bh
        && by < ay + ah
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            ax as int + aw as int <= u32::MAX as int,
            ay as int + ah as int <= u32::MAX as int,
            bx as int + bw as int <= u32::MAX as int,
            by as int + bh as int <= u32::MAX as int,
        ensures
            match ret {
                Some((rx, ry, rw, rh)) => {
                    verus_proofs::spec_region_intersects(ax, ay, aw, ah, bx, by, bw, bh)
                        && rw > 0 && rh > 0
                        && rx as int + rw as int <= u32::MAX as int
                        && ry as int + rh as int <= u32::MAX as int
                        && rx >= ax && rx >= bx
                        && ry >= ay && ry >= by
                        && rx + rw <= ax + aw && rx + rw <= bx + bw
                        && ry + rh <= ay + ah && ry + rh <= by + bh
                        && (rx == ax || rx == bx)
                        && (ry == ay || ry == by)
                        && (rx + rw == ax + aw || rx + rw == bx + bw)
                        && (ry + rh == ay + ah || ry + rh == by + bh)
                },
                None => !verus_proofs::spec_region_intersects(ax, ay, aw, ah, bx, by, bw, bh),
            },
))]
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) const fn region_intersection(
    ax: u32,
    ay: u32,
    aw: u32,
    ah: u32,
    bx: u32,
    by: u32,
    bw: u32,
    bh: u32,
) -> Option<(u32, u32, u32, u32)> {
    if !region_intersects(ax, ay, aw, ah, bx, by, bw, bh) {
        return None;
    }
    let x = if ax >= bx { ax } else { bx };
    let y = if ay >= by { ay } else { by };
    let ar = ax + aw;
    let br = bx + bw;
    let ab = ay + ah;
    let bb = by + bh;
    let right = if ar <= br { ar } else { br };
    let bottom = if ab <= bb { ab } else { bb };
    Some((x, y, right - x, bottom - y))
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            tile_width > 0 && tile_height > 0,
            columns as int == ((width as int) + (tile_width as int) - 1) / (tile_width as int),
            rows as int == ((height as int) + (tile_height as int) - 1) / (tile_height as int),
            columns > 0 && rows > 0,
            (columns as int) * (rows as int) <= u32::MAX as int,
            index < columns * rows,
        ensures
            ({
                let (x, y, w, h) = ret;
                let col = (index % columns) as int;
                let row = (index / columns) as int;
                x as int == col * (tile_width as int)
                    && y as int == row * (tile_height as int)
                    && w > 0 && h > 0
                    && w <= tile_width && h <= tile_height
                    && (x as int) + (w as int) <= width as int
                    && (y as int) + (h as int) <= height as int
                    && (x as int) + (w as int) == (if col * (tile_width as int) + (tile_width as int) <= width as int {
                        col * (tile_width as int) + (tile_width as int)
                    } else {
                        width as int
                    })
                    && (y as int) + (h as int) == (if row * (tile_height as int) + (tile_height as int) <= height as int {
                        row * (tile_height as int) + (tile_height as int)
                    } else {
                        height as int
                    })
            }),
))]
#[inline(always)]
#[allow(unused_variables)]
pub(crate) const fn tile_grid_cell(
    width: u32,
    height: u32,
    tile_width: u32,
    tile_height: u32,
    columns: u32,
    rows: u32,
    index: u32,
) -> (u32, u32, u32, u32) {
    let col = index % columns;
    let row = index / columns;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_tile_cell_in_bounds(
            width, height, tile_width, tile_height, columns, rows, index, col, row,
        );
    }
    let x = col * tile_width;
    let y = row * tile_height;
    let rem_w = width - x;
    let rem_h = height - y;
    let w = if tile_width <= rem_w {
        tile_width
    } else {
        rem_w
    };
    let h = if tile_height <= rem_h {
        tile_height
    } else {
        rem_h
    };
    (x, y, w, h)
}

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/image/math.rs"]
mod verus_proofs;
