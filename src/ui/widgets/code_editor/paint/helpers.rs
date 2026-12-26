//! Gutter metrics, stack-allocated line-number rendering, and IME preedit shaping helpers.

use crate::render::command::DrawCommand;
use crate::render::font::Font;
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::fixed::{from_textflow, to_textflow};
use crate::types::{Color, Fixed, Point, Rect};

use super::super::diagnostics::{CodeDiagnostic, DiagnosticSeverity};

pub(crate) fn resolve_space_advance(font: &Font, lh: Fixed, is_tui: bool) -> Fixed {
    if is_tui {
        return Fixed::ONE;
    }
    font.map_char(' ')
        .and_then(|id| font.glyph_advance(id, font.size))
        .filter(|&w| w > Fixed::ZERO)
        .unwrap_or_else(|| (lh / Fixed::from_int(2)).max(Fixed::from_int(6)))
}

pub(crate) fn resolve_gutter_step(font: &Font, space_adv: Fixed, is_tui: bool) -> Fixed {
    if is_tui {
        return Fixed::ONE;
    }
    let mut step = space_adv.max(Fixed::from_int(6));
    for ch in ['0', 'E'] {
        if let Some(adv) = font
            .map_char(ch)
            .and_then(|id| font.glyph_advance(id, font.size))
            && adv > step
        {
            step = adv;
        }
    }
    step
}

pub(super) fn highest_diag_on_line(
    diagnostics: &[CodeDiagnostic],
    start: usize,
    end: usize,
) -> Option<DiagnosticSeverity> {
    let mut best: Option<DiagnosticSeverity> = None;
    for d in diagnostics {
        let overlaps = if d.range.is_empty() {
            d.range.start >= start && d.range.start < end.max(start + 1)
        } else {
            d.range.start < end && d.range.end > start
        };
        if overlaps {
            best = Some(match best {
                Some(prev) => prev.max(d.severity),
                None => d.severity,
            });
        }
    }
    best
}

pub(super) fn format_right_aligned_usize(mut n: usize, width: usize, buf: &mut [u8; 20]) -> &str {
    let w = width.min(buf.len());
    for slot in &mut buf[..w] {
        *slot = b' ';
    }
    let mut i = w;
    loop {
        if i == 0 {
            break;
        }
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[..w]).unwrap_or("")
}

pub(super) fn draw_single_char(
    paint: &mut crate::ui::view::PaintCtx<'_>,
    font: &Font,
    ch: char,
    pos: Point,
    color: Color,
    style: GlyphStyle,
    clip: Rect,
) {
    let Some(id) = font.map_char(ch) else {
        return;
    };
    let one = [PositionedGlyph::new(id, FlowPoint { x: 0, y: 0 })];
    paint.draw_clipped(
        &DrawCommand::GlyphRun {
            pos,
            transform: paint.transform(),
            glyphs: &one,
            font,
            color,
            style,
            opa: 255,
        },
        clip,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_gutter_digits(
    paint: &mut crate::ui::view::PaintCtx<'_>,
    font: &Font,
    text: &str,
    pos: Point,
    color: Color,
    style: GlyphStyle,
    clip: Rect,
    gutter_step: Fixed,
) {
    const CAP: usize = 24;
    let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
    let mut glyphs = [blank; CAP];
    let mut len = 0usize;
    let mut pen_x = Fixed::ZERO;
    for ch in text.chars() {
        if len >= CAP {
            break;
        }
        if ch != ' '
            && let Some(id) = font.map_char(ch)
        {
            glyphs[len] = PositionedGlyph::new(
                id,
                FlowPoint {
                    x: to_textflow(pen_x),
                    y: 0,
                },
            );
            len += 1;
        }
        pen_x += gutter_step;
    }
    if len > 0 {
        let first_x = from_textflow(glyphs[0].origin.x);
        paint.draw_clipped(
            &DrawCommand::GlyphRun {
                pos: Point::new(pos.x + first_x, pos.y),
                transform: paint.transform(),
                glyphs: &glyphs[..len],
                font,
                color,
                style,
                opa: 255,
            },
            clip,
        );
    }
}

pub(super) fn shape_preedit_into(
    text: &str,
    font: &Font,
    space_adv: Fixed,
    is_tui: bool,
    shape_scratch: &mut alloc::vec::Vec<textflow::shaping::ShapedGlyph>,
    glyph_out: &mut alloc::vec::Vec<PositionedGlyph>,
) -> Fixed {
    glyph_out.clear();
    if text.is_empty() {
        return Fixed::ZERO;
    }
    let need = text.chars().count().max(1);
    if shape_scratch.len() < need {
        shape_scratch.resize(
            need,
            textflow::shaping::ShapedGlyph::new(
                GlyphId::new(0),
                textflow::shaping::TextRange::new(0, 0),
            ),
        );
    }
    let req = textflow::shaping::ShapeRequest::new(
        text,
        0..text.len(),
        textflow::bidi::Direction::LeftToRight,
        textflow::unicode::Script::Common,
    );
    let shape_res = match font.shape_into(font.size, &req, &mut shape_scratch[..]) {
        Err(textflow::shaping::ShapeError::InsufficientCapacity { required }) => {
            if shape_scratch.len() < required {
                shape_scratch.resize(
                    required,
                    textflow::shaping::ShapedGlyph::new(
                        GlyphId::new(0),
                        textflow::shaping::TextRange::new(0, 0),
                    ),
                );
            }
            font.shape_into(font.size, &req, &mut shape_scratch[..])
        }
        other => other,
    };
    let mut pen_x = Fixed::ZERO;
    if let Ok(count) = shape_res
        && count > 0
    {
        for g in &shape_scratch[..count] {
            let adv = from_textflow(g.advance.x).max(Fixed::ZERO);
            glyph_out.push(
                PositionedGlyph::new(
                    g.glyph_id(),
                    FlowPoint {
                        x: to_textflow(pen_x),
                        y: 0,
                    },
                )
                .with_offset(g.offset)
                .with_advance(g.advance),
            );
            pen_x += adv;
        }
        return pen_x;
    }
    for g in textflow::unicode::graphemes(text) {
        let s = g.text;
        let ch = s.chars().next().unwrap_or(' ');
        let adv = if is_tui {
            Fixed::from_int(i32::from(textflow::unicode::CellWidth::of(s).cols()).max(1))
        } else if let Some(id) = font.map_char(ch) {
            font.glyph_advance(id, font.size).unwrap_or(space_adv)
        } else {
            space_adv
        };
        if let Some(id) = font.map_char(ch) {
            glyph_out.push(PositionedGlyph::new(
                id,
                FlowPoint {
                    x: to_textflow(pen_x),
                    y: 0,
                },
            ));
        }
        pen_x += adv;
    }
    pen_x
}
