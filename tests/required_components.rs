use mirui::ecs::{StagedCommands, World};
use mirui::prelude::*;
use mirui::ui::{InteractionFeedback, ViewRegistry, widgets::Checkbox};
use std::cell::Cell;

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;

thread_local! {
    static DEFAULTS: Cell<usize> = const { Cell::new(0) };
}

#[component]
#[derive(Debug, PartialEq)]
struct Value(u8);

impl Default for Value {
    fn default() -> Self {
        DEFAULTS.set(DEFAULTS.get() + 1);
        Self(1)
    }
}

#[component]
#[requires(Value)]
#[derive(Default)]
struct Left;

#[component]
#[requires(Value)]
#[derive(Default)]
enum Right {
    #[default]
    Start,
}

#[component]
#[requires(Left, Right)]
#[derive(Default)]
struct Pair;

#[component]
#[requires(Back)]
#[derive(Default)]
struct Front;

#[component]
#[requires(Front)]
#[derive(Default)]
struct Back;

#[component]
#[requires(Checkbox)]
struct Toggle;

#[mirui::view(component = Left, name = "Left", priority = 81)]
fn custom() {}

fn defaults() -> usize {
    DEFAULTS.get()
}

#[test]
fn all_explicit_data_precedes_defaults_in_each_node() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let ids = app.compose(root, |cx| {
        [
            ui! { View () [Left, Value(4)] },
            ui! { View () [Value(4), Left] },
            ui! { Pair () [Value(4)] },
            cx.spawn((Left, Value(4))),
            cx.spawn((Value(4), Left)),
            cx.spawn((custom::bind(Left), (Right::Start, Value(4)))),
        ]
    });
    for id in ids {
        assert!(app.world.has::<Left>(id));
        assert_eq!(app.world.get::<Value>(id), Some(&Value(4)));
    }
    assert_eq!(defaults(), 0);
}

#[test]
fn missing_components_expand_once_across_shared_targets_and_cycles() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let (id, second) = app.compose(root, |cx| {
        let id = ui! { Pair () [Left, Left, Front] };
        (id, cx.spawn((Pair, Front)))
    });
    for node in [id, second] {
        assert!(app.world.has::<Left>(node));
        assert!(app.world.has::<Right>(node));
        assert!(app.world.has::<Back>(node));
        assert_eq!(app.world.get::<Value>(node), Some(&Value(1)));
    }
    assert_eq!(defaults(), 2);
}

#[test]
fn generated_data_selects_its_view_before_the_first_input_attachment() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let (first, second) = app.compose(root, |cx| {
        let first = ui! { View () [Toggle] };
        (first, cx.spawn(Toggle))
    });
    for id in [first, second] {
        assert!(app.world.has::<Checkbox>(id));
        assert!(app.world.has::<InteractionFeedback>(id));
    }
    let views = app.world.resource::<ViewRegistry>().unwrap();
    assert_eq!(views.iter().filter(|v| v.name() == "Checkbox").count(), 1);
}

#[test]
fn requirements_are_mount_defaults_without_ownership_or_per_frame_repair() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| {
        let id = cx.spawn(Value(7));
        cx.attach(id, Pair);
        cx.detach::<Pair>(id).unwrap();
        assert_eq!(cx.detach::<Value>(id), Some(Value(7)));
        cx.attach(id, Pair);
        id
    });
    app.step();
    assert!(app.world.has::<Left>(id));
    assert!(app.world.has::<Right>(id));
    assert!(!app.world.has::<Value>(id));
    app.compose(root, |cx| cx.attach(id, Left));
    assert_eq!(app.world.get::<Value>(id), Some(&Value(1)));
    assert_eq!(defaults(), 1);
}

#[test]
fn commands_resolve_each_insert_only_when_applied_to_a_live_target() {
    let mut app = App::headless(64, 40);
    let id = app.spawn_root().id();
    let dead = app.world.spawn_empty();
    app.world.despawn(dead);
    let mut batch = StagedCommands::begin();
    batch.commands().insert(id, Left);
    batch.commands().insert(id, Toggle);
    batch.discard();
    batch.commands().insert(dead, Left);
    batch.commands().insert(dead, Toggle);
    batch.commit(&mut app.world).unwrap();
    assert_eq!(defaults(), 0);
    assert!(
        !app.world
            .resource::<ViewRegistry>()
            .unwrap()
            .iter()
            .any(|v| v.name() == "Checkbox")
    );
    batch.commands().insert(id, Left);
    batch.commands().insert(id, Value(9));
    batch.commit_through(&mut app.world, 1).unwrap();
    assert_eq!(app.world.get::<Value>(id), Some(&Value(1)));
    batch.commit(&mut app.world).unwrap();
    assert_eq!(app.world.get::<Value>(id), Some(&Value(9)));
    assert_eq!(defaults(), 1);
}

#[test]
fn raw_ecs_insertion_is_data_only() {
    let mut world = World::new();
    let id = world.spawn((Pair, Toggle));
    world.insert(id, Left);
    assert!(!world.has::<Checkbox>(id));
    assert!(!world.has::<Value>(id));
    assert_eq!(defaults(), 0);
}

#[test]
fn resolving_an_existing_requirement_needs_no_scratch_allocations() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| cx.spawn(Pair));
    let mut batch = StagedCommands::begin();
    batch.commands().insert(id, Pair);
    batch.commit(&mut app.world).unwrap();
    let calls = tracking_allocator::tracked_allocations(|| {
        for _ in 0..100 {
            batch.commands().insert(id, Pair);
            batch.commit(&mut app.world).unwrap();
        }
    });
    assert_eq!(calls, 0);
    assert_eq!(defaults(), 1);
}

#[component]
#[requires(T)]
struct Needs<T: Component + Default>(std::marker::PhantomData<T>);

#[test]
fn generic_attachments_keep_their_component_type_and_plain_data_stays_plain() {
    struct Label(u8);
    fn mount<T: Component>(cx: &mut mirui::ui::UiScope<'_>, value: T) -> Entity {
        ui! { View () [Label(7), value] }
    }
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| {
        mount(cx, Needs::<Value>(std::marker::PhantomData))
    });
    assert_eq!(app.world.get::<Label>(id).unwrap().0, 7);
    assert_eq!(app.world.get::<Value>(id), Some(&Value(1)));
    assert_eq!(defaults(), 1);
}

#[test]
fn an_existing_raw_value_keeps_its_state_and_gains_its_behavior() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| ui! { View () });
    app.world.insert(
        id,
        Checkbox {
            checked: true,
            ..Default::default()
        },
    );
    app.compose(root, |cx| cx.attach(id, Toggle));
    assert!(app.world.get::<Checkbox>(id).unwrap().checked);
    assert!(app.world.has::<InteractionFeedback>(id));
}
