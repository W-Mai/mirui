use super::*;
use alloc::rc::Rc;
use core::cell::Cell;

use crate::anim::{BOUNCY, SNAPPY};
use crate::core::reactive::{
    BindingRole, Computed, Effect, Signal, active_transition_override, effect_with_role,
    flush_signal_dirty, with_world_scope,
};
use crate::ecs::World;
use crate::test_support::tracked_allocations;

#[test]
fn scopes_restore_after_unwind_and_allocate_nothing() {
    assert_eq!(
        tracked_allocations(|| {
            with_transition(SNAPPY, || {
                assert_eq!(
                    active_transition_override(),
                    TransitionOverride::override_with(SNAPPY)
                );
                without_animation(|| {
                    assert_eq!(active_transition_override(), TransitionOverride::Suppress)
                });
                assert_eq!(
                    active_transition_override(),
                    TransitionOverride::override_with(SNAPPY)
                );
            });
        }),
        0
    );
    let caught = std::panic::catch_unwind(|| without_animation(|| panic!("unwind scope")));
    assert!(caught.is_err());
    assert_eq!(active_transition_override(), TransitionOverride::Inherit);
}

#[test]
fn latest_scope_follows_dirty_computed_and_foreign_queue_then_chained_effect() {
    let mut owner = World::new();
    let mut foreign = World::new();
    let source = Signal::new(0);
    let relay = Signal::new(0);
    let a = source.clone();
    let computed = Computed::new(move || a.get() + 1);
    let sink = Rc::new(Cell::new((0, TransitionOverride::Inherit)));
    let record = Rc::clone(&sink);
    let read = relay.clone();
    let _sink = with_world_scope(&mut owner, || {
        Effect::new(move || {
            record.set((read.get(), active_transition_override()));
        })
    });
    let _relay = with_world_scope(&mut owner, || {
        Effect::new(move || relay.set(computed.get()))
    });
    with_transition(SNAPPY, || source.set(1));
    without_animation(|| source.set(2));
    flush_signal_dirty(&mut foreign);
    assert_eq!(sink.get(), (0, TransitionOverride::Inherit));
    flush_signal_dirty(&mut owner);
    assert_eq!(sink.get(), (3, TransitionOverride::Suppress));
    with_transition(BOUNCY, || source.set(3));
    source.set(4);
    flush_signal_dirty(&mut owner);
    assert_eq!(sink.get(), (5, TransitionOverride::Inherit));
}

#[test]
fn waking_a_display_effect_overwrites_its_queued_transition() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let source = Signal::new(0);
    let reader = source.clone();
    let seen = Rc::new(Cell::new(TransitionOverride::Inherit));
    let sink = Rc::clone(&seen);
    with_world_scope(&mut world, || {
        effect_with_role(entity, BindingRole::Display, move || {
            reader.get();
            sink.set(active_transition_override());
        });
    });
    with_transition(BOUNCY, || source.set(1));
    crate::ui::retained::wake_display(&world, entity);
    flush_signal_dirty(&mut world);
    assert_eq!(seen.get(), TransitionOverride::Suppress);
}
