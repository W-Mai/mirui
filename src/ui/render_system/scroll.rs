use crate::ecs::{Component, Entity, World};
use crate::input::event::scroll::ScrollOffset;
use crate::types::{Fixed, Point, Rect, Transform, Transform3D};
use crate::ui::Style;
use crate::ui::dirty::RegionShift;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContourShiftAxis {
    Any,
    VerticalOnly,
    HorizontalOnly,
}

#[derive(Clone, Copy)]
pub(crate) struct PaintedScroll {
    pub offset: ScrollOffset,
    area: Rect,
    pub(super) full_area: Rect,
    parent: Option<Entity>,
    contour_axis: ContourShiftAxis,
    pub(super) reusable: bool,
}

impl Component for PaintedScroll {}

fn subtree_has_follow_contour(world: &World, root: Entity) -> bool {
    let screen_radius = world
        .resource::<crate::surface::ScreenRadiusSignal>()
        .map_or(
            Fixed::ZERO,
            crate::surface::ScreenRadiusSignal::get_untracked,
        );
    if !screen_radius.is_positive() {
        return false;
    }
    let Some(contours) = world.storage::<crate::ui::FollowContour>() else {
        return false;
    };
    if contours.is_empty() {
        return false;
    }
    if contours.contains(root) {
        return true;
    }
    if let Some(parents) = world.storage::<crate::ui::Parent>()
        && !parents.is_empty()
    {
        for (entity, _) in contours.iter() {
            let mut cur = entity;
            while let Some(parent) = parents.get(cur) {
                cur = parent.0;
                if cur == root {
                    return true;
                }
            }
        }
        return false;
    }
    // Synthetic trees without `Parent` components: bounded iterative walk over `Children`.
    let mut stack = [root; 16];
    let mut len = 1usize;
    let mut overflow = alloc::vec::Vec::new();
    while let Some(cur) = if let Some(e) = overflow.pop() {
        Some(e)
    } else if len > 0 {
        len -= 1;
        Some(stack[len])
    } else {
        None
    } {
        if let Some(children) = world.get::<crate::ui::Children>(cur) {
            for &child in &children.0 {
                if contours.contains(child) {
                    return true;
                }
                if len < stack.len() {
                    stack[len] = child;
                    len += 1;
                } else {
                    overflow.push(child);
                }
            }
        }
    }
    false
}

fn contour_straight_band(
    world: &World,
    entity: Entity,
    clipped: Rect,
) -> Option<(Rect, ContourShiftAxis)> {
    use crate::input::event::scroll::{ScrollAxis, ScrollConfig};
    use crate::surface::{
        DisplayContour, DisplayInfo, SafeAreaInsets, ScreenInsetsSignal, ScreenRadiusSignal,
    };

    let radius = world
        .resource::<ScreenRadiusSignal>()
        .map_or(Fixed::ZERO, ScreenRadiusSignal::get_untracked);
    if !radius.is_positive() {
        return Some((clipped, ContourShiftAxis::Any));
    }
    let info = world.resource::<DisplayInfo>()?;
    let bezel = world
        .resource::<ScreenInsetsSignal>()
        .map_or(SafeAreaInsets::ZERO, ScreenInsetsSignal::get_untracked)
        .clamp_non_negative();
    let vis_w =
        (Fixed::from_int(i32::from(info.width)) - bezel.left - bezel.right).max(Fixed::ZERO);
    let vis_h =
        (Fixed::from_int(i32::from(info.height)) - bezel.top - bezel.bottom).max(Fixed::ZERO);
    let contour = DisplayContour::new(vis_w, vis_h, radius);
    if !contour.is_rounded() {
        return Some((clipped, ContourShiftAxis::Any));
    }
    let r = contour.radius;
    let dir = world
        .get::<ScrollConfig>(entity)
        .map_or(ScrollAxis::Vertical, |cfg| cfg.direction);
    let clip_axis = |start: Fixed, extent: Fixed| -> Option<(Fixed, Fixed)> {
        let lo = start + r;
        let hi = start + extent - r;
        (hi > lo).then_some((lo, hi - lo))
    };
    let (clip_rect, axis) = match dir {
        ScrollAxis::Vertical => {
            let (y, h) = clip_axis(bezel.top, contour.height)?;
            (
                Rect {
                    x: clipped.x,
                    y,
                    w: clipped.w,
                    h,
                },
                ContourShiftAxis::VerticalOnly,
            )
        }
        ScrollAxis::Horizontal => {
            let (x, w) = clip_axis(bezel.left, contour.width)?;
            (
                Rect {
                    x,
                    y: clipped.y,
                    w,
                    h: clipped.h,
                },
                ContourShiftAxis::HorizontalOnly,
            )
        }
        ScrollAxis::Both => {
            let (x, w) = clip_axis(bezel.left, contour.width)?;
            let (y, h) = clip_axis(bezel.top, contour.height)?;
            (Rect { x, y, w, h }, ContourShiftAxis::Any)
        }
    };
    let band = clipped.intersect(&clip_rect)?;
    if band.w <= Fixed::ZERO || band.h <= Fixed::ZERO {
        return None;
    }
    Some((band, axis))
}

impl PaintedScroll {
    pub fn invalidate_all(world: &mut World) {
        world.for_each_stable::<Self>(|world, entity| {
            world.get_mut::<Self>(entity).unwrap().reusable = false;
        });
    }

    pub fn capture(
        world: &World,
        entity: Entity,
        rect: Rect,
        clip: Option<Rect>,
        affine: Transform,
        projective: Transform3D,
        parent: Option<Entity>,
    ) -> Option<Self> {
        let offset = *world.get::<ScrollOffset>(entity)?;
        let style = world.get::<Style>(entity);
        let content_area =
            crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
        let full_area = clip.map_or(content_area, |clip| {
            content_area.intersect(&clip).unwrap_or(Rect::ZERO)
        });
        let (area, contour_axis, contour_ok) = if subtree_has_follow_contour(world, entity) {
            match contour_straight_band(world, entity, full_area) {
                Some((band, axis)) => (band, axis, true),
                None => (full_area, ContourShiftAxis::Any, false),
            }
        } else {
            (full_area, ContourShiftAxis::Any, true)
        };
        Some(Self {
            offset,
            area,
            full_area,
            parent,
            contour_axis,
            reusable: contour_ok
                && affine.is_identity()
                && projective.is_identity()
                && !crate::ui::widgets::scrollbar::has_nontransferable_after_children(
                    world, entity,
                )
                && style.is_none_or(|style| {
                    crate::ui::effective_border_radius(world, entity, style) == Fixed::ZERO
                        && style.border_inset() == Fixed::ZERO
                        && crate::ui::style_view::entity_overlay_width(world, entity, style)
                            == Fixed::ZERO
                }),
        })
    }

    pub fn shift_from(
        self,
        painted: Self,
        carrier: Option<Point>,
        scale: Fixed,
    ) -> Option<RegionShift> {
        let carrier = carrier?;
        let moved_area = Rect {
            x: painted.area.x + carrier.x,
            y: painted.area.y + carrier.y,
            ..painted.area
        };
        if !self.reusable
            || !painted.reusable
            || self.parent != painted.parent
            || self.area != moved_area
            || self.contour_axis != painted.contour_axis
        {
            return None;
        }
        let dx = painted.offset.x - self.offset.x;
        let dy = painted.offset.y - self.offset.y;
        match self.contour_axis {
            ContourShiftAxis::Any => {}
            ContourShiftAxis::VerticalOnly if dx != Fixed::ZERO => return None,
            ContourShiftAxis::HorizontalOnly if dy != Fixed::ZERO => return None,
            _ => {}
        }
        let physical_x = dx * scale;
        let physical_y = dy * scale;
        if (dx == Fixed::ZERO && dy == Fixed::ZERO)
            || dx.abs() >= self.area.w
            || dy.abs() >= self.area.h
            || physical_x != Fixed::from_int(physical_x.trunc_to_int())
            || physical_y != Fixed::from_int(physical_y.trunc_to_int())
        {
            return None;
        }
        Some(RegionShift {
            area: painted.area,
            dx,
            dy,
        })
    }
}

pub(super) fn children_are_transferable(world: &World, entity: Entity) -> bool {
    crate::ui::offscreen::config(world, entity).is_none()
        && world
            .get::<crate::ui::NodeOpacity>(entity)
            .is_none_or(|opacity| opacity.0 == 255)
        && world.get::<Style>(entity).is_none_or(|style| {
            (!style.clip_children
                || crate::ui::effective_border_radius(world, entity, style) == Fixed::ZERO)
                && crate::ui::style_view::entity_overlay_width(world, entity, style) == Fixed::ZERO
        })
}

/// Project painted fragments through framebuffer transfers in execution order.
pub(crate) fn map_painted_damage(
    rect: Rect,
    shifts: &[RegionShift],
) -> crate::ui::dirty::RegionSet<{ super::DIRTY_REGION_CAPACITY }> {
    use crate::ui::dirty::{PaintCoverage, RegionSet};
    let mut current = RegionSet::new();
    let mut next = RegionSet::new();
    current.insert(rect);
    for shift in shifts {
        next.clear();
        for &rect in current.as_slice() {
            let Some(inside) = rect.intersect(&shift.area) else {
                next.insert(rect);
                continue;
            };
            for outside in PaintCoverage::frame(rect, inside).regions() {
                next.insert(outside);
            }
            if let Some(moved) = (Rect {
                x: inside.x + shift.dx,
                y: inside.y + shift.dy,
                ..inside
            })
            .intersect(&shift.area)
            {
                next.insert(moved);
            }
        }
        core::mem::swap(&mut current, &mut next);
    }
    current
}
pub(super) fn needs_tracking(world: &World) -> bool {
    // Removing an offset still requires retiring its last painted baseline.
    world.has_any_by_id(core::any::TypeId::of::<ScrollOffset>())
        || world.has_any_by_id(core::any::TypeId::of::<PaintedScroll>())
}

pub(crate) fn has_pending_scroll(world: &World) -> bool {
    world.storage::<ScrollOffset>().is_some_and(|offsets| {
        offsets.iter().any(|(entity, offset)| {
            world
                .get::<PaintedScroll>(entity)
                .is_some_and(|painted| painted.offset != *offset)
        })
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/render_system/scroll/damage_tests.rs"]
mod damage_tests;
