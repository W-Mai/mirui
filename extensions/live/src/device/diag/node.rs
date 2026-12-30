//! On-demand per-entity widget detail inspector (`QueryNode` / `NodeDetail`)
//! with zero per-request heap allocation using caller-owned scratch buffers.

use alloc::string::String;
use alloc::vec::Vec;

use mirui::app::{App, RendererFactory};
use mirui::core::i18n::I18n;
use mirui::ecs::{Entity, World};
use mirui::input::event::focus::FocusState;
use mirui::input::event::scroll::ScrollOffset;
use mirui::surface::Surface;
use mirui::types::{Fixed, Rect};
use mirui::ui::offscreen::NodeOpacity;
use mirui::ui::widgets::{Canvas, Text};
use mirui::ui::{
    Children, ComputedRect, FollowContour, IgnoreSafeArea, InteractionFeedback, InteractionState,
    NamedId, Parent, Style, UserState,
};

use crate::device::logs::prefix;
use crate::wire::{
    MAX_NODE_NAME_BYTES, MAX_NODE_TEXT_BYTES, NODE_FLAG_CLIP, NODE_FLAG_DISABLED,
    NODE_FLAG_FOCUSED, NODE_FLAG_FOLLOW_CONTOUR, NODE_FLAG_HOVERED, NODE_FLAG_IGNORE_SAFE_AREA,
    NODE_FLAG_PRESSED, NodeDetail, XrayRect,
};

/// Locate an alive `Entity` by its numeric `entity_id` starting from `root`,
/// reusing `walk_scratch` with zero heap allocation once warmed up.
fn find_entity_by_id(
    world: &World,
    root: Option<Entity>,
    target_id: u32,
    walk_scratch: &mut Vec<Entity>,
) -> Option<Entity> {
    walk_scratch.clear();
    if let Some(root) = root {
        walk_scratch.push(root);
        while let Some(entity) = walk_scratch.pop() {
            if entity.id == target_id {
                return Some(entity);
            }
            if let Some(children) = world.get::<Children>(entity) {
                for &child in children.0.iter().rev() {
                    walk_scratch.push(child);
                }
            }
        }
    }
    world
        .component_entities(core::any::TypeId::of::<ComputedRect>())
        .iter()
        .find(|&&entity| entity.id == target_id && world.is_alive(entity))
        .copied()
}

/// Populate a borrowed [`NodeDetail`] using caller-owned scratch buffers.
pub(super) fn inspect_node<'a, B: Surface, F: RendererFactory<B>>(
    app: &'a App<B, F>,
    entity_id: u32,
    text_scratch: &'a mut String,
    walk_scratch: &mut Vec<Entity>,
) -> Option<NodeDetail<'a>> {
    let world = &app.world;
    let entity = find_entity_by_id(world, app.root(), entity_id, walk_scratch)?;
    let parent_id = world.get::<Parent>(entity).map_or(0, |p| p.0.id);
    let rect = world
        .get::<ComputedRect>(entity)
        .map(|r| r.0)
        .unwrap_or_else(|| Rect::new(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO));

    let kind = if world.get::<Text>(entity).is_some() {
        1
    } else if world.get::<Canvas>(entity).is_some() {
        3
    } else if world.get::<InteractionFeedback>(entity).is_some() {
        2
    } else if world
        .get::<Children>(entity)
        .is_some_and(|c| !c.0.is_empty())
    {
        0
    } else {
        4
    };

    let named_id = world
        .get::<NamedId>(entity)
        .map_or("", |id| prefix(id.0.as_ref(), MAX_NODE_NAME_BYTES));

    let theme = app.theme();
    let (pad, border_radius, bg_rgba, clip) = world
        .get::<Style>(entity)
        .map(|s| {
            let p = &s.layout.padding;
            let pad = [
                p.top.resolve_or(rect.h, Fixed::ZERO).to_int().clamp(0, 255) as u8,
                p.right
                    .resolve_or(rect.w, Fixed::ZERO)
                    .to_int()
                    .clamp(0, 255) as u8,
                p.bottom
                    .resolve_or(rect.h, Fixed::ZERO)
                    .to_int()
                    .clamp(0, 255) as u8,
                p.left
                    .resolve_or(rect.w, Fixed::ZERO)
                    .to_int()
                    .clamp(0, 255) as u8,
            ];
            let br = s
                .border_radius
                .round()
                .to_int()
                .clamp(0, i32::from(u16::MAX)) as u16;
            let bg = s
                .bg_color
                .map(|c| {
                    let resolved = c.resolve(theme);
                    [resolved.r, resolved.g, resolved.b, resolved.a]
                })
                .unwrap_or([0, 0, 0, 0]);
            (pad, br, bg, s.clip_children)
        })
        .unwrap_or(([0; 4], 0, [0; 4], false));

    let opacity = world.get::<NodeOpacity>(entity).map_or(255, |o| o.0);
    let mut flags = 0u16;
    if clip {
        flags |= NODE_FLAG_CLIP;
    }
    if world.has::<IgnoreSafeArea>(entity) {
        flags |= NODE_FLAG_IGNORE_SAFE_AREA;
    }
    if world.has::<FollowContour>(entity) {
        flags |= NODE_FLAG_FOLLOW_CONTOUR;
    }
    match world.get::<InteractionState>(entity) {
        Some(InteractionState::Hovered) => flags |= NODE_FLAG_HOVERED,
        Some(InteractionState::Pressed) => flags |= NODE_FLAG_PRESSED,
        None => {}
    }
    if matches!(world.get::<UserState>(entity), Some(UserState::Disabled)) {
        flags |= NODE_FLAG_DISABLED;
    }
    if world
        .resource::<FocusState>()
        .is_some_and(|fs| fs.focused == Some(entity))
    {
        flags |= NODE_FLAG_FOCUSED;
    }

    let (scroll_x, scroll_y) = world
        .get::<ScrollOffset>(entity)
        .map(|s| {
            (
                s.x.round()
                    .to_int()
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                s.y.round()
                    .to_int()
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            )
        })
        .unwrap_or((0, 0));

    text_scratch.clear();
    if let Some(text) = world.get::<Text>(entity) {
        let resolved = text.resolve(world.resource::<I18n>());
        text_scratch.push_str(prefix(resolved.as_ref(), MAX_NODE_TEXT_BYTES));
    }

    Some(NodeDetail {
        entity_id: entity.id,
        parent_id,
        kind,
        named_id,
        rect: XrayRect {
            x: rect
                .x
                .to_int()
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            y: rect
                .y
                .to_int()
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            w: rect.w.to_int().clamp(0, i32::from(u16::MAX)) as u16,
            h: rect.h.to_int().clamp(0, i32::from(u16::MAX)) as u16,
        },
        pad,
        border_radius,
        bg_rgba,
        opacity,
        flags,
        scroll_x,
        scroll_y,
        text_snippet: text_scratch.as_str(),
    })
}
