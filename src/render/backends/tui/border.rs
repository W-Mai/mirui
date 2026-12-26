//! Unicode box-drawing borders with optional automatic junction merging (`├┤┬┴┼`).

use crate::render::text_style::GlyphStyle;
use crate::surface::tui::cell_grid::{CellClip, DoubleCellGrid, blend_over};
use crate::types::{Color, Fixed};

/// Box-drawing line weight / style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BorderKind {
    Single,
    Rounded,
    Heavy,
    Double,
    Ascii,
}

impl BorderKind {
    /// Derive box-drawing style from border stroke width & corner radius.
    pub(crate) fn from_metrics(width: Fixed, radius: Fixed, ascii_only: bool) -> Self {
        if ascii_only {
            return Self::Ascii;
        }
        if width >= Fixed::from_int(3) {
            return Self::Double;
        }
        if width >= Fixed::from_int(2) {
            return Self::Heavy;
        }
        if radius > Fixed::ZERO {
            return Self::Rounded;
        }
        Self::Single
    }

    const fn glyphs(self) -> [char; 6] {
        // [h, v, tl, tr, bl, br]
        match self {
            Self::Single => ['─', '│', '┌', '┐', '└', '┘'],
            Self::Rounded => ['─', '│', '╭', '╮', '╰', '╯'],
            Self::Heavy => ['━', '┃', '┏', '┓', '┗', '┛'],
            Self::Double => ['═', '║', '╔', '╗', '╚', '╝'],
            Self::Ascii => ['-', '|', '+', '+', '+', '+'],
        }
    }
}

// 4-directional arm bitmask for single/rounded/heavy junction merging.
const ARM_UP: u8 = 0b0001;
const ARM_RIGHT: u8 = 0b0010;
const ARM_DOWN: u8 = 0b0100;
const ARM_LEFT: u8 = 0b1000;

fn arms_of_char(ch: char) -> Option<(u8, bool)> {
    // Returns `(arm_mask, is_heavy)`.
    let res = match ch {
        '─' => (ARM_LEFT | ARM_RIGHT, false),
        '│' => (ARM_UP | ARM_DOWN, false),
        '┌' | '╭' => (ARM_RIGHT | ARM_DOWN, false),
        '┐' | '╮' => (ARM_LEFT | ARM_DOWN, false),
        '└' | '╰' => (ARM_RIGHT | ARM_UP, false),
        '┘' | '╯' => (ARM_LEFT | ARM_UP, false),
        '├' => (ARM_UP | ARM_DOWN | ARM_RIGHT, false),
        '┤' => (ARM_UP | ARM_DOWN | ARM_LEFT, false),
        '┬' => (ARM_LEFT | ARM_RIGHT | ARM_DOWN, false),
        '┴' => (ARM_LEFT | ARM_RIGHT | ARM_UP, false),
        '┼' => (ARM_UP | ARM_RIGHT | ARM_DOWN | ARM_LEFT, false),
        '━' => (ARM_LEFT | ARM_RIGHT, true),
        '┃' => (ARM_UP | ARM_DOWN, true),
        '┏' => (ARM_RIGHT | ARM_DOWN, true),
        '┓' => (ARM_LEFT | ARM_DOWN, true),
        '┗' => (ARM_RIGHT | ARM_UP, true),
        '┛' => (ARM_LEFT | ARM_UP, true),
        '┣' => (ARM_UP | ARM_DOWN | ARM_RIGHT, true),
        '┫' => (ARM_UP | ARM_DOWN | ARM_LEFT, true),
        '┳' => (ARM_LEFT | ARM_RIGHT | ARM_DOWN, true),
        '┻' => (ARM_LEFT | ARM_RIGHT | ARM_UP, true),
        '╋' => (ARM_UP | ARM_RIGHT | ARM_DOWN | ARM_LEFT, true),
        _ => return None,
    };
    Some(res)
}

fn char_from_arms(arms: u8, heavy: bool, rounded_corners: bool) -> Option<char> {
    let ch = if heavy {
        match arms {
            m if m == ARM_LEFT | ARM_RIGHT => '━',
            m if m == ARM_UP | ARM_DOWN => '┃',
            m if m == ARM_RIGHT | ARM_DOWN => '┏',
            m if m == ARM_LEFT | ARM_DOWN => '┓',
            m if m == ARM_RIGHT | ARM_UP => '┗',
            m if m == ARM_LEFT | ARM_UP => '┛',
            m if m == ARM_UP | ARM_DOWN | ARM_RIGHT => '┣',
            m if m == ARM_UP | ARM_DOWN | ARM_LEFT => '┫',
            m if m == ARM_LEFT | ARM_RIGHT | ARM_DOWN => '┳',
            m if m == ARM_LEFT | ARM_RIGHT | ARM_UP => '┻',
            m if m == ARM_UP | ARM_RIGHT | ARM_DOWN | ARM_LEFT => '╋',
            _ => return None,
        }
    } else {
        match arms {
            m if m == ARM_LEFT | ARM_RIGHT => '─',
            m if m == ARM_UP | ARM_DOWN => '│',
            m if m == ARM_RIGHT | ARM_DOWN => {
                if rounded_corners {
                    '╭'
                } else {
                    '┌'
                }
            }
            m if m == ARM_LEFT | ARM_DOWN => {
                if rounded_corners {
                    '╮'
                } else {
                    '┐'
                }
            }
            m if m == ARM_RIGHT | ARM_UP => {
                if rounded_corners {
                    '╰'
                } else {
                    '└'
                }
            }
            m if m == ARM_LEFT | ARM_UP => {
                if rounded_corners {
                    '╯'
                } else {
                    '┘'
                }
            }
            m if m == ARM_UP | ARM_DOWN | ARM_RIGHT => '├',
            m if m == ARM_UP | ARM_DOWN | ARM_LEFT => '┤',
            m if m == ARM_LEFT | ARM_RIGHT | ARM_DOWN => '┬',
            m if m == ARM_LEFT | ARM_RIGHT | ARM_UP => '┴',
            m if m == ARM_UP | ARM_RIGHT | ARM_DOWN | ARM_LEFT => '┼',
            _ => return None,
        }
    };
    Some(ch)
}

#[allow(clippy::too_many_arguments)]
fn write_border_cell(
    grid: &mut DoubleCellGrid,
    col: u16,
    row: u16,
    clip: CellClip,
    ch: char,
    color: Color,
    opa: u8,
    merge: bool,
    kind: BorderKind,
) {
    if !clip.contains(col, row) || col >= grid.cols() || row >= grid.rows() {
        return;
    }
    let bg = grid
        .cell_back(col, row)
        .map_or(Color::rgb(0, 0, 0), |c| c.bg);
    let fg = blend_over(bg, color, opa);
    let existing_fg = grid.cell_back(col, row).map(|c| c.fg);
    let final_ch = if merge
        && !matches!(kind, BorderKind::Ascii | BorderKind::Double)
        && existing_fg == Some(fg)
    {
        if let Some((new_arms, new_heavy)) = arms_of_char(ch) {
            let existing = grid.symbol_back(col, row).and_then(|s| {
                let mut chars = s.chars();
                let first = chars.next()?;
                chars.next().is_none().then_some(first)
            });
            if let Some((old_arms, old_heavy)) = existing.and_then(arms_of_char) {
                if old_heavy == new_heavy {
                    let combined = old_arms | new_arms;
                    char_from_arms(combined, new_heavy, matches!(kind, BorderKind::Rounded))
                        .unwrap_or(ch)
                } else {
                    ch
                }
            } else {
                ch
            }
        } else {
            ch
        }
    } else {
        ch
    };
    grid.write_symbol(col, row, clip, final_ch, fg, None, GlyphStyle::PLAIN);
}

/// Merge a single box-drawing rule character (`─`/`━`/`│`/`┃`) into cell `(col, row)` when
/// an existing same-weight, same-colour box-drawing character already occupies that cell.
pub(crate) fn merge_rule_char_in_cell(
    grid: &DoubleCellGrid,
    col: u16,
    row: u16,
    ch: char,
    color: Color,
    opa: u8,
) -> Option<char> {
    let cell = grid.cell_back(col, row)?;
    let fg = blend_over(cell.bg, color, opa);
    if cell.fg != fg {
        return None;
    }
    let (new_arms, new_heavy) = arms_of_char(ch)?;
    let existing = grid.symbol_back(col, row).and_then(|s| {
        let mut chars = s.chars();
        let first = chars.next()?;
        chars.next().is_none().then_some(first)
    })?;
    let (old_arms, old_heavy) = arms_of_char(existing)?;
    if old_heavy != new_heavy {
        return None;
    }
    char_from_arms(old_arms | new_arms, new_heavy, false)
}

/// Attempt to merge a single box-drawing arm into an existing adjacent border cell of the same
/// foreground colour (e.g. turning `│` into `├`/`┤` when a horizontal divider meets a panel wall,
/// or `─` into `┬`/`┴` when a vertical divider meets a top/bottom border).
#[allow(clippy::too_many_arguments)]
pub(crate) fn merge_adjacent_box_arm(
    grid: &mut DoubleCellGrid,
    col: u16,
    row: u16,
    add_arm: u8,
    expected_perp_arms: u8,
    heavy: bool,
    color: Color,
    opa: u8,
) {
    if col >= grid.cols() || row >= grid.rows() {
        return;
    }
    let Some(cell) = grid.cell_back(col, row) else {
        return;
    };
    let fg = blend_over(cell.bg, color, opa);
    if cell.fg != fg {
        return;
    }
    let existing = grid.symbol_back(col, row).and_then(|s| {
        let mut chars = s.chars();
        let first = chars.next()?;
        chars.next().is_none().then_some(first)
    });
    let Some((old_arms, old_heavy)) = existing.and_then(arms_of_char) else {
        return;
    };
    if old_heavy != heavy || (old_arms & expected_perp_arms) == 0 {
        return;
    }
    if let Some(merged) = char_from_arms(old_arms | add_arm, heavy, false) {
        let full = CellClip::full(grid.cols(), grid.rows());
        grid.write_symbol(col, row, full, merged, fg, None, cell.style);
    }
}

/// Merge a horizontal (`─`/`━`) or vertical (`│`/`┃`) rule segment's endpoints into adjacent
/// same-colour box-drawing walls (`│` -> `├`/`┤`, `─` -> `┬`/`┴`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn connect_rule_endpoints(
    grid: &mut DoubleCellGrid,
    start: (u16, u16),
    end: (u16, u16),
    horizontal: bool,
    heavy: bool,
    color: Color,
    opa: u8,
) {
    let (start_col, start_row) = start;
    let (end_col, end_row) = end;
    if horizontal {
        if start_col > 0 {
            merge_adjacent_box_arm(
                grid,
                start_col - 1,
                start_row,
                ARM_RIGHT,
                ARM_UP | ARM_DOWN,
                heavy,
                color,
                opa,
            );
        }
        if end_col + 1 < grid.cols() {
            merge_adjacent_box_arm(
                grid,
                end_col + 1,
                end_row,
                ARM_LEFT,
                ARM_UP | ARM_DOWN,
                heavy,
                color,
                opa,
            );
        }
    } else {
        if start_row > 0 {
            merge_adjacent_box_arm(
                grid,
                start_col,
                start_row - 1,
                ARM_DOWN,
                ARM_LEFT | ARM_RIGHT,
                heavy,
                color,
                opa,
            );
        }
        if end_row + 1 < grid.rows() {
            merge_adjacent_box_arm(
                grid,
                end_col,
                end_row + 1,
                ARM_UP,
                ARM_LEFT | ARM_RIGHT,
                heavy,
                color,
                opa,
            );
        }
    }
}

/// Draw a box-drawing rectangle on the cell grid over `[x0, x1) × [y0, y1)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_box_border(
    grid: &mut DoubleCellGrid,
    rect: CellClip,
    clip: CellClip,
    color: Color,
    opa: u8,
    width: Fixed,
    radius: Fixed,
    merge: bool,
) {
    if rect.is_empty() || opa == 0 || color.a == 0 || width <= Fixed::ZERO {
        return;
    }
    let kind = BorderKind::from_metrics(width, radius, false);
    let [h, v, tl, tr, bl, br] = kind.glyphs();

    let w = rect.x1 - rect.x0;
    let height = rect.y1 - rect.y0;
    if height == 1 {
        // 1-row controls (buttons, single-line inputs, switches): preserve glyphs and
        // indicate the border/focus ring via underline + subtle background highlight.
        grid.accent_row_border(rect, clip, color, opa);
        return;
    }
    if w == 1 {
        for row in rect.y0..rect.y1 {
            write_border_cell(grid, rect.x0, row, clip, v, color, opa, merge, kind);
        }
        return;
    }

    let x0 = rect.x0;
    let x1 = rect.x1 - 1;
    let y0 = rect.y0;
    let y1 = rect.y1 - 1;

    // Corners
    write_border_cell(grid, x0, y0, clip, tl, color, opa, merge, kind);
    write_border_cell(grid, x1, y0, clip, tr, color, opa, merge, kind);
    write_border_cell(grid, x0, y1, clip, bl, color, opa, merge, kind);
    write_border_cell(grid, x1, y1, clip, br, color, opa, merge, kind);

    // Top & bottom edges
    for col in (x0 + 1)..x1 {
        write_border_cell(grid, col, y0, clip, h, color, opa, merge, kind);
        write_border_cell(grid, col, y1, clip, h, color, opa, merge, kind);
    }

    // Left & right edges
    for row in (y0 + 1)..y1 {
        write_border_cell(grid, x0, row, clip, v, color, opa, merge, kind);
        write_border_cell(grid, x1, row, clip, v, color, opa, merge, kind);
    }
}
