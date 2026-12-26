//! Scroll bounds, live caret positioning, byte/sub-row estimation, and layout intrinsics for [`super::CodeEditor`].

use alloc::string::String;

use crate::ecs::{Entity, World};
use crate::input::event::scroll::ScrollOffset;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::TextSlice;

use super::CodeEditor;
use super::diagnostics::strip_line_ending;
use super::runtime::EditorRuntime;
use super::wrap_layout::CodeWrap;

/// Virtualized scroll-metrics callback registered via `VirtualScrollMetrics` so
/// [`ScrollOffset`] and attached [`super::Scrollbar`]s track the virtual document accurately
/// without coupling `scroll` to [`CodeEditor`].
pub(crate) fn scroll_metrics(
    world: &World,
    entity: Entity,
    viewport: Rect,
) -> Option<(Rect, Fixed, Fixed)> {
    let editor = world.get::<CodeEditor>(entity)?;
    if !editor.usable_by(Some(world.id())) {
        return None;
    }
    let style = world.get::<crate::ui::Style>(entity);
    let lh = style
        .map(|s| crate::ui::render_system::resolve_inherited_line_height(world, entity, s))
        .unwrap_or(Fixed::from_int(16))
        .max(Fixed::ONE);
    let is_tui = lh <= Fixed::ONE;
    let (space_adv, gutter_step) = {
        let rt = editor.runtime.borrow();
        let sa = if is_tui {
            Fixed::ONE
        } else if rt.last_space_adv > Fixed::ZERO {
            rt.last_space_adv
        } else {
            (lh / Fixed::from_int(2)).max(Fixed::from_int(6))
        };
        let gs = if is_tui {
            Fixed::ONE
        } else if rt.last_gutter_step > Fixed::ZERO {
            rt.last_gutter_step
        } else {
            sa.max(Fixed::from_int(6))
        };
        (sa, gs)
    };
    let line_count = editor.read(|doc| doc.line_count().max(1));
    let gutter_w =
        EditorRuntime::compute_gutter_width(&editor.config.gutter, line_count, gutter_step, is_tui);
    let code_w = (viewport.w - gutter_w).max(Fixed::ONE);

    let mut rt = editor.runtime.borrow_mut();
    rt.last_line_height = lh;
    rt.last_space_adv = space_adv;
    rt.last_gutter_step = gutter_step;
    rt.last_gutter_w = gutter_w;
    rt.last_code_viewport_w = code_w;
    rt.last_code_viewport_h = viewport.h.max(lh);
    editor.read_document(|doc| {
        rt.sync_document(doc, &editor.config, false);
        let wrap_w = editor.config.wrap.resolve_width(code_w, space_adv);
        let prev_vrow = (rt.last_scroll.y / lh).floor().to_int().max(0) as usize;
        let (anchor_line, anchor_sub) = rt.visual_rows.visual_row_to_line(prev_vrow);
        if doc.read(|slice| {
            rt.visual_rows
                .sync_config(slice, wrap_w, space_adv, editor.config.tab_size)
        }) {
            rt.line_cache.invalidate_all();
            if rt.last_scroll.y > Fixed::ZERO {
                let new_vrow = rt
                    .visual_rows
                    .line_to_visual_row(anchor_line)
                    .saturating_add(
                        anchor_sub.min(rt.visual_rows.line_rows(anchor_line).saturating_sub(1)),
                    );
                let anchored_y = safe_mul_fixed(new_vrow, lh);
                rt.pending_scroll = Some(ScrollOffset {
                    x: if matches!(editor.config.wrap, CodeWrap::Viewport) {
                        Fixed::ZERO
                    } else {
                        rt.last_scroll.x
                    },
                    y: anchored_y,
                });
            }
        }
    });

    let total_vrows = rt.visual_rows.total_rows().max(1);
    rt.last_published_vrows = total_vrows;
    rt.last_published_max_w = rt.max_line_width;
    rt.scroll_extents_dirty = false;
    let content_h = safe_mul_fixed(total_vrows, lh).max(viewport.h);
    let content_w = match editor.config.wrap {
        CodeWrap::Viewport => code_w,
        CodeWrap::Column(_) => rt.max_line_width.max(code_w),
        CodeWrap::None => {
            if rt.max_line_width > code_w {
                rt.max_line_width + space_adv * Fixed::from_int(2)
            } else {
                code_w
            }
        }
    };
    let adjusted_viewport = Rect::new(viewport.x + gutter_w, viewport.y, code_w, viewport.h);
    Some((adjusted_viewport, content_w, content_h))
}

/// Compute the live clipped surface-space primary caret rect on demand (0-frame latency for
/// [`super::Popover::at_caret`] before paint has committed `TextInputCaret.rect`).
pub(crate) fn live_caret_rect(world: &World, entity: Entity) -> Option<Rect> {
    let editor = world.get::<CodeEditor>(entity)?;
    if !editor.usable_by(Some(world.id())) {
        return None;
    }
    editor.sync_runtime();
    let (rect, affine, projective) = crate::ui::geometry::widget_render_geometry(world, entity)?;
    let style = world.get::<crate::ui::Style>(entity);
    let viewport = crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
    let lh = style
        .map(|s| crate::ui::render_system::resolve_inherited_line_height(world, entity, s))
        .unwrap_or(Fixed::from_int(16))
        .max(Fixed::ONE);
    let is_tui = lh <= Fixed::ONE;
    let rt = editor.runtime.borrow();
    let space_adv = if is_tui {
        Fixed::ONE
    } else if rt.last_space_adv > Fixed::ZERO {
        rt.last_space_adv
    } else {
        (lh / Fixed::from_int(2)).max(Fixed::from_int(6))
    };
    let gutter_step = if is_tui {
        Fixed::ONE
    } else if rt.last_gutter_step > Fixed::ZERO {
        rt.last_gutter_step
    } else {
        space_adv.max(Fixed::from_int(6))
    };
    let line_count = editor.read(|doc| doc.line_count().max(1));
    let gutter_w =
        EditorRuntime::compute_gutter_width(&editor.config.gutter, line_count, gutter_step, is_tui);
    let code_x = viewport.x + gutter_w;
    let code_w = (viewport.w - gutter_w).max(Fixed::ONE);
    let code_rect = Rect::new(code_x, viewport.y, code_w, viewport.h);
    let wrap_w = editor.config.wrap.resolve_width(code_w, space_adv);

    let scroll = world
        .get::<ScrollOffset>(entity)
        .copied()
        .unwrap_or(rt.last_scroll);
    let scroll_x = if matches!(editor.config.wrap, CodeWrap::Viewport) {
        Fixed::ZERO
    } else {
        scroll.x.max(Fixed::ZERO)
    };
    let scroll_y = scroll.y.max(Fixed::ZERO);

    let cursor = rt.selections.primary().cursor;
    let (line_idx, rel_byte, sub_row, caret_x) = editor.read(|doc| {
        let pos = doc.floor_char_boundary(cursor);
        let l = doc.byte_to_line(pos);
        let lr = doc.line_range(l).unwrap_or(0..0);
        let rel = pos.saturating_sub(lr.start);
        let (sr, cx) = if let Some(cached) = rt.line_cache.find_valid(l) {
            cached.position_for_byte(rel)
        } else {
            estimate_position_for_byte(doc, l, rel, wrap_w, space_adv, editor.config.tab_size)
        };
        (l, rel, sr, cx)
    });
    let _ = rel_byte;
    let vrow = rt.visual_rows.line_to_visual_row(line_idx) + sub_row;
    let screen_cx = code_x + caret_x - scroll_x;
    let row_y = viewport.y + safe_mul_fixed(vrow, lh) - scroll_y;
    let caret_shape = world
        .get::<crate::ui::text_input::TextInputCaret>(entity)
        .map_or(crate::ui::text_input::CursorShape::Bar, |c| c.shape);
    let caret_w = match caret_shape {
        crate::ui::text_input::CursorShape::Block
        | crate::ui::text_input::CursorShape::Underline => space_adv,
        crate::ui::text_input::CursorShape::Bar => {
            if is_tui {
                Fixed::ONE
            } else {
                Fixed::from_int(2)
            }
        }
        crate::ui::text_input::CursorShape::Hidden => Fixed::ONE,
    };
    let local_caret = Rect::new(screen_cx, row_y, caret_w.max(Fixed::ONE), lh);
    let clipped = local_caret.intersect(&code_rect)?;
    crate::ui::geometry::transformed_clip_bounds(clipped, affine, projective)
}

/// Grapheme-, `CellWidth`-, tab-, and soft-wrap-aware `(sub_row, x)` fallback for lines that are
/// not currently in `LineCache`.
pub(crate) fn estimate_position_for_byte(
    doc: TextSlice<'_>,
    line: usize,
    rel_byte: usize,
    wrap_width: Option<Fixed>,
    space_adv: Fixed,
    tab_size: TabSize,
) -> (usize, Fixed) {
    let Some(range) = doc.line_range(line) else {
        return (0, Fixed::ZERO);
    };
    let slice = doc.slice(range);
    let mut owned = String::new();
    let text: &str = if let Some(s) = slice.as_str() {
        strip_line_ending(s)
    } else {
        for ch in slice.chunks() {
            owned.push_str(ch);
        }
        strip_line_ending(&owned)
    };
    let step_adv = space_adv.max(Fixed::ONE);
    let tab_step = match tab_size {
        TabSize::None => step_adv,
        TabSize::Spaces(n) => step_adv * Fixed::from_int(i32::from(n.get())),
        TabSize::Px(px) => px.max(Fixed::ONE),
    };
    let mut sub = 0usize;
    let mut x = Fixed::ZERO;
    let mut byte = 0usize;
    for g in textflow::unicode::graphemes(text) {
        if byte >= rel_byte {
            break;
        }
        let s = g.text;
        let adv = if s == "\t" {
            if tab_step > Fixed::ZERO {
                let rem = Fixed::from_bits(x.to_bits() % tab_step.to_bits().max(1));
                (tab_step - rem).max(Fixed::ONE)
            } else {
                step_adv
            }
        } else {
            step_adv * Fixed::from_int(i32::from(textflow::unicode::CellWidth::of(s).cols()).max(1))
        };
        if let Some(max_w) = wrap_width
            && x > Fixed::ZERO
            && x + adv > max_w
        {
            sub += 1;
            x = adv;
        } else {
            x += adv;
        }
        byte += s.len();
    }
    (sub, x)
}

/// Grapheme-, `CellWidth`-, tab-, and soft-wrap-aware hit-test fallback for lines that are not
/// currently in `LineCache`.
pub(crate) fn estimate_byte_for_subrow_x(
    doc: TextSlice<'_>,
    line: usize,
    target_sub: usize,
    target_x: Fixed,
    wrap_width: Option<Fixed>,
    space_adv: Fixed,
    tab_size: TabSize,
) -> usize {
    let Some(range) = doc.line_range(line) else {
        return doc.len();
    };
    let slice = doc.slice(range.clone());
    let mut owned = String::new();
    let text: &str = if let Some(s) = slice.as_str() {
        strip_line_ending(s)
    } else {
        for ch in slice.chunks() {
            owned.push_str(ch);
        }
        strip_line_ending(&owned)
    };
    let step_adv = space_adv.max(Fixed::ONE);
    let tab_step = match tab_size {
        TabSize::None => step_adv,
        TabSize::Spaces(n) => step_adv * Fixed::from_int(i32::from(n.get())),
        TabSize::Px(px) => px.max(Fixed::ONE),
    };
    let mut sub = 0usize;
    let mut x = Fixed::ZERO;
    let mut byte = 0usize;
    let mut last_on_target_start = 0usize;
    let mut saw_target = target_sub == 0;
    for g in textflow::unicode::graphemes(text) {
        let s = g.text;
        let adv = if s == "\t" {
            if tab_step > Fixed::ZERO {
                let rem = Fixed::from_bits(x.to_bits() % tab_step.to_bits().max(1));
                (tab_step - rem).max(Fixed::ONE)
            } else {
                step_adv
            }
        } else {
            step_adv * Fixed::from_int(i32::from(textflow::unicode::CellWidth::of(s).cols()).max(1))
        };
        if let Some(max_w) = wrap_width
            && x > Fixed::ZERO
            && x + adv > max_w
        {
            if sub == target_sub {
                // Do not return `byte` (which starts `target_sub + 1`); stay on last grapheme of `target_sub`.
                return (range.start + last_on_target_start).min(doc.len());
            }
            sub += 1;
            x = Fixed::ZERO;
            if sub == target_sub {
                saw_target = true;
                last_on_target_start = byte;
            }
        }
        if sub == target_sub {
            saw_target = true;
            last_on_target_start = byte;
            let mid = x + adv / Fixed::from_int(2);
            if target_x < mid {
                return (range.start + byte).min(doc.len());
            }
        }
        x += adv;
        byte += s.len();
    }
    if saw_target {
        (range.start + byte).min(doc.len())
    } else {
        (range.start + text.len()).min(doc.len())
    }
}

/// Saturating `rows * line_height` clamped safely within Q24.8 `Fixed` range (`<= Fixed::MAX / 2`).
#[inline]
pub(crate) fn safe_mul_fixed(rows: usize, lh: Fixed) -> Fixed {
    let max_bits = i64::from(Fixed::MAX.to_bits() / 2);
    let bits = (rows as i64).saturating_mul(i64::from(lh.to_bits()));
    Fixed::from_bits(bits.clamp(0, max_bits) as i32)
}

pub(crate) fn layout_style(
    world: &World,
    entity: Entity,
    layout: &mut crate::ui::layout::LayoutStyle,
) {
    if !world.has::<CodeEditor>(entity) {
        return;
    }
    if layout.width == Dimension::Auto && layout.grow == Fixed::ZERO {
        layout.width = Dimension::FULL;
    }
}

pub(crate) fn apply_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _effective: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if !world.has::<CodeEditor>(entity) {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style)
        .max(Fixed::ONE);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_height(lh * Fixed::from_int(8) + bw2);
}
