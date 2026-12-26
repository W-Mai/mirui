use super::*;
use crate::test_support::tracked_allocations;

fn dummy(_: &mut World) -> Result<(), CommandError> {
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct DeferredMarker(u32);

impl Component for DeferredMarker {}

#[derive(Clone, Copy)]
struct DeferredTarget(super::super::Entity);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawRuns(u32);

fn framework_raw(world: &mut World) -> Result<(), CommandError> {
    let next = world.resource::<RawRuns>().map_or(1, |runs| runs.0 + 1);
    world.insert_resource(RawRuns(next));
    Ok(())
}

super::framework_system!(framework_raw, Normal, expect = [DeferredMarker]);

fn framework_raw_always(_world: &mut World) -> Result<(), CommandError> {
    Ok(())
}

super::framework_system!(framework_raw_always, PreRender);

fn replace_marker_after_return(
    world: &mut World,
    mut commands: DeferredCommands<'_>,
) -> Result<(), CommandError> {
    let entity = world.resource::<DeferredTarget>().unwrap().0;
    let before = world.get::<DeferredMarker>(entity).unwrap().0;
    commands.insert(entity, DeferredMarker(1));
    commands.insert(entity, DeferredMarker(2));
    assert_eq!(world.get::<DeferredMarker>(entity).unwrap().0, before);
    Ok(())
}

#[test]
fn scheduler_applies_deferred_commands_after_system_body() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, DeferredMarker(0));
    world.insert_resource(DeferredTarget(entity));

    let mut scheduler = SystemScheduler::new();
    scheduler.add(System::deferred(
        "replace-marker",
        100,
        replace_marker_after_return,
    ));
    scheduler.run_all(&mut world).unwrap();

    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(2))
    );
}

fn reject_before_submission(
    world: &mut World,
    commands: DeferredCommands<'_>,
) -> Result<(), CommandError> {
    replace_marker_after_return(world, commands)?;
    Err(CommandError::Busy)
}

#[test]
fn callback_failure_discards_unsubmitted_commands_and_reuses_storage() {
    let mut world = World::new();
    let entity = world.spawn(DeferredMarker(0));
    world.insert_resource(DeferredTarget(entity));
    let mut scheduler = SystemScheduler::new();
    scheduler.add(System::deferred("rejected", 100, reject_before_submission));
    let expected = SystemRunError {
        system: "rejected",
        cause: CommandError::Busy,
    };
    assert_eq!(scheduler.run_all(&mut world), Err(expected));
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(scheduler.run_all(&mut world), Err(expected));
        }),
        0
    );
    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(0))
    );
}

#[test]
fn framework_raw_descriptor_preserves_slot_and_expect_gate() {
    assert_eq!(
        framework_raw_always::system().priority,
        SystemSlot::PreRender.priority()
    );

    let mut world = World::new();
    let system = framework_raw::system();
    system.run_once(&mut world).unwrap();
    assert_eq!(world.resource::<RawRuns>(), None);

    let entity = world.spawn_empty();
    world.insert(entity, DeferredMarker(0));
    system.run_once(&mut world).unwrap();
    assert_eq!(world.resource::<RawRuns>(), Some(&RawRuns(1)));
}

#[test]
fn warmed_deferred_system_run_does_not_allocate() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, DeferredMarker(0));
    world.insert_resource(DeferredTarget(entity));

    let mut scheduler = SystemScheduler::new();
    scheduler.add(System::deferred(
        "replace-marker",
        100,
        replace_marker_after_return,
    ));
    scheduler.run_all(&mut world).unwrap();

    let allocations = tracked_allocations(|| scheduler.run_all(&mut world).unwrap());

    assert_eq!(allocations, 0);
    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(2))
    );
}

struct MarkerChanged;

impl crate::input::event::contract::Event for MarkerChanged {
    type Route = crate::input::event::contract::EntityNotification;
    type Source = crate::input::event::contract::WidgetSource<DeferredMarker>;
    type Options = ();
}

#[crate::system]
fn submit_marker(target: res!(DeferredTarget), commands: commands!()) {
    commands.insert(target.0, DeferredMarker(1));
    commands.emit_always(target.0, MarkerChanged);
    commands.insert(target.0, DeferredMarker(2));
}

fn failure_clock() -> u64 {
    use core::sync::atomic::{AtomicU64, Ordering};
    static TICKS: AtomicU64 = AtomicU64::new(0);
    TICKS.fetch_add(1_000, Ordering::Relaxed)
}

#[test]
fn submission_failure_stops_the_batch_preserves_updates_and_reuses_storage() {
    use crate::ecs::commands::CommandCommitError;
    use crate::input::event::emission::{flush_notifications, prepare_notifications};
    use crate::input::event::listeners::EventListeners;
    use crate::input::event::notification::NotificationCapacity;

    let mut world = World::new();
    let entity = world.spawn(DeferredMarker(0));
    world.insert_resource(DeferredTarget(entity));
    world.insert_resource(RawRuns(0));
    world.insert_resource(super::super::MonoClock::new(failure_clock));
    prepare_notifications(
        &mut world,
        NotificationCapacity {
            records: 1,
            payload_bytes: 0,
            payload_alignment: 1,
        },
    )
    .unwrap();
    let listeners = EventListeners::new(&mut world);
    let mut scheduler = SystemScheduler::new();
    scheduler.add(framework_raw::system());
    scheduler.add(submit_marker::system());
    scheduler.add(framework_raw_always::system());
    scheduler.run_all(&mut world).unwrap();
    assert!(scheduler.iter().all(|system| system.call_count == 1));

    let expected = SystemRunError {
        system: "submit_marker",
        cause: CommandError::Commit(CommandCommitError::RecordCapacity { available: 1 }),
    };
    assert_eq!(
        tracked_allocations(|| assert_eq!(scheduler.run_all(&mut world), Err(expected))),
        0
    );
    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(1))
    );
    assert_eq!(world.resource::<RawRuns>(), Some(&RawRuns(2)));
    let stats: Vec<_> = scheduler
        .iter()
        .map(|system| (system.last_us, system.total_us, system.call_count))
        .collect();
    assert_eq!(stats, [(1, 2, 2), (1, 2, 2), (0, 1, 1)]);

    assert_eq!(flush_notifications(&mut world, &listeners, 1), Some(Ok(1)));
    assert_eq!(
        tracked_allocations(|| scheduler.run_all(&mut world).unwrap()),
        0
    );
    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(2))
    );
    assert_eq!(flush_notifications(&mut world, &listeners, 1), Some(Ok(1)));
    assert_eq!(world.resource::<RawRuns>(), Some(&RawRuns(3)));
    assert_eq!(scheduler.iter().last().unwrap().call_count, 2);
}

#[test]
fn direct_execution_returns_submission_errors() {
    let mut world = World::new();
    let entity = world.spawn(DeferredMarker(0));
    world.insert_resource(DeferredTarget(entity));
    assert!(matches!(
        submit_marker::system().run_once(&mut world),
        Err(CommandError::Commit(
            super::super::CommandCommitError::MissingService { .. }
        ))
    ));
    assert_eq!(
        world.get::<DeferredMarker>(entity),
        Some(&DeferredMarker(1))
    );
}

#[test]
fn run_order_orders_ascending() {
    let mut s = SystemScheduler::new();
    s.add(System::new("late", 300, dummy));
    s.add(System::new("early", 100, dummy));
    s.add(System::new("mid", 200, dummy));
    let names: Vec<&str> = s.iter().map(|s| s.name).collect();
    assert_eq!(names, ["early", "mid", "late"]);
}

#[test]
fn expect_skips_system_when_no_entity_has_component() {
    struct Marker;
    impl Component for Marker {}
    struct Counter(u32);

    fn ticking(world: &mut World) -> Result<(), CommandError> {
        if let Some(c) = world.resource_mut::<Counter>() {
            c.0 += 1;
        }
        Ok(())
    }

    let mut world = World::new();
    world.insert_resource(Counter(0));

    let mut s = SystemScheduler::new();
    const METADATA: &[SystemAccess] = &[SystemAccess::expect_component::<Marker>()];
    // SAFETY: ticking only touches Counter; METADATA adds an expect gate.
    s.add(unsafe { System::new("ticking", 100, ticking).with_metadata(METADATA) });

    // No entity carries `Marker` → system must not run.
    s.run_all(&mut world).unwrap();
    assert_eq!(world.resource::<Counter>().unwrap().0, 0);

    // Spawn an entity with `Marker` → system runs.
    let e = world.spawn_empty();
    world.insert(e, Marker);
    s.run_all(&mut world).unwrap();
    assert_eq!(world.resource::<Counter>().unwrap().0, 1);

    // Despawn it → system stops running again.
    world.despawn(e);
    s.run_all(&mut world).unwrap();
    assert_eq!(world.resource::<Counter>().unwrap().0, 1);
}

#[test]
fn equal_run_order_preserves_insertion_order() {
    let mut s = SystemScheduler::new();
    s.add(System::new("a", 200, dummy));
    s.add(System::new("b", 200, dummy));
    s.add(System::new("c", 100, dummy));
    let names: Vec<&str> = s.iter().map(|s| s.name).collect();
    assert_eq!(names, ["c", "a", "b"]);
}

#[test]
fn system_slot_priorities_are_stable() {
    assert_eq!(SystemSlot::SimInput.priority(), 50);
    assert_eq!(SystemSlot::DeltaTime.priority(), 60);
    assert_eq!(SystemSlot::InteractionState.priority(), 80);
    assert_eq!(SystemSlot::Animation.priority(), 150);
    assert_eq!(SystemSlot::Timer.priority(), 150);
    assert_eq!(SystemSlot::ScrollInertia.priority(), 250);
    assert_eq!(SystemSlot::LazyList.priority(), 350);
    assert_eq!(SystemSlot::TabPages.priority(), 350);
    assert_eq!(SystemSlot::Normal.priority(), 500);
    assert_eq!(SystemSlot::PreRender.priority(), 700);
}

#[test]
fn system_slot_into_i32_returns_priority() {
    let p: i32 = SystemSlot::Animation.into();
    assert_eq!(p, 150);
}

/// Architecture invariant: every built-in plugin must have a 5-row
/// `**Inserts**` section (`resource`, `system`, `view`, `entity`, `hooks`)
/// in the docstring directly above the struct so callers can see every World
/// mutation without reading the source.
#[test]
fn plugins_declare_inserts_section() {
    let plugins = [
        ("audio", include_str!("../../../src/app/plugins/audio.rs")),
        (
            "auto_suspend",
            include_str!("../../../src/app/plugins/auto_suspend.rs"),
        ),
        ("budget", include_str!("../../../src/app/plugins/budget.rs")),
        (
            "cache_report",
            include_str!("../../../src/app/plugins/cache_report.rs"),
        ),
        (
            "fps_summary",
            include_str!("../../../src/app/plugins/fps_summary.rs"),
        ),
        (
            "gamepad",
            include_str!("../../../src/app/plugins/gamepad.rs"),
        ),
        (
            "image_resources",
            include_str!("../../../src/app/plugins/image_resources.rs"),
        ),
        (
            "input_feedback",
            include_str!("../../../src/app/plugins/input_feedback.rs"),
        ),
        (
            "keyboard_focus",
            include_str!("../../../src/app/plugins/keyboard_focus.rs"),
        ),
        ("keymap", include_str!("../../../src/app/plugins/keymap.rs")),
        (
            "perf_report",
            include_str!("../../../src/app/plugins/perf_report.rs"),
        ),
        (
            "persistence",
            include_str!("../../../src/core/persistence/mod.rs"),
        ),
        (
            "resources",
            include_str!("../../../src/app/plugins/resources.rs"),
        ),
        (
            "style_sheet",
            include_str!("../../../src/ui/style/classes.rs"),
        ),
    ];

    #[cfg(feature = "std")]
    {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/plugins");
        for entry in std::fs::read_dir(&dir).expect("read src/app/plugins") {
            let path = entry.expect("plugin entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("utf8 plugin file name");
            if stem == "mod" {
                continue;
            }
            assert!(
                plugins.iter().any(|(name, _)| *name == stem),
                "built-in plugin file src/app/plugins/{stem}.rs is not listed in plugins_declare_inserts_section"
            );
        }
    }

    for (name, src) in plugins {
        let Some((_, after)) = src.split_once("**Inserts**") else {
            panic!("plugin {name} missing **Inserts** doc section");
        };
        let block: alloc::vec::Vec<&str> = after
            .lines()
            .skip(1)
            .take_while(|line| line.trim_start().starts_with("///"))
            .collect();
        for row in [
            "- resource:",
            "- system:",
            "- view:",
            "- entity:",
            "- hooks:",
        ] {
            assert!(
                block.iter().any(|line| line.contains(row)),
                "plugin {name} **Inserts** section missing mandatory `{row}` row"
            );
        }
    }
}

#[test]
#[should_panic(expected = "conflicting access")]
fn scheduler_rejects_component_read_write_alias() {
    struct Marker;
    impl Component for Marker {}

    const METADATA: &[SystemAccess] = &[
        SystemAccess::read_component::<Marker>(),
        SystemAccess::write_component::<Marker>(),
    ];
    let mut scheduler = SystemScheduler::new();
    // SAFETY: deliberately invalid metadata exercises registration checks.
    scheduler.add(unsafe { System::new("alias", 100, dummy).with_metadata(METADATA) });
}

#[test]
#[should_panic(expected = "conflicting access")]
fn direct_run_validates_metadata() {
    struct Settings;

    const METADATA: &[SystemAccess] = &[
        SystemAccess::read_resource::<Settings>(),
        SystemAccess::write_resource::<Settings>(),
    ];
    let mut world = World::new();
    // SAFETY: deliberately invalid metadata exercises direct-run checks.
    unsafe { System::new("alias", 100, dummy).with_metadata(METADATA) }
        .run_once(&mut world)
        .unwrap();
}

#[test]
fn same_type_in_component_and_resource_domains_is_allowed() {
    struct Marker;
    impl Component for Marker {}

    const METADATA: &[SystemAccess] = &[
        SystemAccess::write_component::<Marker>(),
        SystemAccess::write_resource::<Marker>(),
    ];
    let mut scheduler = SystemScheduler::new();
    // SAFETY: dummy performs no access; the metadata is conservative.
    scheduler.add(unsafe { System::new("separate-domains", 100, dummy).with_metadata(METADATA) });
}

#[test]
#[should_panic(expected = "expect metadata after access metadata")]
fn expect_metadata_must_form_a_prefix() {
    struct Marker;
    impl Component for Marker {}

    const METADATA: &[SystemAccess] = &[
        SystemAccess::read_component::<Marker>(),
        SystemAccess::expect_component::<Marker>(),
    ];
    let mut scheduler = SystemScheduler::new();
    // SAFETY: deliberately invalid ordering exercises registration checks.
    scheduler.add(unsafe { System::new("bad-order", 100, dummy).with_metadata(METADATA) });
}
