//! Direct virtualized rendering of [`CodeEditor`] across GUI and TUI backends (0 steady-state allocs).

mod helpers;

use helpers::{
    draw_gutter_digits, draw_single_char, format_right_aligned_usize, highest_diag_on_line,
    shape_preedit_into,
};
pub(crate) use helpers::{resolve_gutter_step, resolve_space_advance};

use crate::input::event::focus::FocusState;
use crate::input::event::scroll::ScrollOffset;
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::render::text_style::{GlyphStyle, GlyphUnderline, UnderlineStyle};
use crate::types::fixed::from_textflow;
use crate::types::{Color, Fixed, Point, Rect};
use crate::ui::text_input::{CursorShape, TextInputCaret};
use crate::ui::theme::{ColorToken, Theme, WidgetState};
use crate::ui::widgets::text_editing::CursorBlinkPhase;

use super::diagnostics::{
    DiagnosticSeverity, GutterMarkKind, find_line_matches_into, find_matching_bracket,
};
use super::{CodeEditor, CodeWrap, EditorRuntime, LineNumberMode, input, safe_mul_fixed};

#[crate::view(
    component = CodeEditor,
    name = "CodeEditor",
    invalidation = Visual,
    priority = 60,
    attach = input::attach::callback(),
    input = (
        input::key::callback(),
        input::committed::callback(),
        input::preedit::callback(),
        input::composition_ended::callback(),
        input::tap::callback(),
        input::drag_start::callback(),
        input::drag_move::callback(),
        input::drag_end::callback(),
        input::drag_cancel::callback(),
        (
            input::select_all_request::callback(),
            input::inspect_selection::callback(),
            input::copy_selection::callback(),
            input::cut_selection::callback(),
            input::paste_selection::callback(),
        ),
    ),
    systems = [input::sync_caret_and_blink::system()]
)]
#[allow(clippy::too_many_arguments)]
fn code_editor_render(
    _document: model!(optional component.document, watch(revision, capacity)),
    node: entity!(),
    editors: query!(
        CodeEditor,
        optional ScrollOffset,
        optional TextInputCaret,
        optional super::super::Scrollbar
    ),
    focus: res!(optional FocusState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    phase: res!(optional CursorBlinkPhase),
    paint: paint!(),
) {
    let Some((editor, scroll_opt, caret_comp, scrollbar_opt)) = editors.get(node) else {
        return;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return;
    }

    let pad = paint.padding_rect();
    let focused = focus.as_deref().and_then(|f| f.focused) == Some(node);
    let scroll = scroll_opt.copied().unwrap_or_default();
    // Do not brighten/tint the code editor canvas on pointer hover or press.
    let state = match paint.state() {
        WidgetState::Hovered | WidgetState::Pressed => WidgetState::Enabled,
        other => other,
    };
    let blink_on = caret_comp.is_some_and(|c| !c.blinking) || phase.as_deref().is_none_or(|p| p.0);
    let caret_shape = caret_comp.map_or(CursorShape::Bar, |c| c.shape);

    super::super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font_opt, lh| {
        let Some(font) = font_opt else {
            editor.runtime.borrow_mut().last_caret_rect = None;
            return;
        };
        // Account for `Reserve` scrollbar gutters using resolved `lh` so code never paints under scrollbars.
        let mut viewport = pad;
        if let Some(sb) = scrollbar_opt
            && sb.placement == super::super::ScrollbarPlacement::Reserve
            && sb.visibility != super::super::ScrollbarVisibility::Hidden
        {
            let thick = sb.resolved_thickness(lh);
            if sb.has_axis(super::super::ScrollbarAxis::Vertical) {
                viewport.w = (viewport.w - thick).max(Fixed::ZERO);
            }
            if sb.has_axis(super::super::ScrollbarAxis::Horizontal) {
                viewport.h = (viewport.h - thick).max(Fixed::ZERO);
            }
        }
        let Some(base_clip) = paint
            .clip()
            .intersect(&paint.transform().apply_rect_bbox(viewport))
        else {
            editor.runtime.borrow_mut().last_caret_rect = None;
            return;
        };

        let is_tui = lh <= Fixed::ONE;
        let space_adv = resolve_space_advance(font, lh, is_tui);
        let gutter_step = resolve_gutter_step(font, space_adv, is_tui);
        let font_key = u64::from(font.size)
            ^ font.revision().rotate_left(16)
            ^ font.face_id().value().rotate_left(32);

        let mut rt = editor.runtime.borrow_mut();
        rt.focused = focused;
        rt.last_line_height = lh;
        rt.last_space_adv = space_adv;
        rt.last_gutter_step = gutter_step;
        rt.last_padding_origin = Point::new(viewport.x, viewport.y);
        rt.last_scroll = scroll;

        editor.read_document(|doc| {
            rt.sync_document(doc, &editor.config, false);
            doc.read(|slice| {
                let line_count = slice.line_count().max(1);
                let gutter_w = EditorRuntime::compute_gutter_width(
                    &editor.config.gutter,
                    line_count,
                    gutter_step,
                    is_tui,
                );
                let code_x = viewport.x + gutter_w;
                let code_w = (viewport.w - gutter_w).max(Fixed::ONE);
                let code_rect = Rect::new(code_x, viewport.y, code_w, viewport.h);
                rt.last_gutter_w = gutter_w;
                rt.last_code_viewport_w = code_w;
                rt.last_code_viewport_h = viewport.h.max(lh);
                rt.last_code_origin = Point::new(code_x, viewport.y);

                let wrap_w = editor.config.wrap.resolve_width(code_w, space_adv);
                if rt
                    .visual_rows
                    .sync_config(slice, wrap_w, space_adv, editor.config.tab_size)
                {
                    rt.line_cache.invalidate_all();
                }

                let scroll_x = if matches!(editor.config.wrap, CodeWrap::Viewport) {
                    Fixed::ZERO
                } else {
                    scroll.x.max(Fixed::ZERO)
                };
                let scroll_y = scroll.y.max(Fixed::ZERO);

                let first_vrow = (scroll_y / lh).floor().to_int().max(0) as usize;
                let visible_vrows = (viewport.h / lh).ceil().to_int().max(1) as usize + 1;
                let (first_line, _) = rt.visual_rows.visual_row_to_line(first_vrow);
                #[cfg(feature = "std")]
                let cache_slots = visible_vrows + usize::from(editor.config.overscan_lines) * 2 + 6;
                #[cfg(not(feature = "std"))]
                let cache_slots = visible_vrows + 2;
                rt.line_cache.begin_frame(cache_slots);

                // Resolve theme colours once per frame (0 allocs).
                let bg_surface = theme.resolve_in(ColorToken::Surface, state);
                let bg_variant = theme.resolve_in(ColorToken::SurfaceVariant, state);
                let fg_normal = theme.resolve_in(ColorToken::OnSurface, state);
                let fg_muted = theme.resolve_in(ColorToken::OnSurfaceVariant, state);
                let fg_on_primary = theme.resolve_in(ColorToken::OnPrimary, state);
                let col_outline = theme.resolve_in(ColorToken::Outline, state);
                let col_primary = theme.resolve_in(ColorToken::Primary, state);
                let col_secondary = theme.resolve_in(ColorToken::Secondary, state);
                let col_tertiary = theme.resolve_in(ColorToken::Tertiary, state);
                let col_success = theme.resolve_in(ColorToken::Success, state);
                let col_error = theme.resolve_in(ColorToken::Error, state);
                let col_focus = theme.resolve_in(ColorToken::Focus, state);

                let active_line_bg = if is_tui {
                    bg_variant
                } else {
                    Color::rgba(bg_variant.r, bg_variant.g, bg_variant.b, 96)
                };
                let selection_bg = if is_tui {
                    Color::rgba(col_primary.r, col_primary.g, col_primary.b, 160)
                } else {
                    Color::rgba(col_primary.r, col_primary.g, col_primary.b, 96)
                };
                let search_bg = Color::rgba(col_tertiary.r, col_tertiary.g, col_tertiary.b, 120);
                let bracket_bg = Color::rgba(col_secondary.r, col_secondary.g, col_secondary.b, 96);

                let primary_cursor = rt.selections.primary();
                let primary_line = slice.byte_to_line(primary_cursor.cursor.min(slice.len()));
                let bracket_pair = if editor.config.match_brackets {
                    find_matching_bracket(slice, primary_cursor.cursor)
                } else {
                    None
                };

                // Gutter divider line (pinned horizontally).
                let transform = paint.transform();
                let gutter_rect = Rect::new(viewport.x, viewport.y, gutter_w, viewport.h);
                let gutter_clip = base_clip.intersect(&transform.apply_rect_bbox(gutter_rect));
                let code_clip = base_clip.intersect(&transform.apply_rect_bbox(code_rect));

                if gutter_w > Fixed::ZERO
                    && let Some(gclip) = gutter_clip
                {
                    if !is_tui {
                        let g_bg = Color::rgba(bg_variant.r, bg_variant.g, bg_variant.b, 56);
                        paint.draw_clipped(
                            &DrawCommand::Fill {
                                area: gutter_rect,
                                transform,
                                quad: paint.quad_for(gutter_rect),
                                color: g_bg,
                                radius: Fixed::ZERO,
                                opa: 255,
                            },
                            gclip,
                        );
                    }
                    let div_x = if is_tui {
                        (code_x - Fixed::from_int(2)).max(viewport.x)
                    } else {
                        (code_x - gutter_step).max(viewport.x)
                    };
                    if is_tui {
                        let rows_vis = viewport.h.ceil().to_int().max(1) as usize;
                        super::super::cell_helpers::draw_cell_glyph_strip(
                            paint,
                            font,
                            Point::new(div_x, viewport.y),
                            false,
                            rows_vis,
                            '│',
                            col_outline,
                            Some(gclip),
                        );
                    } else {
                        let div = Rect::new(div_x, viewport.y, Fixed::ONE, viewport.h);
                        paint.draw_clipped(
                            &DrawCommand::Fill {
                                area: div,
                                transform,
                                quad: paint.quad_for(div),
                                color: col_outline,
                                radius: Fixed::ZERO,
                                opa: 140,
                            },
                            gclip,
                        );
                    }
                }

                // Optional column ruler inside code viewport (GUI 1px line, TUI subtle cell tint).
                if let Some(ruler_col) = editor.config.ruler_column
                    && let Some(cclip) = code_clip
                {
                    let rx = code_x + space_adv * Fixed::from_int(i32::from(ruler_col)) - scroll_x;
                    if rx >= code_x && rx < code_rect.x + code_rect.w {
                        let r_rect = Rect::new(rx, viewport.y, Fixed::ONE, viewport.h);
                        paint.draw_clipped(
                            &DrawCommand::Fill {
                                area: r_rect,
                                transform,
                                quad: paint.quad_for(r_rect),
                                color: col_outline,
                                radius: Fixed::ZERO,
                                opa: if is_tui { 36 } else { 90 },
                            },
                            cclip,
                        );
                    }
                }

                let mut computed_caret_rect: Option<Rect> = None;
                let mut local_caret_origin: Option<Point> = None;
                let indent_step_w = match editor.config.tab_size {
                    crate::ui::widgets::TabSize::None => Fixed::ZERO,
                    crate::ui::widgets::TabSize::Spaces(n) => {
                        space_adv * Fixed::from_int(i32::from(n.get()))
                    }
                    crate::ui::widgets::TabSize::Px(px) => px.max(space_adv),
                };

                let num_digits = super::decimal_digits(line_count)
                    .max(usize::from(editor.config.gutter.min_digits.max(1)));

                // Render ONLY the visible logical lines, advancing cleanly even as soft-wrap
                // estimates converge to exact shaped heights!
                let mut line_idx = first_line;
                while line_idx < line_count {
                    let line_vrow_start = rt.visual_rows.line_to_visual_row(line_idx);
                    let line_top_y = viewport.y + safe_mul_fixed(line_vrow_start, lh) - scroll_y;
                    if line_top_y >= viewport.y + viewport.h {
                        break;
                    }
                    let line_byte_range = slice.line_range(line_idx).unwrap_or(0..0);
                    let line_abs_start = line_byte_range.start;

                    // Prepare shaped & highlighted line in retained slot (0 steady-state allocs).
                    rt.prepare_line(
                        slice,
                        line_idx,
                        font,
                        font_key,
                        space_adv,
                        &editor.config,
                        wrap_w,
                    );

                    // Compute viewport search matches for this line into retained scratch (0 allocs).
                    let rt_ref = &mut *rt;
                    rt_ref.match_scratch.clear();
                    if !rt_ref.search.is_empty()
                        && let Some(cached) = rt_ref.line_cache.find_valid(line_idx)
                    {
                        find_line_matches_into(
                            &cached.text,
                            &rt_ref.search,
                            &mut rt_ref.match_scratch,
                            &mut rt_ref.folded_query_scratch,
                        );
                    }

                    let Some(cached) = rt.line_cache.find_valid(line_idx) else {
                        line_idx += 1;
                        continue;
                    };
                    let sub_count = cached.visual_lines.len();
                    let is_active_line = line_idx == primary_line;

                    // Find highest-severity diagnostic & gutter mark on this logical line.
                    let line_diag_sev = highest_diag_on_line(
                        &rt.diagnostics,
                        line_byte_range.start,
                        line_byte_range.end,
                    );
                    let line_mark = rt
                        .gutter_marks
                        .iter()
                        .find(|m| m.line == line_idx)
                        .map(|m| m.kind);

                    // Paint each visual sub-row of `line_idx`.
                    for sub_row in 0..sub_count {
                        let vrow = line_vrow_start + sub_row;
                        let row_y = viewport.y + safe_mul_fixed(vrow, lh) - scroll_y;
                        if row_y + lh <= viewport.y || row_y >= viewport.y + viewport.h {
                            continue;
                        }
                        let sub = cached.visual_lines[sub_row];

                        // 1. Pinned Gutter (line number & sign on sub_row == 0; diff bar on all sub-rows!).
                        if gutter_w > Fixed::ZERO
                            && let Some(gclip) = gutter_clip
                        {
                            let mut gx = viewport.x;
                            if editor.config.gutter.diff_markers {
                                if let Some(kind) = line_mark {
                                    let mc = match kind {
                                        GutterMarkKind::Added => col_success,
                                        GutterMarkKind::Modified => col_primary,
                                        GutterMarkKind::Deleted => col_error,
                                    };
                                    if is_tui {
                                        draw_single_char(
                                            paint,
                                            font,
                                            '▎',
                                            Point::new(gx, row_y),
                                            mc,
                                            GlyphStyle::PLAIN,
                                            gclip,
                                        );
                                    } else {
                                        let bar = Rect::new(
                                            gx + Fixed::ONE,
                                            row_y,
                                            Fixed::from_int(2),
                                            lh,
                                        );
                                        paint.draw_clipped(
                                            &DrawCommand::Fill {
                                                area: bar,
                                                transform,
                                                quad: paint.quad_for(bar),
                                                color: mc,
                                                radius: Fixed::ZERO,
                                                opa: 255,
                                            },
                                            gclip,
                                        );
                                    }
                                }
                                gx += gutter_step;
                            }
                            if editor.config.gutter.diagnostics {
                                if sub_row == 0
                                    && let Some(sev) = line_diag_sev
                                {
                                    let (ch, sc) = match sev {
                                        DiagnosticSeverity::Error => ('E', col_error),
                                        DiagnosticSeverity::Warning => ('W', col_tertiary),
                                        DiagnosticSeverity::Info => ('I', col_secondary),
                                        DiagnosticSeverity::Hint => ('H', fg_muted),
                                    };
                                    draw_single_char(
                                        paint,
                                        font,
                                        ch,
                                        Point::new(gx, row_y),
                                        sc,
                                        GlyphStyle::BOLD,
                                        gclip,
                                    );
                                }
                                gx += gutter_step;
                            }
                            if sub_row == 0
                                && !matches!(
                                    editor.config.gutter.line_numbers,
                                    LineNumberMode::None
                                )
                            {
                                let num = match editor.config.gutter.line_numbers {
                                    LineNumberMode::None => 0,
                                    LineNumberMode::Absolute => line_idx + 1,
                                    LineNumberMode::Relative => line_idx.abs_diff(primary_line),
                                    LineNumberMode::Hybrid => {
                                        if line_idx == primary_line {
                                            line_idx + 1
                                        } else {
                                            line_idx.abs_diff(primary_line)
                                        }
                                    }
                                };
                                let mut num_buf = [0u8; 20];
                                let num_str =
                                    format_right_aligned_usize(num, num_digits, &mut num_buf);
                                let num_color = if is_active_line { fg_normal } else { fg_muted };
                                let num_style = if is_active_line {
                                    GlyphStyle::BOLD
                                } else {
                                    GlyphStyle::PLAIN
                                };
                                draw_gutter_digits(
                                    paint,
                                    font,
                                    num_str,
                                    Point::new(gx, row_y),
                                    num_color,
                                    num_style,
                                    gclip,
                                    gutter_step,
                                );
                            }
                        }

                        // 2. Code Viewport background overlays & text for this sub-row.
                        let Some(cclip) = code_clip else {
                            continue;
                        };

                        if editor.config.highlight_active_line && is_active_line {
                            let line_bg_rect = Rect::new(code_x, row_y, code_w, lh);
                            paint.draw_clipped(
                                &DrawCommand::Fill {
                                    area: line_bg_rect,
                                    transform,
                                    quad: paint.quad_for(line_bg_rect),
                                    color: active_line_bg,
                                    radius: Fixed::ZERO,
                                    opa: 255,
                                },
                                cclip,
                            );
                        }

                        // Search match highlights.
                        for m in &rt.match_scratch {
                            if let Some((x0, x1)) =
                                cached.selection_span_in_subrow(sub_row, m.start, m.end)
                                && x1 > x0
                            {
                                let r = Rect::new(code_x + x0 - scroll_x, row_y, x1 - x0, lh);
                                paint.draw_clipped(
                                    &DrawCommand::Fill {
                                        area: r,
                                        transform,
                                        quad: paint.quad_for(r),
                                        color: search_bg,
                                        radius: Fixed::ZERO,
                                        opa: 255,
                                    },
                                    cclip,
                                );
                            }
                        }

                        // Matching bracket highlights.
                        if let Some((b0, b1)) = bracket_pair {
                            for bpos in [b0, b1] {
                                if bpos >= line_abs_start
                                    && bpos < line_abs_start + cached.text.len()
                                {
                                    let rel = bpos - line_abs_start;
                                    if let Some((x0, x1)) =
                                        cached.selection_span_in_subrow(sub_row, rel, rel + 1)
                                        && x1 > x0
                                    {
                                        let r =
                                            Rect::new(code_x + x0 - scroll_x, row_y, x1 - x0, lh);
                                        paint.draw_clipped(
                                            &DrawCommand::Fill {
                                                area: r,
                                                transform,
                                                quad: paint.quad_for(r),
                                                color: bracket_bg,
                                                radius: Fixed::ZERO,
                                                opa: 255,
                                            },
                                            cclip,
                                        );
                                    }
                                }
                            }
                        }

                        // Multi-cursor selection highlight rectangles.
                        for cur in rt.selections.as_slice() {
                            let sr = cur.range();
                            if sr.is_empty()
                                || sr.end <= line_abs_start
                                || sr.start >= line_byte_range.end
                            {
                                continue;
                            }
                            let rel_s = sr.start.saturating_sub(line_abs_start);
                            let rel_e =
                                sr.end.saturating_sub(line_abs_start).min(cached.text.len());
                            if let Some((x0, x1)) =
                                cached.selection_span_in_subrow(sub_row, rel_s, rel_e)
                                && x1 > x0
                            {
                                let r = Rect::new(code_x + x0 - scroll_x, row_y, x1 - x0, lh);
                                paint.draw_clipped(
                                    &DrawCommand::Fill {
                                        area: r,
                                        transform,
                                        quad: paint.quad_for(r),
                                        color: selection_bg,
                                        radius: Fixed::ZERO,
                                        opa: 255,
                                    },
                                    cclip,
                                );
                            }
                            // Trailing newline highlight when selection genuinely spans past this line.
                            if sub_row + 1 == sub_count
                                && sr.start < line_byte_range.end
                                && sr.end > line_abs_start + cached.text.len()
                            {
                                let nl_r =
                                    Rect::new(code_x + sub.width - scroll_x, row_y, space_adv, lh);
                                paint.draw_clipped(
                                    &DrawCommand::Fill {
                                        area: nl_r,
                                        transform,
                                        quad: paint.quad_for(nl_r),
                                        color: selection_bg,
                                        radius: Fixed::ZERO,
                                        opa: 255,
                                    },
                                    cclip,
                                );
                            }
                        }

                        // Syntax-highlighted GlyphRun slices + diagnostic undercurls (0 allocs!).
                        let g_slice =
                            &cached.glyphs[sub.glyph_start as usize..sub.glyph_end as usize];
                        let c_slice = &cached.glyph_clusters
                            [sub.glyph_start as usize..sub.glyph_end as usize];
                        if !g_slice.is_empty() {
                            let mut run_start = 0usize;
                            let mut cur_color = fg_normal;
                            let mut cur_style = GlyphStyle::PLAIN;
                            let mut span_hint = 0usize;

                            for gi in 0..g_slice.len() {
                                let (cs, ce) = c_slice[gi];
                                let abs_cs = line_abs_start + cs as usize;
                                let abs_ce = line_abs_start + ce as usize;

                                while span_hint < cached.spans.len()
                                    && cached.spans[span_hint].end <= cs
                                {
                                    span_hint += 1;
                                }
                                let (mut g_color, mut g_style) = if let Some(sp) = cached
                                    .spans
                                    .get(span_hint)
                                    .filter(|sp| sp.start <= cs && cs < sp.end)
                                {
                                    editor.syntax_theme.resolve(sp.kind, &theme, state)
                                } else {
                                    (fg_normal, GlyphStyle::PLAIN)
                                };

                                // Guarantee high foreground contrast over TUI selection cells.
                                if is_tui {
                                    let in_sel = rt.selections.as_slice().iter().any(|cur| {
                                        let sr = cur.range();
                                        !sr.is_empty()
                                            && sr.start < abs_ce.max(abs_cs + 1)
                                            && sr.end > abs_cs
                                    });
                                    if in_sel {
                                        g_color = fg_on_primary;
                                    }
                                }

                                if let Some(sev) = highest_diag_on_line(
                                    &rt.diagnostics,
                                    abs_cs,
                                    abs_ce.max(abs_cs + 1),
                                ) {
                                    let (ul_style, ul_color) = match sev {
                                        DiagnosticSeverity::Error => {
                                            (UnderlineStyle::Curly, col_error)
                                        }
                                        DiagnosticSeverity::Warning => {
                                            (UnderlineStyle::Curly, col_tertiary)
                                        }
                                        DiagnosticSeverity::Info => {
                                            (UnderlineStyle::Dotted, col_secondary)
                                        }
                                        DiagnosticSeverity::Hint => {
                                            (UnderlineStyle::Dotted, fg_muted)
                                        }
                                    };
                                    g_style = g_style.with_underline(GlyphUnderline {
                                        style: ul_style,
                                        color: Some(ul_color),
                                    });
                                }

                                if gi == 0 {
                                    cur_color = g_color;
                                    cur_style = g_style;
                                } else if g_color != cur_color || g_style != cur_style {
                                    let run_x = code_x - scroll_x
                                        + from_textflow(g_slice[run_start].origin.x);
                                    paint.draw_clipped(
                                        &DrawCommand::GlyphRun {
                                            pos: Point::new(run_x, row_y),
                                            transform,
                                            glyphs: &g_slice[run_start..gi],
                                            font,
                                            color: cur_color,
                                            style: cur_style,
                                            opa: 255,
                                        },
                                        cclip,
                                    );
                                    run_start = gi;
                                    cur_color = g_color;
                                    cur_style = g_style;
                                }
                            }
                            let run_x =
                                code_x - scroll_x + from_textflow(g_slice[run_start].origin.x);
                            paint.draw_clipped(
                                &DrawCommand::GlyphRun {
                                    pos: Point::new(run_x, row_y),
                                    transform,
                                    glyphs: &g_slice[run_start..],
                                    font,
                                    color: cur_color,
                                    style: cur_style,
                                    opa: 255,
                                },
                                cclip,
                            );
                        }

                        // Indent guides (sub_row == 0 only, strictly within actual shaped leading
                        // whitespace so guides never collide with non-whitespace code glyphs).
                        if editor.config.indent_guides
                            && sub_row == 0
                            && indent_step_w > Fixed::ZERO
                        {
                            let ws_bytes = cached
                                .text
                                .bytes()
                                .take_while(|&b| b == b' ' || b == b'\t')
                                .count();
                            let (ws_sub, ws_end_x) = if ws_bytes > 0 {
                                cached.position_for_byte(ws_bytes)
                            } else {
                                (0, Fixed::ZERO)
                            };
                            let limit_x = if ws_sub > 0 { sub.width } else { ws_end_x };
                            let mut guide_x = indent_step_w;
                            while guide_x < limit_x {
                                let gx = code_x + guide_x - scroll_x;
                                if gx >= code_x && gx < code_x + code_w {
                                    if is_tui {
                                        draw_single_char(
                                            paint,
                                            font,
                                            '│',
                                            Point::new(gx, row_y),
                                            col_outline,
                                            GlyphStyle::DIM,
                                            cclip,
                                        );
                                    } else {
                                        let guide = Rect::new(gx, row_y, Fixed::ONE, lh);
                                        paint.draw_clipped(
                                            &DrawCommand::Fill {
                                                area: guide,
                                                transform,
                                                quad: paint.quad_for(guide),
                                                color: col_outline,
                                                radius: Fixed::ZERO,
                                                opa: 72,
                                            },
                                            cclip,
                                        );
                                    }
                                }
                                guide_x += indent_step_w;
                            }
                        }

                        // Render primary + secondary carets on this sub-row!
                        for (ci, cur) in rt.selections.as_slice().iter().enumerate() {
                            if cur.cursor < line_abs_start
                                || cur.cursor > line_abs_start + cached.text.len()
                            {
                                continue;
                            }
                            let rel = cur.cursor - line_abs_start;
                            let (c_sub, c_x) = cached.position_for_byte(rel);
                            if c_sub != sub_row {
                                continue;
                            }
                            let is_primary = ci == rt.selections.primary_index();
                            let screen_cx = code_x + c_x - scroll_x;
                            let caret_w = match caret_shape {
                                CursorShape::Block | CursorShape::Underline => space_adv,
                                CursorShape::Bar => {
                                    if is_tui {
                                        Fixed::ONE
                                    } else {
                                        Fixed::from_int(2)
                                    }
                                }
                                CursorShape::Hidden => Fixed::ZERO,
                            };
                            let caret_rect =
                                Rect::new(screen_cx, row_y, caret_w.max(Fixed::ONE), lh);
                            if is_primary {
                                // Record clipped surface-space caret rect for OS IME, TUI DECSCUSR,
                                // and Popover::at_caret (None when scrolled outside `code_rect`).
                                let clipped =
                                    transform.apply_rect_bbox(caret_rect).intersect(&cclip);
                                computed_caret_rect = clipped;
                                if clipped.is_some() {
                                    local_caret_origin = Some(Point::new(screen_cx, row_y));
                                }
                            }
                            if !focused || caret_shape == CursorShape::Hidden || !blink_on {
                                continue;
                            }
                            // In TUI, primary cursor is shown by the hardware terminal cursor;
                            // draw crisp software carets in GUI and tinted secondary cursors in TUI.
                            if is_tui && is_primary {
                                continue;
                            }
                            let draw_rect = match caret_shape {
                                CursorShape::Underline => Rect::new(
                                    screen_cx,
                                    row_y + lh - Fixed::from_int(2).min(lh),
                                    caret_w,
                                    Fixed::from_int(2).min(lh),
                                ),
                                _ => Rect::new(screen_cx, row_y, caret_w, lh),
                            };
                            let caret_col = if is_primary { col_focus } else { col_secondary };
                            // Keep TUI secondary cursors semi-transparent so `DoubleCellGrid` tints
                            // cell background instead of erasing the underlying character glyph!
                            let caret_opa = if is_tui || caret_shape == CursorShape::Block {
                                160
                            } else {
                                255
                            };
                            paint.draw_clipped(
                                &DrawCommand::Fill {
                                    area: draw_rect,
                                    transform,
                                    quad: paint.quad_for(draw_rect),
                                    color: caret_col,
                                    radius: Fixed::ZERO,
                                    opa: caret_opa,
                                },
                                cclip,
                            );
                        }
                    }
                    line_idx += 1;
                }

                // Inline IME preedit preview drawn at local primary caret when active (shaped
                // cleanly into retained scratch buffers — no 64-char cap or double-transform!).
                let has_preedit = rt.preedit.as_ref().is_some_and(|p| !p.text.is_empty());
                if has_preedit
                    && let Some(local_origin) = local_caret_origin
                    && let Some(cclip) = code_clip
                {
                    let rt_mut = &mut *rt;
                    let preedit_str = rt_mut.preedit.as_ref().unwrap().text.as_str();
                    let preedit_w = shape_preedit_into(
                        preedit_str,
                        font,
                        space_adv,
                        is_tui,
                        &mut rt_mut.preedit_shape_scratch,
                        &mut rt_mut.preedit_glyph_scratch,
                    );
                    let pbg =
                        Rect::new(local_origin.x, local_origin.y, preedit_w.max(space_adv), lh);
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: pbg,
                            transform,
                            quad: paint.quad_for(pbg),
                            color: bg_surface,
                            radius: Fixed::ZERO,
                            opa: 245,
                        },
                        cclip,
                    );
                    if !rt_mut.preedit_glyph_scratch.is_empty() {
                        paint.draw_clipped(
                            &DrawCommand::GlyphRun {
                                pos: local_origin,
                                transform,
                                glyphs: &rt_mut.preedit_glyph_scratch,
                                font,
                                color: col_focus,
                                style: GlyphStyle::PLAIN.with_underline(GlyphUnderline {
                                    style: UnderlineStyle::Single,
                                    color: Some(col_focus),
                                }),
                                opa: 255,
                            },
                            cclip,
                        );
                    }
                }

                rt.last_caret_rect = computed_caret_rect;
            });
        });
    });
}

pub(crate) use code_editor_render::declaration as view_declaration;
/// Construct the built-in [`CodeEditor`] [`crate::ui::View`] registration.
pub fn view() -> crate::ui::View {
    code_editor_render::view()
        .without_interaction_feedback()
        .with_setup(crate::ui::text_input::install_driver)
        .with_leaf_intrinsic(super::geometry::apply_intrinsic, true)
        .with_layout_style(super::geometry::layout_style)
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Text))
}
