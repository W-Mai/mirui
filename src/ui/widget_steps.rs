//! The steps of native widget construction as functions over the widget
//! entity, so dynamic modules build widgets in the order `ui!` does:
//! spawn, the builder steps, layout, component inserts, then
//! [`finish_widget_static`](super::construction::finish_widget_static).
//! Each step runs the [`WidgetBuilder`] step of the same name.

use alloc::string::String;

use crate::api::{ApiType, ApiValue, NativeAbi, NativeTrap};
use crate::ecs::{Entity, World};
use crate::render::font::FontToken;
use crate::render::path::{Path, PathCmd, PathId};
use crate::text::{PathAccessError, TextPath};
use crate::types::Fixed;
use crate::ui::FontSize;
use crate::ui::id::IdMap;
use crate::ui::layout::LayoutStyle;
use crate::ui::theme::ThemedColor;

use super::builder::WidgetBuilder;
use super::construction::{ReservedWidget, id_is_free, try_reserve_widget};

// A dynamic widget is built across several native calls. Keep only the
// nonempty rules until its last explicit insertion. Static recipes carry
// zero-sized type witnesses instead.
type Complete = fn(&mut World, Entity);

struct PendingRequirements(alloc::vec::Vec<(Entity, Complete)>);

pub(super) fn defer(world: &mut World, entity: Entity, complete: Complete) {
    if let Some(pending) = world.resource_mut::<PendingRequirements>() {
        pending.0.push((entity, complete));
    } else {
        world.insert_resource(PendingRequirements(alloc::vec![(entity, complete)]));
    }
}

/// Limit unfinished native insertions to the current widget construction.
/// A trap in a nested widget must leave the enclosing widget's rules intact.
#[doc(hidden)]
pub fn with_widget_requirements<R>(world: &mut World, build: impl FnOnce(&mut World) -> R) -> R {
    let start = world
        .resource::<PendingRequirements>()
        .map_or(0, |p| p.0.len());
    struct Scope<'a> {
        world: &'a mut World,
        start: usize,
    }
    impl Drop for Scope<'_> {
        fn drop(&mut self) {
            if let Some(pending) = self.world.resource_mut::<PendingRequirements>() {
                pending.0.truncate(self.start);
            }
        }
    }
    let scope = Scope { world, start };
    build(scope.world)
}

#[mirui::native(
    path = "__macro_support",
    check = "id_is_free(world, entity)",
    trap = DuplicateWidgetId,
    no_panic = "World::insert skips a dead entity, and the check rejects an id bound to another entity before IdMap::insert asserts it"
)]
pub fn finish_widget_static(world: &mut World, parent: Entity, entity: Entity) {
    complete_requirements(world, entity);
    super::construction::finish_widget_static(world, parent, entity);
}

/// Complete only the pending data, including on an already mounted entity.
#[doc(hidden)]
pub fn complete_requirements(world: &mut World, entity: Entity) {
    world.with_resource_box::<PendingRequirements, _>(|pending, world| {
        pending.0.retain(|&(target, complete)| {
            if target != entity {
                return true;
            }
            complete(world, entity);
            false
        });
    });
}

// A fresh allocation and an entity lookup have the same wire type. Only
// the former hands ownership to the caller.
pub struct NewWidget(Entity);

impl ApiType for NewWidget {
    const TY: mirui_schema::api::TyRef = Entity::TY;
    const SLOTS: usize = Entity::SLOTS;
}

impl ApiValue for NewWidget {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        Entity::read::<A>(cx, slots, base).map(Self)
    }

    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_new_widget(cx, self.0)?;
        Ok(())
    }
}

/// `WidgetBuilder::new`: a new widget entity, not yet attached to a parent.
#[mirui::native(path = "__macro_support::widget")]
pub fn spawn(world: &mut World) -> Result<NewWidget, NativeTrap> {
    let id = world
        .try_reserve_entity()
        .map_err(|_| NativeTrap::HeapBudget)?;
    try_reserve_widget(world, id).map_err(|_| NativeTrap::HeapBudget)?;
    Ok(NewWidget(WidgetBuilder::new(world).id()))
}

/// `ReservedWidget::new`: an entity registered under `name` in the
/// [`IdMap`] before its widget is built. Traps `MissingResource` without an
/// `IdMap` and `DuplicateWidgetId` when `name` is already bound.
#[mirui::native(
    path = "__macro_support::widget",
    check = "world.resource::<IdMap>().is_some()",
    trap = MissingResource,
    check = "world.resource::<IdMap>().is_some_and(|ids| ids.resolve(name.as_str()).is_none())",
    trap = DuplicateWidgetId
)]
pub fn reserve(world: &mut World, name: &str) -> Result<NewWidget, NativeTrap> {
    world
        .try_reserve_entity()
        .map_err(|_| NativeTrap::HeapBudget)?;
    world
        .resource_mut::<IdMap>()
        .ok_or(NativeTrap::MissingResource)?
        .try_reserve_name()
        .map_err(|_| NativeTrap::HeapBudget)?;
    let mut key = String::new();
    key.try_reserve_exact(name.len())
        .map_err(|_| NativeTrap::HeapBudget)?;
    key.push_str(name);
    Ok(NewWidget(ReservedWidget::new(world, key).entity()))
}

/// `ReservedWidget::build`: makes the reserved entity a widget.
#[mirui::native(path = "__macro_support::widget")]
pub fn build_reserved(world: &mut World, entity: Entity) -> Result<(), NativeTrap> {
    if !world.is_alive(entity) {
        return Err(NativeTrap::InvalidHandle);
    }
    try_reserve_widget(world, entity.id).map_err(|_| NativeTrap::HeapBudget)?;
    ReservedWidget::from_entity(entity).build(world);
    Ok(())
}

#[mirui::native(path = "__macro_support::widget")]
pub fn layout(world: &mut World, entity: Entity, layout: LayoutStyle) {
    WidgetBuilder::from_entity(world, entity).layout(layout);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn bg_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).bg_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border(
    world: &mut World,
    entity: Entity,
    color: impl Into<ThemedColor>,
    width: impl Into<Fixed>,
) {
    WidgetBuilder::from_entity(world, entity).border(color, width);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).border_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_width(world: &mut World, entity: Entity, width: impl Into<Fixed>) {
    WidgetBuilder::from_entity(world, entity).border_width(width);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_radius(world: &mut World, entity: Entity, radius: impl Into<Fixed>) {
    WidgetBuilder::from_entity(world, entity).border_radius(radius);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn clip_children(world: &mut World, entity: Entity, clip: bool) {
    WidgetBuilder::from_entity(world, entity).clip_children(clip);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn text_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).text_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn font(world: &mut World, entity: Entity, token: impl Into<FontToken>) {
    WidgetBuilder::from_entity(world, entity).font(token);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn font_size(world: &mut World, entity: Entity, size: impl Into<FontSize>) {
    WidgetBuilder::from_entity(world, entity).font_size(size);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn text_path(world: &mut World, entity: Entity, path: impl Into<TextPath>) {
    WidgetBuilder::from_entity(world, entity).text_path(path);
}

/// `cx.paths().insert_static(commands)` in a `#[compose]`: the path of the
/// constant `commands` in the path store.
#[mirui::native(path = "__macro_support::widget")]
pub fn insert_static_path(
    world: &mut World,
    commands: &'static [PathCmd],
) -> Result<PathId, PathAccessError> {
    world.paths().insert_static(commands)
}

/// `cx.paths().insert(path)` in a `#[compose]`: `path` in the path store,
/// where it can be edited.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "PathAccess::insert reports a missing or full store as an error"
)]
pub fn insert_path(world: &mut World, path: Path) -> Result<PathId, PathAccessError> {
    world.paths().insert(path)
}

/// The widget registered under `id` in the [`IdMap`], as `ui!` resolves an
/// `id` it refers to.
#[mirui::native(path = "__macro_support::widget")]
pub fn find_by_id(world: &World, id: &str) -> Option<Entity> {
    ReservedWidget::resolve(world, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::construction::CompleteComponent;
    use crate::ui::view::insert_component;

    #[test]
    fn rejected_widget_growth_keeps_the_tree_and_forward_references_reusable() {
        use crate::test_support::failing_allocations_after;
        use crate::ui::{Style, id::with_widget_batch};

        let mut world = World::new();
        world.insert_resource(IdMap::new());
        let root = spawn(&mut world).unwrap().0;
        for _ in 1..4 {
            let child = spawn(&mut world).unwrap().0;
            finish_widget_static(&mut world, root, child);
        }
        let count = world.live_entity_count();
        // Reserve the next id so a failure can only come from the widget columns.
        let next = world.try_reserve_entity().unwrap();
        let failed = failing_allocations_after(0, || spawn(&mut world));
        assert!(matches!(failed, Err(NativeTrap::HeapBudget)));
        assert_eq!(world.live_entity_count(), count);
        assert_eq!(world.try_reserve_entity().unwrap(), next);

        let failed = with_widget_batch(&mut world, root, |world| {
            let named = reserve(world, "card")?.0;
            assert_eq!(named.id, next);
            failing_allocations_after(0, || build_reserved(world, named))
        });
        assert_eq!(failed, Err(NativeTrap::HeapBudget));
        assert_eq!(world.live_entity_count(), count);
        assert_eq!(world.storage::<Style>().unwrap().len(), count);
        assert_eq!(ReservedWidget::resolve(&world, "card"), None);
        let retry = reserve(&mut world, "card").unwrap().0;
        build_reserved(&mut world, retry).unwrap();
        assert!(world.has::<Style>(retry));
    }

    #[crate::component(requires(Companion))]
    struct Source;

    #[derive(Default)]
    #[crate::component]
    struct Companion;

    #[test]
    fn nested_mounts_finish_their_own_rules_and_discard_unfinished_ones() {
        let mut world = World::new();
        let root = spawn(&mut world).unwrap().0;
        let outer = spawn(&mut world).unwrap().0;
        let inner = spawn(&mut world).unwrap().0;
        let failed = spawn(&mut world).unwrap().0;
        with_widget_requirements(&mut world, |world| {
            insert_component(world, outer, Source).__mirui_defer(world, outer);
            let rejected = with_widget_requirements(world, |world| {
                insert_component(world, failed, Source).__mirui_defer(world, failed);
                Err::<(), _>("rejected widget")
            });
            assert!(rejected.is_err());
            with_widget_requirements(world, |world| {
                insert_component(world, inner, Source).__mirui_defer(world, inner);
                finish_widget_static(world, root, inner);
            });
            assert!(world.has::<Companion>(inner));
            assert!(!world.has::<Companion>(outer));
            finish_widget_static(world, root, failed);
            assert!(!world.has::<Companion>(failed));
            finish_widget_static(world, root, outer);
        });
        assert!(world.has::<Companion>(outer));
        assert!(
            world
                .resource::<PendingRequirements>()
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_plain_widget_needs_no_buffer_and_cancelled_mounts_reuse_capacity() {
        let mut world = World::new();
        let root = spawn(&mut world).unwrap().0;
        let node = spawn(&mut world).unwrap().0;
        with_widget_requirements(&mut world, |world| {
            insert_component(world, node, Companion).__mirui_defer(world, node);
            finish_widget_static(world, root, node);
        });
        assert!(world.resource::<PendingRequirements>().is_none());
        let cancel = |world: &mut World| {
            with_widget_requirements(world, |world| {
                insert_component(world, node, Source).__mirui_defer(world, node);
            })
        };
        cancel(&mut world);
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                for _ in 0..100 {
                    cancel(&mut world);
                }
            }),
            0
        );
        assert!(
            world
                .resource::<PendingRequirements>()
                .unwrap()
                .0
                .is_empty()
        );
    }
}
