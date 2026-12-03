use crate::ecs::commands::{CommandError, DeferredCommands};
use crate::ecs::{Entity, World};

use super::{Children, IdMap, NamedId, Parent, WidgetRoot};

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

fn contains_active_root(world: &World, target: Entity) -> bool {
    let Some(WidgetRoot(mut current)) = world.resource::<WidgetRoot>().copied() else {
        return false;
    };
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

/// Move exiting siblings to the paint-order suffix, preserving both groups' order.
/// Returns the insertion point for new live children.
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
        .position(|&child| crate::anim::is_exiting(world, child))
    else {
        return len;
    };
    for index in live + 1..len {
        let child = world.get::<Children>(parent).unwrap().0[index];
        if !crate::anim::is_exiting(world, child) {
            world.get_mut::<Children>(parent).unwrap().0[live..=index].rotate_right(1);
            live += 1;
        }
    }
    live
}

pub fn order_keyed_children(
    world: &mut World,
    parent: Entity,
    roots: impl Iterator<Item = Entity> + Clone,
    contains: impl Fn(&Entity) -> bool,
) {
    let live = order_exiting_children(world, parent);
    let Some(children) = world.get::<Children>(parent) else {
        return;
    };
    let (prefix, exiting) = children.0.split_at(live);
    let live_roots = roots.clone().filter(|root| !exiting.contains(root));
    if let Some(siblings) = live.checked_sub(live_roots.clone().count())
        && prefix[siblings..].iter().copied().eq(live_roots)
        && !prefix[..siblings].iter().any(&contains)
    {
        return;
    }

    let children = &mut world.get_mut::<Children>(parent).unwrap().0;
    let exiting_count = children.len() - live;
    let mut index = 0;
    children.retain(|child| {
        let keep = index >= live || !contains(child);
        index += 1;
        keep
    });
    let exiting_end = children.len();
    let exiting_start = exiting_end - exiting_count;
    for root in roots {
        if !children[exiting_start..exiting_end].contains(&root) {
            children.push(root);
        }
    }
    children[exiting_start..].rotate_left(exiting_count);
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
mod tests;
