//! Shared zero-allocation cell-grid rendering and typography resolution helpers
//! used across cross-backend widgets (`Scrollbar`, `Divider`, `SplitPane`, `Table`,
//! `TreeGuides`, `Spinner`, `HelpBar`, `TabBar`).

use crate::core::cache::Handle;
use crate::ecs::Entity;
use crate::input::event::scroll::ScrollOffset;
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager, FontStack, FontToken};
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

/// Chunk capacity for zero-allocation stack glyph runs.
///
/// [`draw_inline_text`] loops over arbitrarily long strings in chunks of this
/// size so text is never truncated.
pub(crate) const STACK_TEXT_CAPACITY: usize = 64;

const MAX_INLINE_FACES: usize = 8;

/// Resolve the effective line height for the current paint context.
pub(crate) fn paint_line_height(fonts: Option<&FontManager>, paint: &PaintCtx<'_>) -> Fixed {
    let typography = paint.typography();
    if let Some(manager) = fonts {
        let key = typography.font_stack.primary().cache_key();
        let font = manager
            .resolve_registered(key)
            .unwrap_or_else(|| manager.fallback_value());
        let ppem = font.ppem_for(typography.font_size);
        font.metrics(ppem).line_height.max(Fixed::ONE)
    } else {
        Fixed::from_int(i32::from(typography.font_size.unwrap_or(16))).max(Fixed::ONE)
    }
}

fn collect_stack_faces(
    manager: &FontManager,
    stack: Option<&FontStack>,
) -> ([Option<Handle<Font>>; MAX_INLINE_FACES], usize) {
    let mut faces: [Option<Handle<Font>>; MAX_INLINE_FACES] = [const { None }; MAX_INLINE_FACES];
    let mut count = 0usize;
    let mut push_unique = |handle: Handle<Font>| {
        if count >= MAX_INLINE_FACES {
            return;
        }
        let fid = handle.face_id();
        if faces[..count]
            .iter()
            .any(|existing| existing.as_ref().is_some_and(|f| f.face_id() == fid))
        {
            return;
        }
        faces[count] = Some(handle);
        count += 1;
    };
    if let Some(stack) = stack {
        for token in stack.iter() {
            push_unique(manager.resolve(token.cache_key()));
        }
    } else {
        push_unique(manager.resolve(FontToken::Default.cache_key()));
    }
    if let Some(found) = manager.resolve_registered(FontToken::FALLBACK.cache_key()) {
        push_unique(found);
    }
    push_unique(manager.fallback_value());
    (faces, count)
}

/// Walk the [`crate::ui::Parent`] chain starting at `entity` and return the
/// nearest explicitly authored [`FontStack`], without allocating.
pub(crate) fn resolve_inherited_font_stack(
    world: &crate::ecs::World,
    entity: Entity,
) -> Option<&FontStack> {
    let mut cur = Some(entity);
    let mut hops = 0u16;
    while let Some(e) = cur {
        if hops > 512 {
            break;
        }
        hops += 1;
        if let Some(style) = world.get::<Style>(e)
            && let Some(stack) = style.font_stack.as_ref()
        {
            return Some(stack);
        }
        cur = world.get::<crate::ui::Parent>(e).map(|p| p.0);
    }
    None
}

/// Walk the [`crate::ui::Parent`] chain starting at `entity` and return the
/// nearest explicitly authored [`FontSize`] (or [`FontSize::Inherit`]).
pub(crate) fn resolve_inherited_font_size(world: &crate::ecs::World, entity: Entity) -> FontSize {
    let mut cur = Some(entity);
    let mut hops = 0u16;
    while let Some(e) = cur {
        if hops > 512 {
            break;
        }
        hops += 1;
        if let Some(style) = world.get::<Style>(e)
            && style.font_size != FontSize::Inherit
        {
            return style.font_size;
        }
        cur = world.get::<crate::ui::Parent>(e).map(|p| p.0);
    }
    FontSize::Inherit
}

/// Synchronize `source`'s inherited `font_stack` and `font_size` onto an
/// overlay entity hosted on `AppLayer::Top`, mutating (and allocating) only
/// when the resolved values actually differ. Returns `true` if `overlay`'s
/// [`Style`] was updated.
pub(crate) fn sync_overlay_typography(
    world: &mut crate::ecs::World,
    source: Entity,
    overlay: Entity,
) -> bool {
    let desired_size = resolve_inherited_font_size(world, source);
    let (size_differs, stack_differs) = match world.get::<Style>(overlay) {
        Some(style) => (
            style.font_size != desired_size,
            style.font_stack.as_ref() != resolve_inherited_font_stack(world, source),
        ),
        None => return false,
    };
    if !size_differs && !stack_differs {
        return false;
    }
    let next_stack = if stack_differs {
        Some(resolve_inherited_font_stack(world, source).cloned())
    } else {
        None
    };
    if let Some(style) = world.get_mut::<Style>(overlay) {
        if size_differs {
            style.font_size = desired_size;
        }
        if let Some(stack) = next_stack {
            style.font_stack = stack;
        }
    }
    true
}

/// Synchronize a floating popup container's size, fill/border colors, inherited
/// typography, and visibility on `AppLayer::Top`. Returns `true` if any layout-
/// or style-affecting property changed and the popup requires invalidation.
pub(crate) fn sync_popup_box(
    world: &mut crate::ecs::World,
    owner: Entity,
    popup: Entity,
    width: Fixed,
    height: Fixed,
    bg_color: crate::ui::ThemedColor,
    border_color: crate::ui::ThemedColor,
) -> bool {
    let mut changed = false;
    let style_differs = world.get::<Style>(popup).is_some_and(|style| {
        style.layout.width != crate::types::Dimension::Px(width)
            || style.layout.height != crate::types::Dimension::Px(height)
            || style.bg_color != Some(bg_color)
            || style.border_color != Some(border_color)
    });
    if style_differs && let Some(style) = world.get_mut::<Style>(popup) {
        style.layout.width = crate::types::Dimension::Px(width);
        style.layout.height = crate::types::Dimension::Px(height);
        style.bg_color = Some(bg_color);
        style.border_color = Some(border_color);
        changed = true;
    }
    if sync_overlay_typography(world, owner, popup) {
        changed = true;
    }
    if world.has::<crate::ui::Hidden>(popup) {
        set_entity_hidden(world, popup, false);
        changed = true;
    }
    changed
}

#[inline]
fn resolve_char_in_faces(faces: &[Option<Handle<Font>>], ch: char) -> Option<(usize, GlyphId)> {
    for (idx, slot) in faces.iter().enumerate() {
        if let Some(face) = slot.as_ref()
            && let Some(gid) = face.map_char(ch)
        {
            return Some((idx, gid));
        }
    }
    faces[0]
        .as_ref()
        .and_then(|f| f.provider().notdef_glyph())
        .map(|gid| (0, gid))
}

#[inline]
fn char_advance(font: &Font, ppem: u16, ch: char, gid: GlyphId, is_tui: bool) -> Fixed {
    if is_tui {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        Fixed::from_int(textflow::unicode::display_width(s) as i32).max(Fixed::ONE)
    } else {
        font.glyph_advance(gid, ppem).unwrap_or(Fixed::ZERO)
    }
}

/// Measure an arbitrarily long single-line string using `FontStack` fallback
/// resolution with zero heap allocations and no 64-character truncation.
pub(crate) fn measure_inline_text(
    fonts: Option<&FontManager>,
    stack: Option<&FontStack>,
    font_size: Option<u16>,
    text: &str,
    is_tui: bool,
) -> Fixed {
    let Some(manager) = fonts else {
        return Fixed::from_int((text.chars().count() as i32).saturating_mul(7));
    };
    let (faces, count) = collect_stack_faces(manager, stack);
    if count == 0 {
        return Fixed::ZERO;
    }
    let mut pen_x = Fixed::ZERO;
    for ch in text.chars() {
        if let Some((face_idx, gid)) = resolve_char_in_faces(&faces[..count], ch)
            && let Some(face) = faces[face_idx].as_ref()
        {
            let ppem = face.ppem_for(font_size);
            pen_x += char_advance(face.as_ref(), ppem, ch, gid, is_tui);
        }
    }
    pen_x
}

fn emit_font_chunk(
    paint: &mut PaintCtx<'_>,
    base: &Font,
    font_size: Option<u16>,
    glyphs: &[PositionedGlyph],
    pos: Point,
    color: Color,
    clip: Rect,
) {
    if glyphs.is_empty() {
        return;
    }
    let ppem = base.ppem_for(font_size);
    if base.size == ppem {
        paint.draw_clipped(
            &DrawCommand::GlyphRun {
                pos,
                transform: paint.transform(),
                glyphs,
                font: base,
                color,
                style: GlyphStyle::PLAIN,
                opa: 255,
            },
            clip,
        );
    } else {
        let mut sized = base.clone();
        sized.size = ppem;
        paint.draw_clipped(
            &DrawCommand::GlyphRun {
                pos,
                transform: paint.transform(),
                glyphs,
                font: &sized,
                color,
                style: GlyphStyle::PLAIN,
                opa: 255,
            },
            clip,
        );
    }
}

/// Draw an arbitrarily long single-line string onto `paint` using chunked 64-glyph
/// stack buffers and full `FontStack` fallback resolution (zero heap allocations,
/// no 64-character truncation). Returns the total measured advance width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_inline_text(
    paint: &mut PaintCtx<'_>,
    fonts: Option<&FontManager>,
    text: &str,
    pos: Point,
    color: Color,
    clip: Rect,
    is_tui: bool,
) -> Fixed {
    let Some(manager) = fonts else {
        return Fixed::ZERO;
    };
    let (font_size, faces, count) = {
        let typography = paint.typography();
        let (faces, count) = collect_stack_faces(manager, Some(typography.font_stack));
        (typography.font_size, faces, count)
    };
    if count == 0 {
        return Fixed::ZERO;
    }
    let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
    let mut buf = [blank; STACK_TEXT_CAPACITY];
    let mut len = 0usize;
    let mut active_face = 0usize;
    let mut pen_x = Fixed::ZERO;
    let mut chunk_origin_x = Fixed::ZERO;

    for ch in text.chars() {
        let Some((face_idx, gid)) = resolve_char_in_faces(&faces[..count], ch) else {
            continue;
        };
        if len > 0 && (face_idx != active_face || len >= STACK_TEXT_CAPACITY) {
            if let Some(face) = faces[active_face].as_ref() {
                emit_font_chunk(
                    paint,
                    face.as_ref(),
                    font_size,
                    &buf[..len],
                    Point::new(pos.x + chunk_origin_x, pos.y),
                    color,
                    clip,
                );
            }
            len = 0;
            chunk_origin_x = pen_x;
        }
        if len == 0 {
            active_face = face_idx;
            chunk_origin_x = pen_x;
        }
        let local_x = pen_x - chunk_origin_x;
        buf[len] = PositionedGlyph::new(
            gid,
            FlowPoint {
                x: to_textflow(local_x),
                y: 0,
            },
        );
        len += 1;
        if let Some(face) = faces[face_idx].as_ref() {
            let ppem = face.ppem_for(font_size);
            pen_x += char_advance(face.as_ref(), ppem, ch, gid, is_tui);
        }
    }
    if len > 0
        && let Some(face) = faces[active_face].as_ref()
    {
        emit_font_chunk(
            paint,
            face.as_ref(),
            font_size,
            &buf[..len],
            Point::new(pos.x + chunk_origin_x, pos.y),
            color,
            clip,
        );
    }
    pen_x
}

/// Resolve the logical viewport rectangle from [`crate::surface::DisplayInfo`] or the live root.
pub(crate) fn viewport_rect(world: &crate::ecs::World) -> Rect {
    if let Some(info) = world.resource::<crate::surface::DisplayInfo>()
        && info.width > 0
        && info.height > 0
    {
        return Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(i32::from(info.width)),
            Fixed::from_int(i32::from(info.height)),
        );
    }
    if let Some(root) = crate::ui::layers::AppLayers::render_root_in(world)
        && let Some(rect) = world.get::<crate::ui::ComputedRect>(root)
        && rect.0.w > Fixed::ZERO
        && rect.0.h > Fixed::ZERO
    {
        return rect.0;
    }
    Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(800),
        Fixed::from_int(600),
    )
}

/// Resolve the overlay host root for popups (`Select`, `ContextMenu`, `Tooltip`, `ColorPicker`).
pub(crate) fn ensure_top_layer(world: &mut crate::ecs::World) -> Option<Entity> {
    use crate::ui::layers::{AppLayer, AppLayers};

    if let Some(top) = world
        .resource::<AppLayers>()
        .and_then(|layers| layers.get(AppLayer::Top))
        .filter(|&e| world.is_alive(e))
    {
        return Some(top);
    }

    if let Some(main) = world
        .resource::<AppLayers>()
        .and_then(|layers| layers.get(AppLayer::Main))
        .filter(|&e| world.is_alive(e))
    {
        return Some(main);
    }

    world
        .resource::<crate::ui::WidgetRoot>()
        .map(|r| r.0)
        .filter(|&r| world.is_alive(r))
}

/// Toggle [`crate::ui::Hidden`] on `entity` while keeping [`crate::ui::render_system::LayoutSnapshot`]
/// and hit-test geometry synchronized. Returns `true` if visibility actually changed.
pub(crate) fn set_entity_hidden(
    world: &mut crate::ecs::World,
    entity: Entity,
    hidden: bool,
) -> bool {
    if !world.is_alive(entity) {
        return false;
    }
    let was_hidden = world.has::<crate::ui::Hidden>(entity);
    if was_hidden == hidden {
        return false;
    }
    if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>() {
        snapshot.invalidate();
    }
    if hidden {
        world.invalidate_subtree_paint(entity);
        world.insert(entity, crate::ui::Hidden);
    } else {
        world.remove::<crate::ui::Hidden>(entity);
        world.mark_subtree_dirty(entity);
    }
    crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    world.invalidate(entity);
    true
}
