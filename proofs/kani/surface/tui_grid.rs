use core::mem::ManuallyDrop;

use super::{CellClip, Color, DoubleCellGrid, GlyphStyle, InternalCell, WidthStability};

fn pick_inline_cluster(tag: u8) -> (&'static str, u8) {
    match tag % 6 {
        0 => (" ", 1),  // blank (0x00)
        1 => ("a", 1),  // 1-byte inline ASCII
        2 => ("é", 1),  // 2-byte inline UTF-8
        3 => ("─", 1),  // 3-byte inline box-drawing
        4 => ("中", 2), // 3-byte inline wide CJK
        _ => ("🚀", 2), // 4-byte inline wide emoji
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_double_cell_grid_inline_utf8_packing_roundtrip() {
    assert_eq!(core::mem::size_of::<InternalCell>(), 20);

    let cols: u16 = 3;
    let rows: u16 = 1;
    let mut grid = ManuallyDrop::new(DoubleCellGrid::new(cols, rows));
    let clip = CellClip::full(cols, rows);
    let fg = Color::rgb(220, 230, 240);

    // Write any of the 6 inline UTF-8 classes (blank, 1B, 2B, 3B, 3B wide, 4B wide) at any
    // in-bounds or out-of-bounds `(col, row)`.
    let col: u16 = kani::any();
    let row: u16 = kani::any();
    kani::assume(col <= cols && row <= rows);
    let tag: u8 = kani::any();
    kani::assume(tag < 6);
    let (cluster, width) = pick_inline_cluster(tag);

    grid.write_cluster(
        col,
        row,
        clip,
        cluster,
        width,
        WidthStability::Stable,
        fg,
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );

    assert!(grid.verify_invariants().is_ok());

    let fits = row < rows && col < cols && (width == 1 || col + 1 < cols);
    if fits {
        let cell = grid.cell_back(col, row).expect("in-bounds cell_back");
        let sym = grid.symbol_back(col, row).expect("in-bounds symbol_back");
        assert!(cell.arena_index().is_none());
        assert_eq!(sym, cluster);
        if width == 2 {
            assert_eq!(cell.width(), 2);
            let cont = grid.cell_back(col + 1, row).expect("continuation cell");
            assert!(cont.is_continuation());
            assert_eq!(grid.symbol_back(col + 1, row), Some(""));
        }
    }

    // Out-of-bounds queries safely return `None`.
    assert!(grid.cell_back(cols, 0).is_none());
    assert!(grid.symbol_back(0, rows).is_none());
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_double_cell_grid_wide_continuation_healing_invariants() {
    let cols: u16 = 3;
    let rows: u16 = 1;
    let mut grid = ManuallyDrop::new(DoubleCellGrid::new(cols, rows));
    let clip = CellClip::full(cols, rows);
    let fg = Color::rgb(220, 230, 240);

    // Place a 2-column wide glyph ("中") at any column (including rightmost col rejection).
    let c0: u16 = kani::any();
    kani::assume(c0 <= cols);
    grid.write_cluster(
        c0,
        0,
        clip,
        "中",
        2,
        WidthStability::Stable,
        fg,
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );

    // Overwrite at any column with either narrow ("x") or wide ("中") to exercise Lead/Continuation healing.
    let c1: u16 = kani::any();
    kani::assume(c1 <= cols);
    let (cluster1, width1) = if kani::any() { ("x", 1) } else { ("中", 2) };
    grid.write_cluster(
        c1,
        0,
        clip,
        cluster1,
        width1,
        WidthStability::Stable,
        fg,
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );

    assert!(grid.verify_invariants().is_ok());

    // Universal cell-level check on every column.
    let c: u16 = kani::any();
    kani::assume(c < cols);
    let cell = grid.cell_back(c, 0).unwrap();
    if cell.is_continuation() {
        assert!(c > 0 && grid.cell_back(c - 1, 0).unwrap().width() == 2);
        assert_eq!(grid.symbol_back(c, 0), Some(""));
    } else if cell.width() == 2 {
        assert!(c + 1 < cols && grid.cell_back(c + 1, 0).unwrap().is_continuation());
    }
}
