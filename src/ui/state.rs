use crate::ecs::{Entity, World};
use crate::input::event::hit_test::hit_test;
use crate::surface::DisplayInfo;
use crate::types::Fixed;
use crate::ui::dirty::Dirty;
use crate::ui::{IgnoreHitTest, InteractionFeedback, Parent, WidgetRoot};

/// Skip hover/press hit_test when PointerCursor hasn't moved since last
/// frame. Without this, idle frames pay a full hit_test walk twice per
/// frame for no result change.
#[derive(Clone, Copy, Default, PartialEq)]
struct PointerSnapshot {
    x: Fixed,
    y: Fixed,
    down: bool,
    raw_captured: bool,
    present: bool,
    hover_capable: bool,
    seq: u32,
    geometry_revision: u64,
}

#[derive(Default)]
struct HoverSnapshot(PointerSnapshot);
#[derive(Default)]
struct PressSnapshot {
    pointer: PointerSnapshot,
    target: Option<Entity>,
}

fn cursor_snapshot(world: &World) -> PointerSnapshot {
    let Some(cursor) = world.resource::<crate::input::event::PointerCursor>() else {
        return PointerSnapshot::default();
    };
    PointerSnapshot {
        x: cursor.x,
        y: cursor.y,
        down: cursor.down,
        raw_captured: crate::input::event::raw_pointer_capture_active(
            world,
            cursor.kind,
            cursor.id,
        ),
        present: cursor.present,
        hover_capable: cursor.hover_capable,
        seq: cursor.event_seq,
        geometry_revision: crate::input::event::hit_test::geometry_revision(world),
    }
}

/// User-set state. `Disabled` propagates to descendants; `Errored` is self-only.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserState {
    Disabled,
    Errored,
}

impl crate::ecs::Component for UserState {}

/// Driven by `hover_system` / `press_system`; user shouldn't write directly.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteractionState {
    Hovered,
    Pressed,
}

impl crate::ecs::Component for InteractionState {}

pub(crate) fn hover_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    let snap = cursor_snapshot(world);
    let last = world
        .resource::<HoverSnapshot>()
        .map(|s| s.0)
        .unwrap_or_default();
    if snap == last {
        return Ok(());
    }
    world.insert_resource(HoverSnapshot(snap));
    let new_hover = if snap.down || snap.raw_captured || !snap.present || !snap.hover_capable {
        None
    } else {
        compute_pointer_target(world, snap.x, snap.y)
    };
    swap_markers(
        world,
        new_hover,
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    Ok(())
}

crate::ecs::system::framework_system!(pub hover_system, InteractionState);

pub(crate) fn press_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    let snap = cursor_snapshot(world);
    let last = world
        .resource::<PressSnapshot>()
        .map(|s| s.pointer)
        .unwrap_or_default();
    if snap == last {
        return Ok(());
    }

    // Mid-drag: skip the ~1.4 ms hit_test while the pointer stays
    // inside the deepest Pressed entity's rect.
    if snap.present
        && snap.down
        && !snap.raw_captured
        && last.down
        && !last.raw_captured
        && snap.geometry_revision == last.geometry_revision
    {
        let prev_pressed: Option<Entity> = world
            .resource::<PressSnapshot>()
            .and_then(|snapshot| snapshot.target);
        if let Some(p) = prev_pressed
            && let Some(rect) = world.get::<crate::ui::ComputedRect>(p).map(|r| r.0)
            && snap.x >= rect.x
            && snap.x < rect.x + rect.w
            && snap.y >= rect.y
            && snap.y < rect.y + rect.h
        {
            world.insert_resource(PressSnapshot {
                pointer: snap,
                target: prev_pressed,
            });
            return Ok(());
        }
    }

    let new_pressed = if snap.present && snap.down && !snap.raw_captured {
        compute_pointer_target(world, snap.x, snap.y)
    } else {
        None
    };
    world.insert_resource(PressSnapshot {
        pointer: snap,
        target: new_pressed,
    });
    swap_markers(
        world,
        new_pressed,
        |s| matches!(s, InteractionState::Pressed),
        InteractionState::Pressed,
    );
    Ok(())
}

crate::ecs::system::framework_system!(pub press_system, InteractionState);

pub(crate) fn clear_hidden_interaction_states(world: &mut World) {
    loop {
        let stale = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, _)| {
                crate::ui::branch::is_hidden_in_tree(world, entity).then_some(entity)
            });
        let Some(entity) = stale else {
            break;
        };
        world.remove::<InteractionState>(entity);
    }
}

pub(crate) fn clear_active_interaction_states(world: &mut World) {
    loop {
        let target = world
            .query::<InteractionState>()
            .iter()
            .next()
            .map(|(entity, _)| entity);
        let Some(target) = target else {
            break;
        };
        world.remove::<InteractionState>(target);
        world.insert(target, Dirty);
    }
}

pub(crate) fn clear_subtree_interaction_states(world: &mut World, root: Entity) {
    loop {
        let entity = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, _)| {
                crate::ui::branch::is_in_subtree(world, root, entity).then_some(entity)
            });
        let Some(entity) = entity else {
            break;
        };
        world.remove::<InteractionState>(entity);
        world.insert(entity, Dirty);
    }
    if world
        .resource::<PressSnapshot>()
        .and_then(|snapshot| snapshot.target)
        .is_some_and(|entity| crate::ui::branch::is_in_subtree(world, root, entity))
    {
        world.resource_mut::<PressSnapshot>().unwrap().target = None;
    }
}

fn compute_pointer_target(
    world: &World,
    x: crate::types::Fixed,
    y: crate::types::Fixed,
) -> Option<Entity> {
    let root = world.resource::<WidgetRoot>().copied()?.0;
    let info = world.resource::<DisplayInfo>()?;
    hit_test(world, root, x, y, info.width, info.height)
}

fn on_hit_path(world: &World, target: Option<Entity>, candidate: Entity) -> bool {
    let mut current = target;
    while let Some(entity) = current {
        if entity == candidate {
            return true;
        }
        current = world.get::<Parent>(entity).map(|parent| parent.0);
    }
    false
}

fn swap_markers(
    world: &mut World,
    new_target: Option<Entity>,
    is_state: impl Fn(&InteractionState) -> bool,
    state: InteractionState,
) {
    loop {
        let stale = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, current)| {
                (is_state(current)
                    && (!on_hit_path(world, new_target, entity)
                        || world.get::<InteractionFeedback>(entity).is_none()
                        || world.get::<IgnoreHitTest>(entity).is_some()))
                .then_some(entity)
            });
        let Some(entity) = stale else {
            break;
        };
        world.remove::<InteractionState>(entity);
        world.insert(entity, Dirty);
    }

    let mut current = new_target;
    while let Some(entity) = current {
        let parent = world.get::<Parent>(entity).map(|parent| parent.0);
        if world.get::<InteractionFeedback>(entity).is_some()
            && world.get::<IgnoreHitTest>(entity).is_none()
            && !world.get::<InteractionState>(entity).is_some_and(&is_state)
        {
            world.insert(entity, state);
            world.insert(entity, Dirty);
        }
        current = parent;
    }
}

crate::types::wire_mirror!(UserState = mirui_schema::state::UserState { Disabled, Errored });
crate::types::wire_mirror!(
    InteractionState = mirui_schema::state::InteractionState { Hovered, Pressed }
);

#[cfg(test)]
#[path = "../../tests/unit/ui/state/tests.rs"]
mod tests;

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/ui/state/hover_press_e2e.rs"]
mod hover_press_e2e;
