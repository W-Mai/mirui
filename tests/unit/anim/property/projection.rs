use super::*;
use crate::anim::{SNAPPY, without_animation};
use crate::core::reactive::Signal;
use crate::prelude::*;
use crate::test_support::tracked_allocations;

#[crate::component]
#[derive(Default)]
pub struct AnimProbe<T: 'static> {
    #[property]
    pub yaw: T,
    #[cfg_attr(all(), cfg_attr(all(), property(layout)), doc = "Observed value.")]
    pub flag: bool,
    #[cfg(any())]
    #[property(transform)]
    absent: AbsentType,
}

type Probe = AnimProbe<i32>;
type FixedProbe = AnimProbe<Fixed>;

#[crate::compose]
fn projected(input: Signal<i32>) -> Entity {
    let smooth = animated!(SNAPPY, input.get());
    ui! {
        Column () {
            Probe (yaw: ${ smooth.get() }, flag: ${ smooth.get() > 15 })
            Probe (yaw: ${ smooth.get() }, flag: ${ smooth.get() > 15 })
        }
    }
}

fn tick(world: &mut World) {
    PropertyAnimationPool::advance(world);
    crate::ui::flush_bindings(world);
}

fn value(world: &World, root: Entity) -> i32 {
    let child = world.get::<crate::ui::Children>(root).unwrap().0[0];
    world.get::<AnimProbe<i32>>(child).unwrap().yaw
}

fn live(world: &World) -> usize {
    world
        .resource::<ProjectionValues<i32>>()
        .unwrap()
        .0
        .borrow()
        .iter()
        .flatten()
        .count()
}

#[test]
fn custom_animation_and_projection_retargets_allocate_nothing_after_warmup() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let target = Signal::new(10);
    let field = target.clone();
    let input = target.clone();
    let custom = app.compose(root, move |cx| {
        ui! {
            FixedProbe (yaw: ${ field.get() }, flag: ${ false }, animate: (yaw = SNAPPY))
        }
    });
    let display = app.compose(root, projected(input));
    let world = &mut app.world;
    assert_eq!(value(world, display), 10);
    assert_eq!(
        world.get::<AnimProbe<Fixed>>(custom).unwrap().yaw,
        Fixed::from_int(10)
    );
    target.set(50);
    crate::ui::flush_bindings(world);
    tick(world);
    assert!((11..50).contains(&value(world, display)));
    assert!(
        (Fixed::from_int(11)..Fixed::from_int(50))
            .contains(&world.get::<AnimProbe<Fixed>>(custom).unwrap().yaw)
    );
    let count = tracked_allocations(|| {
        for n in 0..40 {
            target.set(if n % 2 == 0 { 10 } else { 50 });
            crate::ui::flush_bindings(world);
            tick(world);
        }
        without_animation(|| target.set(70));
        crate::ui::flush_bindings(world);
    });
    assert_eq!(count, 0);
    assert_eq!(
        world.get::<AnimProbe<Fixed>>(custom).unwrap().yaw,
        Fixed::from_int(70)
    );
    assert_eq!(value(world, display), 70);
    assert!(
        !world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(custom)
    );
    crate::ui::retirement::despawn_subtree(world, display);
    assert_eq!(live(world), 0);
}

#[test]
fn cached_compose_pauses_while_hidden_and_snaps_on_show() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let target = Signal::new(10);
    let selected = Signal::new(true);
    let input = target.clone();
    let showing = selected.clone();
    let shell = app.compose(root, move |cx| {
        ui! {
            Column () {
                if ${ showing.get() } {
                    projected (input.clone())
                }
            }
        }
    });
    let row = app.world.get::<crate::ui::Children>(shell).unwrap().0[0];
    assert_eq!(value(&app.world, row), 10);
    selected.set(false);
    crate::ui::flush_bindings(&mut app.world);
    target.set(40);
    tick(&mut app.world);
    assert_eq!(value(&app.world, row), 10);
    selected.set(true);
    tick(&mut app.world);
    assert_eq!(value(&app.world, row), 40);
    assert_eq!(live(&app.world), 1);
    crate::ui::retirement::despawn_subtree(&mut app.world, shell);
    assert_eq!(live(&app.world), 0);
}

#[test]
fn dropping_owned_effects_retires_the_source_slot_and_active_track_immediately() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let source = Signal::new(10);
    let input = source.clone();
    let (old, effects) = reactive::with_owned_effects(|| {
        crate::ui::UiScope::new(&mut app.world, root).animated_value(SNAPPY, move || input.get())
    });
    source.set(50);
    tick(&mut app.world);
    let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
    assert!(pool.has_tracks_for(root));
    drop(effects);
    assert_eq!(live(&app.world), 0);
    assert!(
        !app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(root)
    );
    let current =
        crate::ui::UiScope::new(&mut app.world, root).animated_value(SNAPPY, move || source.get());
    assert_eq!(old.id.1, current.id.1);
    assert_ne!(old, current);
    assert_eq!(
        reactive::with_world_scope(&mut app.world, || current.get()),
        50
    );
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            reactive::with_world_scope(&mut app.world, || old.get())
        }))
        .is_err()
    );
}

#[test]
fn dynamic_match_and_walk_retire_projections_and_reuse_typed_slots() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let target = Signal::new(10);
    let selection = Signal::new(Some(0usize));
    let count = Signal::new(1usize);
    let choice = selection.clone();
    let length = count.clone();
    let match_input = target.clone();
    let walk_input = target.clone();
    app.compose(root, move |cx| {
        ui! {
            Column () {
                match ${ choice.get() } {
                    Some (_n) => {
                        projected (match_input.clone())
                    }
                    None => {
                        View ()
                    }
                }
                walk ${ 0..length.get() } with _index {
                    projected (walk_input.clone())
                }
            }
        }
    });
    let world = &mut app.world;
    assert_eq!(live(world), 2);
    for _ in 0..12 {
        target.set(target.get() + 30);
        tick(world);
        selection.set(None);
        count.set(0);
        tick(world);
        assert_eq!(live(world), 0);
        {
            let values = world
                .resource::<ProjectionValues<i32>>()
                .unwrap()
                .0
                .borrow();
            assert_eq!(values.len(), 2);
            assert!(values.iter().all(Option::is_none));
        }
        selection.set(Some(0));
        count.set(1);
        tick(world);
        assert_eq!(live(world), 2);
    }
}
