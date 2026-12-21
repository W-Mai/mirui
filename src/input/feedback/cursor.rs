use crate::ecs::{Entity, World};
use crate::input::event::PointerCursor;
use crate::input::event::hit_test::hit_test;
use crate::input::feedback::{
    CursorFeedbackMode, CursorVisual, InputFeedback, OverlayCursor, write_overlay_layout,
};
use crate::render::command::DrawCommand;
use crate::types::{Color, Fixed, Rect};
use crate::ui::dirty::Dirty;
use crate::ui::render_system::LastDirtyRegions;
use crate::ui::view::PaintCtx;
use crate::ui::{Children, ComputedRect, IgnoreHitTest, Parent, Style, Widget, WidgetRoot};

const PRIMARY: Color = Color::rgb(88, 166, 255);

fn cursor_dot_rect(visual: &CursorVisual) -> Rect {
    // Larger radius while pressed gives a tactile "swell" without changing colour.
    let r = Fixed::from_int(if visual.down { 5 } else { 4 });
    Rect {
        x: visual.x - r,
        y: visual.y - r,
        w: r * Fixed::from_int(2),
        h: r * Fixed::from_int(2),
    }
}

fn current_visual(world: &World, cursor: PointerCursor) -> CursorVisual {
    let target = world
        .resource::<WidgetRoot>()
        .copied()
        .filter(|_| cursor.present)
        .and_then(|root| {
            world
                .resource::<crate::surface::DisplayInfo>()
                .and_then(|info| {
                    hit_test(world, root.0, cursor.x, cursor.y, info.width, info.height)
                })
        });
    let target_rect = target.and_then(|e| world.get::<ComputedRect>(e).map(|r| r.0));
    CursorVisual {
        present: cursor.present,
        x: cursor.x,
        y: cursor.y,
        down: cursor.down,
        target,
        target_rect,
    }
}

fn entity_target_rect(visual: &CursorVisual, mode: CursorFeedbackMode) -> Rect {
    match mode {
        CursorFeedbackMode::Dot => cursor_dot_rect(visual),
        CursorFeedbackMode::MagneticRect => visual
            .target_rect
            .map(|r| {
                let pad = Fixed::from_int(3);
                Rect {
                    x: r.x - pad,
                    y: r.y - pad,
                    w: r.w + pad * Fixed::from_int(2),
                    h: r.h + pad * Fixed::from_int(2),
                }
            })
            .unwrap_or_else(|| cursor_dot_rect(visual)),
    }
}

fn spawn_overlay_cursor(world: &mut World, root: Entity, initial_rect: Rect) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, OverlayCursor);
    world.insert(entity, IgnoreHitTest);
    world.insert(entity, Style::absolute_at(initial_rect));
    world.insert(entity, Parent(root));
    if let Some(children) = world.get_mut::<Children>(root) {
        children.0.push(entity);
    } else {
        world.insert(root, Children(alloc::vec![entity]));
    }
    entity
}

fn world_has_layout_motion(world: &World) -> bool {
    let shifted = world
        .resource::<LastDirtyRegions>()
        .is_some_and(|r| !r.0.shifts.is_empty());
    let pending_scroll = crate::ui::render_system::has_pending_scroll(world);
    shifted || pending_scroll
}

pub(crate) fn cursor_feedback_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    let Some(mut feedback) = world.resource::<InputFeedback>().copied() else {
        return Ok(());
    };
    if !feedback.cursor.enabled {
        return Ok(());
    }
    let Some(cursor) = world.resource::<PointerCursor>().copied() else {
        return Ok(());
    };
    if !cursor.present && feedback.cursor.entity.is_none() {
        return Ok(());
    }
    // event_seq doesn't tick on Move events, so it can't gate this
    // whole system; compare the raw pointer fields instead and skip
    // the ~3 ms hit_test in `current_visual` when nothing changed.
    //
    // The pointer-unchanged check alone misses one case: cursor stays
    // put while content under it scrolls or otherwise moves. The
    // already-cached `target_rect` then references entities whose
    // `ComputedRect` shifted, leaving the magnetic overlay frozen on
    // a position that no longer corresponds to anything. Force
    // recompute when the previous frame moved entities (any
    // `RegionShift` published) or when scroll containers carry
    // an offset different from their painted position.
    if feedback.cursor.entity.is_some()
        && feedback.cursor.current.present == cursor.present
        && feedback.cursor.current.x == cursor.x
        && feedback.cursor.current.y == cursor.y
        && feedback.cursor.current.down == cursor.down
        && !world_has_layout_motion(world)
    {
        return Ok(());
    }
    let visual = current_visual(world, cursor);
    let unchanged =
        feedback.cursor.last_event_seq == cursor.event_seq && feedback.cursor.current == visual;
    if unchanged {
        return Ok(());
    }

    feedback.cursor.current = visual;
    feedback.cursor.last_event_seq = cursor.event_seq;
    let rect = entity_target_rect(&visual, feedback.cursor.mode);

    let entity = if let Some(e) = feedback.cursor.entity {
        write_overlay_layout(world, e, rect);
        e
    } else {
        let Some(root) = world.resource::<WidgetRoot>().copied() else {
            // Visual change recorded but root not ready; commit and bail.
            world.insert_resource(feedback);
            return Ok(());
        };
        let e = spawn_overlay_cursor(world, root.0, rect);
        feedback.cursor.entity = Some(e);
        e
    };
    world.insert_resource(feedback);
    world.insert(entity, Dirty);
    Ok(())
}

crate::ecs::system::framework_system!(pub cursor_feedback_system, Normal);

#[crate::view(component = OverlayCursor, name = "input_feedback_cursor", priority = 90)]
fn cursor_render(feedback: res!(optional InputFeedback), paint: paint!()) {
    let Some(feedback) = feedback else {
        return;
    };
    if !feedback.cursor.enabled {
        return;
    }
    paint.set_background_handled(true);
    if !feedback.cursor.current.present {
        return;
    }
    let rect = paint.rect();
    let corner = rect.h / Fixed::from_int(2);
    match feedback.cursor.mode {
        CursorFeedbackMode::Dot => {
            emit_fill(paint, rect, corner, 220);
        }
        CursorFeedbackMode::MagneticRect => {
            if feedback.cursor.current.target_rect.is_some() {
                let rounded = Fixed::from_int(8);
                emit_fill(paint, rect, rounded, 48);
                emit_border(paint, rect, rounded, 160);
            } else {
                emit_fill(paint, rect, corner, 220);
            }
        }
    }
}

fn emit_fill(paint: &mut PaintCtx<'_>, rect: Rect, radius: Fixed, opa: u8) {
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: PRIMARY,
        radius,
        opa,
    });
}

fn emit_border(paint: &mut PaintCtx<'_>, rect: Rect, radius: Fixed, opa: u8) {
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: PRIMARY,
        width: Fixed::ONE,
        radius,
        opa,
    });
}

pub use cursor_render::view;

#[cfg(test)]
#[path = "../../../tests/unit/input/feedback/cursor.rs"]
mod tests;
