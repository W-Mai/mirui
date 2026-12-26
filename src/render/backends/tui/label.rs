//! Styled glyph run and posed glyph run rendering onto the TUI cell grid.

use textflow::unicode::CellWidth;

use crate::render::font::Font;
use crate::render::glyph_run::PosedGlyphs;
use crate::render::text_style::GlyphStyle;
use crate::surface::tui::cell_grid::{CellClip, DoubleCellGrid};
use crate::surface::tui::{CellMetrics, TuiOptions};
use crate::types::{Color, Fixed, Point, Transform, fixed::from_textflow};

use super::border;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_glyph_run_styled(
    grid: &mut DoubleCellGrid,
    options: TuiOptions,
    pos: Point,
    transform: Transform,
    glyphs: &[textflow::shaping::PositionedGlyph],
    font: &Font,
    clip: CellClip,
    color: Color,
    style: GlyphStyle,
    opa: u8,
) {
    if glyphs.is_empty() || opa == 0 || color.a == 0 || clip.is_empty() {
        return;
    }
    let first_origin = glyphs[0].origin;
    let ambiguous = options.ambiguous_width;
    let cw = Fixed::from_int(i32::from(options.metrics.cell_width_px()));
    let ch = Fixed::from_int(i32::from(options.metrics.cell_height_px()));
    let grid_cols = i32::from(grid.cols());
    let grid_rows = i32::from(grid.rows());

    // Track pure horizontal/vertical box-drawing rules (`─`/`━`/`│`/`┃`) so adjacent box borders
    // merge cleanly into T-junctions (`├`/`┤`/`┬`/`┴`) when `options.merge_borders` is enabled.
    let mut rule_kind: Option<(bool, bool)> = None; // (horizontal, heavy)
    let mut is_pure_rule = options.merge_borders && style == GlyphStyle::PLAIN;
    let mut rule_start: Option<(u16, u16)> = None;
    let mut rule_end: Option<(u16, u16)> = None;

    for glyph in glyphs {
        let dx = glyph
            .origin
            .x
            .saturating_sub(first_origin.x)
            .saturating_add(glyph.offset.x);
        let dy = glyph
            .origin
            .y
            .saturating_sub(first_origin.y)
            .saturating_add(glyph.offset.y);
        let raw_pt = Point::new(pos.x + from_textflow(dx), pos.y + from_textflow(dy));
        let pt = if transform.is_identity() {
            raw_pt
        } else {
            transform.apply_point(raw_pt)
        };
        let col_i = (pt.x / cw).round().to_int();
        let row_i = if matches!(options.metrics, CellMetrics::Native) {
            (pt.y / ch).round().to_int()
        } else {
            (pt.y / ch).floor().to_int()
        };
        if col_i < 0 || row_i < 0 || col_i >= grid_cols || row_i >= grid_rows {
            continue;
        }
        let col = col_i as u16;
        let row = row_i as u16;
        if !clip.contains(col, row) {
            continue;
        }

        font.with_glyph_text(glyph.glyph_id(), |cluster| {
            // Skip tab/control glyphs (tabs advance cursor via layout spacing).
            if cluster.is_empty() || cluster == "\t" || cluster == "\n" || cluster == "\r" {
                is_pure_rule = false;
                return;
            }
            let cell_w = CellWidth::of_with(cluster, ambiguous);
            let cols = cell_w.cols();
            if cols == 0 {
                return;
            }
            let mut merged_buf = [0u8; 4];
            let mut written_cluster = cluster;
            if is_pure_rule {
                let kind = match cluster {
                    "─" => Some((true, false, '─')),
                    "━" => Some((true, true, '━')),
                    "│" => Some((false, false, '│')),
                    "┃" => Some((false, true, '┃')),
                    _ => None,
                };
                match (rule_kind, kind) {
                    (None, Some((horiz, heavy, ch))) => {
                        rule_kind = Some((horiz, heavy));
                        rule_start = Some((col, row));
                        rule_end = Some((col, row));
                        if let Some(merged) =
                            border::merge_rule_char_in_cell(grid, col, row, ch, color, opa)
                        {
                            written_cluster = merged.encode_utf8(&mut merged_buf);
                        }
                    }
                    (Some(prev), Some((horiz, heavy, ch))) if prev == (horiz, heavy) => {
                        let same_axis = if prev.0 {
                            rule_start.is_some_and(|(_, sr)| sr == row)
                        } else {
                            rule_start.is_some_and(|(sc, _)| sc == col)
                        };
                        if same_axis {
                            rule_end = Some((col, row));
                            if let Some(merged) =
                                border::merge_rule_char_in_cell(grid, col, row, ch, color, opa)
                            {
                                written_cluster = merged.encode_utf8(&mut merged_buf);
                            }
                        } else {
                            is_pure_rule = false;
                        }
                    }
                    _ => {
                        is_pure_rule = false;
                    }
                }
            }
            grid.write_cluster(
                col,
                row,
                clip,
                written_cluster,
                cols,
                cell_w.stability(),
                color,
                opa,
                None,
                style,
                None,
            );
        });
    }

    if is_pure_rule {
        if let (Some((horizontal, heavy)), Some((sc, sr)), Some((ec, er))) =
            (rule_kind, rule_start, rule_end)
        {
            let (start, end) = if horizontal {
                if sc <= ec {
                    ((sc, sr), (ec, er))
                } else {
                    ((ec, er), (sc, sr))
                }
            } else if sr <= er {
                ((sc, sr), (ec, er))
            } else {
                ((ec, er), (sc, sr))
            };
            border::connect_rule_endpoints(grid, start, end, horizontal, heavy, color, opa);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_posed_glyph_run_styled(
    grid: &mut DoubleCellGrid,
    options: TuiOptions,
    pos: Point,
    transform: Transform,
    glyphs: PosedGlyphs<'_>,
    font: &Font,
    clip: CellClip,
    color: Color,
    style: GlyphStyle,
    opa: u8,
) {
    if opa == 0 || color.a == 0 || clip.is_empty() {
        return;
    }
    let ambiguous = options.ambiguous_width;
    let cw = Fixed::from_int(i32::from(options.metrics.cell_width_px()));
    let ch = Fixed::from_int(i32::from(options.metrics.cell_height_px()));
    let grid_cols = i32::from(grid.cols());
    let grid_rows = i32::from(grid.rows());

    for (glyph, frame) in glyphs.iter() {
        let raw_pt = Point::new(
            pos.x + from_textflow(frame.local_origin.x),
            pos.y + from_textflow(frame.local_origin.y),
        );
        let pt = if transform.is_identity() {
            raw_pt
        } else {
            transform.apply_point(raw_pt)
        };
        let col_i = (pt.x / cw).round().to_int();
        let row_i = if matches!(options.metrics, CellMetrics::Native) {
            (pt.y / ch).round().to_int()
        } else {
            (pt.y / ch).floor().to_int()
        };
        if col_i < 0 || row_i < 0 || col_i >= grid_cols || row_i >= grid_rows {
            continue;
        }
        let col = col_i as u16;
        let row = row_i as u16;
        font.with_glyph_text(glyph.glyph_id(), |cluster| {
            if cluster.is_empty() || cluster == "\t" || cluster == "\n" || cluster == "\r" {
                return;
            }
            let cell_w = CellWidth::of_with(cluster, ambiguous);
            let cols = cell_w.cols();
            if cols == 0 {
                return;
            }
            grid.write_cluster(
                col,
                row,
                clip,
                cluster,
                cols,
                cell_w.stability(),
                color,
                opa,
                None,
                style,
                None,
            );
        });
    }
}
