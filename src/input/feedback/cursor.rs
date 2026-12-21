use crate::ecs::{Entity, World};
use crate::input::event::PointerCursor;
use crate::input::event::hit_test::{geometry_revision, hit_test};
use crate::input::feedback::{
    CursorFeedbackMode, CursorVisual, InputFeedback, OverlayCursor, overlay_pair_at_tail,
    sync_overlay_root, write_overlay_layout,
};
use crate::render::command::DrawCommand;
use crate::types::{Color, Fixed, Rect};
use crate::ui::dirty::Dirty;
use crate::ui::layers::AppLayers;
use crate::ui::render_system::LastDirtyRegions;
use crate::ui::view::PaintCtx;
use crate::ui::{ComputedRect, IgnoreHitTest, Style, Widget};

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
    let target = AppLayers::render_root_in(world)
        .filter(|_| cursor.present)
        .and_then(|root| {
            world
                .resource::<crate::surface::DisplayInfo>()
                .and_then(|info| hit_test(world, root, cursor.x, cursor.y, info.width, info.height))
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

fn spawn_overlay_cursor(world: &mut World, initial_rect: Rect) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, OverlayCursor);
    world.insert(entity, IgnoreHitTest);
    world.insert(entity, Style::absolute_at(initial_rect));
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
    let render_root = AppLayers::render_root_in(world);
    let live_entity = feedback.cursor.entity.filter(|&e| world.is_alive(e));
    let live_rotary = feedback.rotary.entity.filter(|&e| world.is_alive(e));
    if !cursor.present && live_entity.is_none() {
        if feedback.cursor.entity.is_some() {
            feedback.cursor.entity = None;
            world.insert_resource(feedback);
        }
        return Ok(());
    }
    let attached = match (live_entity, render_root) {
        (Some(e), Some(root)) => overlay_pair_at_tail(world, root, live_rotary, Some(e)),
        _ => false,
    };
    let geom_rev = geometry_revision(world);
    // event_seq doesn't tick on Move events, so it can't gate this
    // whole system; compare the raw pointer fields and hit-test geometry
    // revision instead and skip the ~3 ms hit_test in `current_visual` when
    // nothing changed.
    //
    // The pointer-unchanged check alone misses two cases: content shifting
    // under a static pointer (scroll / RegionShift) or hit-test geometry
    // rebuilding (e.g. a modal opening on AppLayer::Top). Force recompute
    // whenever geometry_revision advances or layout motion occurred.
    if live_entity.is_some()
        && (render_root.is_none() || attached)
        && feedback.cursor.last_geometry_revision == geom_rev
        && feedback.cursor.current.present == cursor.present
        && feedback.cursor.current.x == cursor.x
        && feedback.cursor.current.y == cursor.y
        && feedback.cursor.current.down == cursor.down
        && !world_has_layout_motion(world)
    {
        return Ok(());
    }
    let visual = current_visual(world, cursor);
    let unchanged = live_entity.is_some()
        && (render_root.is_none() || attached)
        && feedback.cursor.last_event_seq == cursor.event_seq
        && feedback.cursor.current == visual;
    if unchanged {
        if feedback.cursor.last_geometry_revision != geom_rev {
            feedback.cursor.last_geometry_revision = geom_rev;
            world.insert_resource(feedback);
        }
        return Ok(());
    }

    feedback.cursor.current = visual;
    feedback.cursor.last_event_seq = cursor.event_seq;
    feedback.cursor.last_geometry_revision = geom_rev;
    let rect = entity_target_rect(&visual, feedback.cursor.mode);

    let entity = if let Some(e) = live_entity {
        write_overlay_layout(world, e, rect);
        world.insert_resource(feedback);
        if let Some(root) = render_root {
            sync_overlay_root(world, Some(root));
        }
        e
    } else {
        let Some(root) = render_root else {
            // Visual change recorded but root not ready; commit and bail.
            feedback.cursor.entity = None;
            world.insert_resource(feedback);
            return Ok(());
        };
        let e = spawn_overlay_cursor(world, rect);
        feedback.cursor.entity = Some(e);
        world.insert_resource(feedback);
        sync_overlay_root(world, Some(root));
        e
    };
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
