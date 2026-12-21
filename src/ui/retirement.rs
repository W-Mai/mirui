use crate::ecs::commands::{CommandError, DeferredCommands};
use crate::ecs::{Entity, World};

use super::{Children, IdMap, NamedId, Parent, WidgetRoot};

#[mirui::native(name = "retirement")]
impl DeferredCommands<'_> {
    /// Delete the target and its attached descendants after the callback returns. An active App root and its ancestors cannot be deleted.
    #[doc(hidden)]
    pub fn despawn(&mut self, entity: Entity) {
        self.apply_empty(entity, apply_despawn);
    }
}

fn apply_despawn(
    world: &mut World,
    target: Option<Entity>,
    _payload: *mut u8,
    _event: Option<&dyn core::any::Any>,
) -> Result<(), CommandError> {
    despawn_subtree(world, target.expect("despawn command target"));
    Ok(())
}

fn is_ancestor_or_self(world: &World, mut current: Entity, target: Entity) -> bool {
    for _ in 0..world.live_entity_count() {
        if current == target {
            return true;
        }
        let Some(parent) = world.get::<Parent>(current).map(|parent| parent.0) else {
            break;
        };
        if !world
            .get::<Children>(parent)
            .is_some_and(|children| children.0.contains(&current))
        {
            break;
        }
        current = parent;
    }
    false
}

fn contains_active_root(world: &World, target: Entity) -> bool {
    if let Some(layers) = world.resource::<super::layers::AppLayers>() {
        if let Some(stage) = layers.stage()
            && world.is_alive(stage)
            && is_ancestor_or_self(world, stage, target)
        {
            return true;
        }
        for (_, root) in layers.bottom_up() {
            if world.is_alive(root) && is_ancestor_or_self(world, root, target) {
                return true;
            }
        }
    }
    if let Some(WidgetRoot(root)) = world.resource::<WidgetRoot>().copied()
        && world.is_alive(root)
        && is_ancestor_or_self(world, root, target)
    {
        return true;
    }
    false
}

/// Retire a subtree after its exit transition, if one can run.
#[doc(hidden)]
pub fn retire_or_despawn_subtree(world: &mut World, entity: Entity) {
    retire_or_despawn_subtree_inner(world, entity, None);
}

/// Recheck a caller's subtree policy when an animated retirement completes.
#[doc(hidden)]
pub fn retire_or_despawn_subtree_if(
    world: &mut World,
    entity: Entity,
    guard: fn(&World, Entity) -> bool,
) {
    if guard(world, entity) {
        retire_or_despawn_subtree_inner(world, entity, Some(guard));
    }
}

fn retire_or_despawn_subtree_inner(
    world: &mut World,
    entity: Entity,
    guard: Option<fn(&World, Entity) -> bool>,
) {
    if contains_active_root(world, entity)
        || !crate::anim::begin_exit(world, entity, crate::anim::ExitCompletion::Despawn)
    {
        despawn_subtree(world, entity);
    } else if let Some(exiting) = world.get_mut::<crate::anim::Exiting>(entity) {
        exiting.despawn_guard = guard;
    }
}

/// Whether `entity` plays an exit transition that ends in its despawn.
pub(super) fn is_retiring(world: &World, entity: Entity) -> bool {
    crate::anim::is_exiting_for(world, entity, crate::anim::ExitCompletion::Despawn)
}

/// Move retiring siblings to the paint-order suffix, preserving both groups' order.
/// Exits that only hide a widget keep its written position.
/// Returns the end of the remaining children.
pub fn order_exiting_children(world: &mut World, parent: Entity) -> usize {
    let Some(children) = world.get::<Children>(parent) else {
        return 0;
    };
    let len = children.0.len();
    if world.component_count(core::any::TypeId::of::<crate::anim::Exiting>()) == 0 {
        return len;
    }
    let Some(mut live) = children
        .0
        .iter()
        .position(|&child| is_retiring(world, child))
    else {
        return len;
    };
    for index in live + 1..len {
        let child = world.get::<Children>(parent).unwrap().0[index];
        if !is_retiring(world, child) {
            world.get_mut::<Children>(parent).unwrap().0[live..=index].rotate_right(1);
            live += 1;
        }
    }
    live
}

pub(crate) fn isolate_subtree(world: &mut World, entity: Entity) {
    world.visit_attached_subtree(entity, |world, node| {
        crate::core::reactive::cleanup_effects_for(world, node);
        remove_named_id(world, node);
        world.remove::<super::layout_binding::LayoutBinding>(node);
        super::style::remove_class_membership(world, node);
    });
}

fn remove_named_id(world: &mut World, entity: Entity) {
    if let Some(name) = world.remove::<NamedId>(entity)
        && let Some(map) = world.resource_mut::<IdMap>()
        && map.get(name.as_str()) == Some(entity)
    {
        map.remove(name.as_str());
    }
}

pub fn despawn_subtree(world: &mut World, entity: Entity) {
    if !world.is_alive(entity) {
        return;
    }
    if contains_active_root(world, entity) {
        crate::warn!(target: "mirui::ui", "cannot despawn the active App root or its ancestors");
        return;
    }

    if let Some(parent) = world.get::<Parent>(entity).map(|parent| parent.0) {
        if let Some(children) = world.get_mut::<Children>(parent) {
            children.0.retain(|child| *child != entity);
        }
        world.invalidate(parent);
    }

    let mut current = entity;
    loop {
        let child = world
            .get_mut::<Children>(current)
            .and_then(|children| children.0.pop());
        if let Some(child) = child {
            if world
                .get::<Parent>(child)
                .is_some_and(|parent| parent.0 == current)
            {
                current = child;
            }
            continue;
        }

        let parent = world.get::<Parent>(current).map(|parent| parent.0);
        if let Some(anchor_meta) = world
            .get::<crate::api::__private::ComposeAnchor>(current)
            .copied()
            && let Some(anchors) =
                world.get_mut::<crate::api::__private::ComposeAnchors>(anchor_meta.parent)
        {
            anchors.0.retain(|&e| e != current);
            if anchors.0.is_empty() {
                world.remove::<crate::api::__private::ComposeAnchors>(anchor_meta.parent);
            }
        }
        if let Some(anchors) = world.remove::<crate::api::__private::ComposeAnchors>(current) {
            for anchor in anchors.0 {
                if world.is_alive(anchor) {
                    despawn_subtree(world, anchor);
                }
            }
        }
        world.invalidate_painted_coverage(current);
        remove_named_id(world, current);
        crate::core::reactive::cleanup_effects_for(world, current);
        crate::anim::PropertyAnimationPool::retire_entity(world, current);
        world.despawn(current);
        if current == entity {
            break;
        }
        current = parent.expect("attached child retains its parent until retirement");
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/retirement/tests.rs"]
mod tests;
