//! Real ECS `ComputedRect` traversal for bidirectional hardware layout snapshots.

use alloc::vec;
use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::widgets::{Canvas, Text};
use mirui::ui::{Children, ComputedRect, InteractionFeedback, Style};

use crate::wire::{DeviceLayoutNode, XrayRect};

pub(super) fn collect_layout_nodes(world: &World, root: Entity, out: &mut Vec<DeviceLayoutNode>) {
    let mut stack = vec![(root, 0u32)];
    while let Some((entity, parent_id)) = stack.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            for &child in children.0.iter().rev() {
                stack.push((child, entity.id));
            }
        }
        if entity == root {
            continue;
        }
        let Some(rect) = world.get::<ComputedRect>(entity).map(|r| r.0) else {
            continue;
        };
        let pad = world
            .get::<Style>(entity)
            .map(|s| {
                let p = &s.layout.padding;
                [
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
                ]
            })
            .unwrap_or([0; 4]);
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
        out.push(DeviceLayoutNode {
            entity_id: entity.id,
            parent_id,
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
            kind,
        });
    }
}
