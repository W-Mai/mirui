//! Written order of reactive regions among their siblings.
//!
//! A region is a part of a parent's child list whose entities are created after
//! composition: the rows of a reactive `walk`, or a rebuilt `match` arm. Ranks
//! rise in written order, so the live children of a parent are sorted by rank
//! and a region's place is known even while it or its neighbors are empty.

use crate::ecs::{Entity, World};

use super::retirement::{is_retiring, order_exiting_children};
use super::{Children, Parent};

/// Rank of the children attached after the latest region of this parent.
struct SiblingSegment(u32);

/// Written position of a child. Children without one precede every region.
struct SiblingRank(u32);

#[derive(Clone, Copy)]
pub struct SiblingRegion(u32);

/// Written position of a child that belongs to no region.
#[derive(Clone, Copy)]
pub struct SiblingPosition(u32);

/// Position to give a widget that replaces `entity`, or is inserted before it.
pub fn written_position(world: &World, entity: Entity) -> SiblingPosition {
    // Regions have odd ranks; the segment before one is the rank below it.
    SiblingPosition(rank(world, entity) & !1)
}

pub fn set_written_position(world: &mut World, entity: Entity, position: SiblingPosition) {
    if rank(world, entity) != position.0 {
        world.insert(entity, SiblingRank(position.0));
    }
}

/// Reserve the next written position of `parent` for a region.
pub fn declare_sibling_region(world: &mut World, parent: Entity) -> SiblingRegion {
    let region = world
        .get::<SiblingSegment>(parent)
        .map_or(0, |segment| segment.0)
        + 1;
    world.insert(parent, SiblingSegment(region + 1));
    SiblingRegion(region)
}

/// Rank a child appended to `parent` in written order.
pub fn rank_attached_child(world: &mut World, parent: Entity, child: Entity) {
    if let Some(rank) = world.get::<SiblingSegment>(parent).map(|segment| segment.0) {
        world.insert(child, SiblingRank(rank));
    }
}

fn rank(world: &World, entity: Entity) -> u32 {
    world.get::<SiblingRank>(entity).map_or(0, |rank| rank.0)
}

/// Make `roots` the contiguous live children of `parent` at the position of
/// `region`. Roots that were despawned, moved away, or are retiring are skipped.
/// An already ordered child list is left untouched.
pub fn place_sibling_region(
    world: &mut World,
    parent: Entity,
    region: SiblingRegion,
    roots: impl Iterator<Item = Entity> + Clone,
) {
    let live = order_exiting_children(world, parent);
    let placeable = |world: &World, root: Entity| {
        world
            .get::<Parent>(root)
            .is_some_and(|owner| owner.0 == parent)
            && !is_retiring(world, root)
    };
    for root in roots.clone() {
        if placeable(world, root) && rank(world, root) != region.0 {
            world.insert(root, SiblingRank(region.0));
        }
    }

    let Some(children) = world.get::<Children>(parent) else {
        return;
    };
    let prefix = &children.0[..live];
    let mut next = prefix
        .iter()
        .position(|&child| rank(world, child) >= region.0)
        .unwrap_or(live);
    let in_place = roots
        .clone()
        .filter(|&root| placeable(world, root))
        .all(|root| {
            let matches = prefix.get(next) == Some(&root);
            next += 1;
            matches
        });
    if in_place
        && prefix
            .get(next..)
            .is_some_and(|rest| rest.iter().all(|&child| rank(world, child) > region.0))
    {
        return;
    }

    let mut children = core::mem::take(&mut world.get_mut::<Children>(parent).unwrap().0);
    let retiring = children.len() - live;
    let mut index = 0;
    children.retain(|&child| {
        let keep = index >= live || rank(world, child) != region.0;
        index += 1;
        keep
    });
    let at = children[..children.len() - retiring]
        .iter()
        .position(|&child| rank(world, child) > region.0)
        .unwrap_or(children.len() - retiring);
    let before = children.len();
    children.extend(roots.filter(|&root| placeable(world, root)));
    let added = children.len() - before;
    children[at..].rotate_right(added);
    world.get_mut::<Children>(parent).unwrap().0 = children;
}
