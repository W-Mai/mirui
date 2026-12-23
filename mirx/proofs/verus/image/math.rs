use vstd::arithmetic::div_mod::lemma_mod_multiples_basic;
use vstd::prelude::*;

verus! {

pub open spec fn spec_region_intersects(
    ax: u32,
    ay: u32,
    aw: u32,
    ah: u32,
    bx: u32,
    by: u32,
    bw: u32,
    bh: u32,
) -> bool {
    aw > 0 && ah > 0 && bw > 0 && bh > 0
        && ax < bx + bw && bx < ax + aw
        && ay < by + bh && by < ay + ah
}

pub proof fn lemma_small_mul_u32(w: u32, b: u32)
    requires
        w < 8u32 && b < 8u32,
    ensures
        (w as int) * (b as int) < 64int,
{
    assert((w as int) * (b as int) < 64int) by (nonlinear_arith)
        requires
            0 <= (w as int),
            (w as int) < 8,
            0 <= (b as int),
            (b as int) < 8,
    ;
}

pub proof fn lemma_row_tail_used_eq(width: u32, bpe: u8, used: u32)
    requires
        used as int == (((width as int) % 8) * ((bpe as int) % 8)) % 8,
    ensures
        used as int == ((width as int) * (bpe as int)) % 8,
        used < 8u32,
{
    let wq = (width as int) / 8;
    let wr = (width as int) % 8;
    let bq = (bpe as int) / 8;
    let br = (bpe as int) % 8;
    assert(
        (width as int) * (bpe as int) == 8 * (8 * wq * bq + wq * br + wr * bq) + wr * br
    ) by (nonlinear_arith)
        requires
            width as int == 8 * wq + wr,
            bpe as int == 8 * bq + br,
    ;
    assert(((width as int) * (bpe as int)) % 8 == (wr * br) % 8) by (nonlinear_arith)
        requires
            (width as int) * (bpe as int) == 8 * (8 * wq * bq + wq * br + wr * bq) + wr * br,
    ;
}

pub proof fn lemma_div_ceil_no_overflow(value: u32, multiple: u32)
    requires
        multiple > 0,
    ensures
        (value / multiple) as int + (if value % multiple != 0 { 1int } else { 0int })
            <= u32::MAX as int,
{
    if multiple == 1 {
        assert(value % 1u32 == 0u32);
    } else {
        assert((value / multiple) <= value / 2u32) by (nonlinear_arith)
            requires multiple >= 2u32,
        ;
    }
}

pub proof fn lemma_round_up_u32(value: u32, multiple: u32, blocks: u32)
    requires
        multiple > 0,
        blocks == value / multiple + if value % multiple != 0 { 1u32 } else { 0u32 },
    ensures
        blocks as int == ((value as int) + (multiple as int) - 1) / (multiple as int),
        (blocks as int) * (multiple as int) >= value as int,
        ((blocks as int) * (multiple as int)) % (multiple as int) == 0,
        (blocks as int) * (multiple as int) - (value as int) < multiple as int,
        ((value as int) % (multiple as int) == 0
            ==> (blocks as int) * (multiple as int) == value as int),
{
    let m = multiple as int;
    let v = value as int;
    let b = blocks as int;
    assert(b == (v + m - 1) / m) by (nonlinear_arith)
        requires
            m > 0,
            v >= 0,
            b == v / m + if v % m != 0 { 1int } else { 0int },
    ;
    assert(b * m >= v && b * m - v < m) by (nonlinear_arith)
        requires
            m > 0,
            v >= 0,
            b == (v + m - 1) / m,
    ;
    lemma_mod_multiples_basic(b, m);
    if v % m == 0 {
        let q = v / m;
        assert(v == q * m && b == q && b * m == v) by (nonlinear_arith)
            requires
                m > 0,
                v >= 0,
                v % m == 0,
                q == v / m,
                b == (v + m - 1) / m,
        ;
    }
}

pub proof fn lemma_tile_cell_in_bounds(
    width: u32,
    height: u32,
    tile_width: u32,
    tile_height: u32,
    columns: u32,
    rows: u32,
    index: u32,
    col: u32,
    row: u32,
)
    requires
        tile_width > 0 && tile_height > 0,
        columns as int == ((width as int) + (tile_width as int) - 1) / (tile_width as int),
        rows as int == ((height as int) + (tile_height as int) - 1) / (tile_height as int),
        columns > 0 && rows > 0,
        (columns as int) * (rows as int) <= u32::MAX as int,
        index < columns * rows,
        col == index % columns,
        row == index / columns,
    ensures
        col < columns && row < rows,
        (col as int) * (tile_width as int) < width as int,
        (row as int) * (tile_height as int) < height as int,
{
    assert(col < columns && row < rows) by (nonlinear_arith)
        requires
            columns > 0 && rows > 0,
            (index as int) < (columns as int) * (rows as int),
            col as int == (index as int) % (columns as int),
            row as int == (index as int) / (columns as int),
    ;
    assert((col as int) * (tile_width as int) < width as int) by (nonlinear_arith)
        requires
            tile_width > 0,
            columns as int == ((width as int) + (tile_width as int) - 1) / (tile_width as int),
            0 <= (col as int) < (columns as int),
    ;
    assert((row as int) * (tile_height as int) < height as int) by (nonlinear_arith)
        requires
            tile_height > 0,
            rows as int == ((height as int) + (tile_height as int) - 1) / (tile_height as int),
            0 <= (row as int) < (rows as int),
    ;
}

/// Every pair of distinct tiles in a `TileGrid` has disjoint interiors,
/// and every pixel `(px, py)` in `[0..width) x [0..height)` belongs to a unique tile.
pub proof fn lemma_tile_grid_partition(
    width: u32,
    height: u32,
    tile_width: u32,
    tile_height: u32,
    columns: u32,
    rows: u32,
    px: u32,
    py: u32,
    i: u32,
    j: u32,
)
    requires
        tile_width > 0 && tile_height > 0,
        columns as int == ((width as int) + (tile_width as int) - 1) / (tile_width as int),
        rows as int == ((height as int) + (tile_height as int) - 1) / (tile_height as int),
        columns > 0 && rows > 0,
        (columns as int) * (rows as int) <= u32::MAX as int,
        px < width && py < height,
        i < columns * rows && j < columns * rows,
    ensures
        // Unique owner tile index covers (px, py)
        ({
            let col = (px / tile_width) as int;
            let row = (py / tile_height) as int;
            let owner = row * (columns as int) + col;
            0 <= owner < (columns as int) * (rows as int)
                && col * (tile_width as int) <= px as int
                && (px as int) < col * (tile_width as int) + (tile_width as int)
                && row * (tile_height as int) <= py as int
                && (py as int) < row * (tile_height as int) + (tile_height as int)
        }),
        // Distinct tiles have disjoint x or y spans
        (i != j ==> {
            let ci = (i % columns) as int;
            let ri = (i / columns) as int;
            let cj = (j % columns) as int;
            let rj = (j / columns) as int;
            ci * (tile_width as int) + (tile_width as int) <= cj * (tile_width as int)
                || cj * (tile_width as int) + (tile_width as int) <= ci * (tile_width as int)
                || ri * (tile_height as int) + (tile_height as int) <= rj * (tile_height as int)
                || rj * (tile_height as int) + (tile_height as int) <= ri * (tile_height as int)
        }),
{
    let col = (px / tile_width) as int;
    let row = (py / tile_height) as int;
    assert(0 <= col < columns as int && 0 <= row < rows as int) by (nonlinear_arith)
        requires
            tile_width > 0 && tile_height > 0,
            px < width && py < height,
            columns as int == ((width as int) + (tile_width as int) - 1) / (tile_width as int),
            rows as int == ((height as int) + (tile_height as int) - 1) / (tile_height as int),
            col == (px as int) / (tile_width as int),
            row == (py as int) / (tile_height as int),
    ;
    assert(0 <= row * (columns as int) + col < (columns as int) * (rows as int)) by (nonlinear_arith)
        requires
            0 <= col < columns as int,
            0 <= row < rows as int,
    ;
    assert(
        col * (tile_width as int) <= px as int
            && (px as int) < col * (tile_width as int) + (tile_width as int)
            && row * (tile_height as int) <= py as int
            && (py as int) < row * (tile_height as int) + (tile_height as int)
    ) by (nonlinear_arith)
        requires
            tile_width > 0 && tile_height > 0,
            col == (px as int) / (tile_width as int),
            row == (py as int) / (tile_height as int),
    ;
    if i != j {
        let ci = (i % columns) as int;
        let ri = (i / columns) as int;
        let cj = (j % columns) as int;
        let rj = (j / columns) as int;
        assert(ci != cj || ri != rj) by (nonlinear_arith)
            requires
                columns > 0,
                i != j,
                ci == (i as int) % (columns as int),
                ri == (i as int) / (columns as int),
                cj == (j as int) % (columns as int),
                rj == (j as int) / (columns as int),
        ;
        if ci < cj {
            assert(ci * (tile_width as int) + (tile_width as int) <= cj * (tile_width as int))
                by (nonlinear_arith)
                requires tile_width > 0, ci + 1 <= cj;
        } else if cj < ci {
            assert(cj * (tile_width as int) + (tile_width as int) <= ci * (tile_width as int))
                by (nonlinear_arith)
                requires tile_width > 0, cj + 1 <= ci;
        } else if ri < rj {
            assert(ri * (tile_height as int) + (tile_height as int) <= rj * (tile_height as int))
                by (nonlinear_arith)
                requires tile_height > 0, ri + 1 <= rj;
        } else {
            assert(rj * (tile_height as int) + (tile_height as int) <= ri * (tile_height as int))
                by (nonlinear_arith)
                requires tile_height > 0, rj + 1 <= ri;
        }
    }
}

} // verus!
