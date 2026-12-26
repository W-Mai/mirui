//! Shared zero-allocation cell-grid rendering and typography resolution helpers
//! used across cross-backend widgets (`Scrollbar`, `Divider`, `SplitPane`, `Table`,
//! `TreeGuides`, `Spinner`, `HelpBar`, `TabBar`).

use crate::ecs::Entity;
use crate::input::event::scroll::ScrollOffset;
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager, FontToken};
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::{Color, Fixed, Point, Rect, fixed::to_textflow};
use crate::ui::view::PaintCtx;
use crate::ui::{FontSize, Style};

/// Resolve the active paint font and effective line height without cloning `Font`
/// when the resolved font already matches the requested `ppem`.
pub(crate) fn with_paint_font<R>(
    fonts: Option<&FontManager>,
    paint: &mut PaintCtx<'_>,
    f: impl FnOnce(&mut PaintCtx<'_>, Option<&Font>, Fixed) -> R,
) -> R {
    let font_size = paint.typography().font_size;
    let handle = fonts.map(|manager| {
        let typography = paint.typography();
        let key = typography.font_stack.primary().cache_key();
        manager
            .resolve_registered(key)
            .unwrap_or_else(|| manager.fallback_value())
    });
    if let Some(handle) = handle {
        let base = handle.as_ref();
        let ppem = base.ppem_for(font_size);
        let lh = base.metrics(ppem).line_height.max(Fixed::ONE);
        if base.size == ppem {
            f(paint, Some(base), lh)
        } else {
            let mut sized = base.clone();
            sized.size = ppem;
            f(paint, Some(&sized), lh)
        }
    } else {
        let lh = Fixed::from_int(i32::from(font_size.unwrap_or(16))).max(Fixed::ONE);
        f(paint, None, lh)
    }
}

/// Resolve inherited line height inside `#[event]` / `#[system]` handlers without
/// cloning [`FontToken`] or [`Font`].
pub(crate) fn resolve_inherited_event_line_height<'a>(
    entity: Entity,
    parent_of: &impl Fn(Entity) -> Option<Entity>,
    style_of: &impl Fn(Entity) -> Option<&'a Style>,
    fonts: Option<&FontManager>,
) -> Fixed {
    let mut font_size = FontSize::Inherit;
    let mut token: Option<&'a FontToken> = None;
    let mut cur = Some(entity);
    let mut hops = 0u16;
    while let Some(e) = cur {
        if hops > 512 {
            break;
        }
        hops += 1;
        if let Some(s) = style_of(e) {
            if font_size == FontSize::Inherit && s.font_size != FontSize::Inherit {
                font_size = s.font_size;
            }
            if token.is_none() {
                if let Some(stack) = s.font_stack.as_ref() {
                    token = Some(stack.primary());
                }
            }
            if font_size != FontSize::Inherit && token.is_some() {
                break;
            }
        }
        cur = parent_of(e);
    }
    let resolved_size = match font_size {
        FontSize::Pixels(px) => Some(px.max(1)),
        FontSize::Inherit | FontSize::Native => None,
    };
    if let Some(manager) = fonts {
        let default = FontToken::Default;
        let key = token.unwrap_or(&default).cache_key();
        let font = manager
            .resolve_registered(key)
            .unwrap_or_else(|| manager.fallback_value());
        let ppem = font.ppem_for(resolved_size);
        font.metrics(ppem).line_height.max(Fixed::ONE)
    } else {
        Fixed::from_int(i32::from(resolved_size.unwrap_or(16))).max(Fixed::ONE)
    }
}

/// Map a surface-space `(screen_x, screen_y)` tap coordinate into `entity`'s
/// border-box local coordinates accounting for all ancestor [`ScrollOffset`]s.
pub(crate) fn tap_local_point(
    entity: Entity,
    rect: Rect,
    screen_x: Fixed,
    screen_y: Fixed,
    parent_of: &impl Fn(Entity) -> Option<Entity>,
    scroll_of: &impl Fn(Entity) -> Option<ScrollOffset>,
) -> (Fixed, Fixed) {
    let mut scroll_x = Fixed::ZERO;
    let mut scroll_y = Fixed::ZERO;
    let mut cur = parent_of(entity);
    let mut hops = 0u16;
    while let Some(p) = cur {
        if hops > 512 {
            break;
        }
        hops += 1;
        if let Some(off) = scroll_of(p) {
            scroll_x += off.x;
            scroll_y += off.y;
        }
        cur = parent_of(p);
    }
    (
        screen_x - (rect.x - scroll_x),
        screen_y - (rect.y - scroll_y),
    )
}

/// Emit a repeated single-character horizontal or vertical rule in 64-glyph stack chunks
/// (zero heap allocations). Returns `false` if `font` cannot map `ch`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_cell_glyph_strip(
    paint: &mut PaintCtx<'_>,
    font: &Font,
    origin: Point,
    horizontal: bool,
    cell_count: usize,
    ch: char,
    color: Color,
    clip: Option<Rect>,
) -> bool {
    let Some(glyph_id) = font.map_char(ch) else {
        return false;
    };
    if cell_count == 0 {
        return true;
    }
    const CHUNK: usize = 64;
    let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
    let mut buf = [blank; CHUNK];
    let mut drawn = 0usize;
    while drawn < cell_count {
        let n = (cell_count - drawn).min(CHUNK);
        for (i, slot) in buf[..n].iter_mut().enumerate() {
            let offset = to_textflow(Fixed::from_int(i as i32));
            let flow = if horizontal {
                FlowPoint { x: offset, y: 0 }
            } else {
                FlowPoint { x: 0, y: offset }
            };
            *slot = PositionedGlyph::new(glyph_id, flow);
        }
        let pos = if horizontal {
            Point::new(origin.x + Fixed::from_int(drawn as i32), origin.y)
        } else {
            Point::new(origin.x, origin.y + Fixed::from_int(drawn as i32))
        };
        let cmd = DrawCommand::GlyphRun {
            pos,
            transform: paint.transform(),
            glyphs: &buf[..n],
            font,
            color,
            style: GlyphStyle::PLAIN,
            opa: 255,
        };
        if let Some(clip_rect) = clip {
            paint.draw_clipped(&cmd, clip_rect);
        } else {
            paint.draw(&cmd);
        }
        drawn += n;
    }
    true
}
