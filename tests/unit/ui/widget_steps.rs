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
