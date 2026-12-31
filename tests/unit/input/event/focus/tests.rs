use super::super::{
    callback::NodeContext,
    gesture::{GestureEvent, Tap},
    runtime,
};
use super::*;
use crate::test_support::tracked_allocations;
use crate::types::Fixed;

#[derive(Default)]
struct Trace {
    entries: [Option<(Entity, FocusChanged)>; 16],
    len: usize,
    redirect: Option<Entity>,
    hide_on_gain: Option<Entity>,
}

#[crate::event]
fn changed(
    event: event!(FocusChanged),
    node: entity!(),
    trace: res!(mut Trace),
    focus: res!(mut FocusState),
) {
    let index = trace.len;
    trace.entries[index] = Some((node, *event));
    trace.len += 1;
    if !event.focused
        && let Some(next) = trace.redirect.take()
    {
        focus.focused = Some(next);
    }
}

fn setup() -> (World, [Entity; 3]) {
    let mut world = World::new();
    world.insert_resource(FocusState::default());
    world.insert_resource(Trace::default());
    let nodes = core::array::from_fn(|_| {
        let node = world.spawn_empty();
        world.insert(node, Focusable);
        runtime::install_entity(
            &mut world,
            node,
            FocusChanged::EVENT,
            changed::callback::<NodeContext>(),
        )
        .unwrap();
        node
    });
    (world, nodes)
}

fn select(world: &mut World, node: Option<Entity>) {
    world.resource_mut::<FocusState>().unwrap().focused = node;
    world.callback_completed();
}

fn take(world: &mut World) -> alloc::vec::Vec<(Entity, FocusChanged)> {
    let trace = world.resource_mut::<Trace>().unwrap();
    let result = trace.entries[..trace.len]
        .iter()
        .flatten()
        .copied()
        .collect();
    trace.len = 0;
    result
}

struct Targets(Entity, Entity);

#[crate::event]
fn fold_focus_writes(targets: res!(Targets), focus: res!(mut FocusState)) {
    focus.focused = Some(targets.0);
    focus.focused = None;
    focus.focused = Some(targets.1);
}

#[crate::system]
fn focus_first(targets: res!(Targets), focus: res!(mut FocusState)) {
    focus.focused = Some(targets.0);
}

#[crate::system]
fn focus_second(targets: res!(Targets), focus: res!(mut FocusState)) {
    focus.focused = Some(targets.1);
}

#[test]
fn author_callback_folds_local_writes_and_systems_keep_separate_transitions() {
    let (mut world, [a, b, _]) = setup();
    world.insert_resource(Targets(a, b));
    let callback = fold_focus_writes::callback::<Tap, NodeContext>()
        .prepare(&mut world, crate::ecs::CommandCapacity::new())
        .unwrap();
    callback
        .invoke(
            &mut world,
            &Tap {
                target: a,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            a,
        )
        .unwrap();
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(
        take(&mut world),
        alloc::vec![(
            b,
            FocusChanged {
                focused: true,
                related: None
            }
        )]
    );
    let mut systems = crate::ecs::system::SystemScheduler::new();
    systems.add(focus_first::system());
    systems.add(focus_second::system());
    assert_eq!(
        tracked_allocations(|| {
            systems.run_all(&mut world).unwrap();
            crate::ui::delivery::flush(&mut world).unwrap();
        }),
        0
    );
    assert_eq!(
        take(&mut world),
        alloc::vec![
            (
                b,
                FocusChanged {
                    focused: false,
                    related: Some(a)
                }
            ),
            (
                a,
                FocusChanged {
                    focused: true,
                    related: Some(b)
                }
            ),
            (
                a,
                FocusChanged {
                    focused: false,
                    related: Some(b)
                }
            ),
            (
                b,
                FocusChanged {
                    focused: true,
                    related: Some(a)
                }
            ),
        ]
    );
}

#[test]
fn transitions_preserve_each_commit_loss_before_gain_and_reentrant_redirect() {
    let (mut world, [a, b, c]) = setup();
    select(&mut world, Some(a));
    crate::ui::delivery::flush(&mut world).unwrap();
    take(&mut world);
    world.resource_mut::<Trace>().unwrap().redirect = Some(c);
    assert_eq!(
        tracked_allocations(|| {
            select(&mut world, Some(b));
            crate::ui::delivery::flush(&mut world).unwrap();
        }),
        0
    );
    assert_eq!(
        take(&mut world),
        alloc::vec![
            (
                a,
                FocusChanged {
                    focused: false,
                    related: Some(b)
                }
            ),
            (
                b,
                FocusChanged {
                    focused: true,
                    related: Some(a)
                }
            ),
            (
                b,
                FocusChanged {
                    focused: false,
                    related: Some(c)
                }
            ),
            (
                c,
                FocusChanged {
                    focused: true,
                    related: Some(b)
                }
            ),
        ]
    );
    assert_eq!(world.resource::<FocusState>().unwrap().focused, Some(c));
    select(&mut world, Some(a));
    select(&mut world, Some(c));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(take(&mut world).len(), 4);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
}

#[test]
fn hidden_and_destroyed_focus_clears_without_retargeting_reused_bindings() {
    let (mut world, [a, b, _]) = setup();
    select(&mut world, Some(a));
    crate::ui::delivery::flush(&mut world).unwrap();
    take(&mut world);
    world.insert(a, crate::ui::UserState::Disabled);
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    assert_eq!(
        take(&mut world),
        alloc::vec![(
            a,
            FocusChanged {
                focused: false,
                related: None
            }
        )]
    );
    let gate = crate::ui::retained::RetainedEffects::new(&mut world, |_, _| true);
    world.insert(b, gate);
    select(&mut world, Some(b));
    crate::ui::retained::retire(&mut world, b);
    crate::ui::delivery::flush(&mut world).unwrap();
    assert!(take(&mut world).is_empty());
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    world.despawn(a);
    select(&mut world, Some(a));
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
}

#[test]
fn first_listener_does_not_replay_existing_focus_and_overflow_is_not_retried() {
    let mut world = World::new();
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    world.insert_resource(FocusState { focused: Some(a) });
    world.insert_resource(Trace::default());
    runtime::configure(
        &mut world,
        super::super::EventCapacity::new()
            .notifications::<FocusChanged>(1)
            .flush_limit(4),
    )
    .unwrap();
    for node in [a, b] {
        runtime::install_entity(
            &mut world,
            node,
            FocusChanged::EVENT,
            changed::callback::<NodeContext>(),
        )
        .unwrap();
    }
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    select(&mut world, Some(b));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(
        take(&mut world),
        alloc::vec![(
            a,
            FocusChanged {
                focused: false,
                related: Some(b)
            }
        )]
    );
    assert_eq!(world.resource::<FocusState>().unwrap().focused, Some(b));
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
}

#[crate::event]
fn tapped(trace: res!(mut Trace)) {
    assert_eq!(trace.len, 1);
    assert!(trace.entries[0].unwrap().1.focused);
}

#[test]
fn tap_delivers_focus_before_authored_tap() {
    let (mut world, [a, _, _]) = setup();
    runtime::install_entity(
        &mut world,
        a,
        Tap::EVENT,
        tapped::callback::<Tap, NodeContext>(),
    )
    .unwrap();
    let event: GestureEvent = Tap {
        target: a,
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    }
    .into();
    crate::ui::delivery::dispatch_gesture(&mut world, &event, 0).unwrap();
    assert_eq!(world.resource::<Trace>().unwrap().len, 1);
}

#[crate::event]
fn unexpected_tap() {
    panic!("focus callback invalidated the tap target");
}

#[derive(Default)]
struct ActivationCount(usize);

#[crate::event]
fn activate(count: res!(mut ActivationCount)) {
    count.0 += 1;
}

fn tap(world: &mut World, target: Entity) {
    let event = Tap {
        target,
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    }
    .into();
    crate::ui::delivery::dispatch_gesture(world, &event, 0).unwrap();
}

#[test]
fn pointer_focus_uses_nearest_explicit_policy_without_blocking_activation() {
    let (mut world, [editor, child, parent]) = setup();
    world.insert(child, crate::ui::Parent(parent));
    world.insert(parent, PointerFocus::Preserve);
    world.insert_resource(ActivationCount::default());
    runtime::install_entity(
        &mut world,
        child,
        Tap::EVENT,
        activate::callback::<Tap, NodeContext>(),
    )
    .unwrap();
    select(&mut world, Some(editor));
    crate::ui::delivery::flush(&mut world).unwrap();
    take(&mut world);
    tap(&mut world, child);
    world.resource_mut::<ActivationCount>().unwrap().0 = 0;
    assert_eq!(tracked_allocations(|| tap(&mut world, child)), 0);
    assert_eq!(
        world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );
    assert!(take(&mut world).is_empty());
    assert_eq!(world.resource::<ActivationCount>().unwrap().0, 1);

    world.insert(child, PointerFocus::Automatic);
    tap(&mut world, child);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, Some(child));
    world.insert(child, PointerFocus::Preserve);
    world.insert(parent, PointerFocus::Automatic);
    select(&mut world, Some(editor));
    tap(&mut world, child);
    assert_eq!(
        world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );

    world.remove::<PointerFocus>(child);
    world.remove::<PointerFocus>(parent);
    world.remove::<Focusable>(child);
    tap(&mut world, child);
    assert_eq!(
        world.resource::<FocusState>().unwrap().focused,
        Some(parent)
    );
    world.remove::<Focusable>(parent);
    tap(&mut world, child);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    assert_eq!(world.resource::<ActivationCount>().unwrap().0, 5);
}

#[test]
fn preserving_pointer_focus_never_restores_an_invalid_or_cleared_target() {
    let (mut world, [editor, button, _]) = setup();
    world.insert(button, PointerFocus::Preserve);
    select(&mut world, Some(editor));
    world.insert(editor, crate::ui::Hidden);
    tap(&mut world, button);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    world.remove::<crate::ui::Hidden>(editor);
    tap(&mut world, button);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    select(&mut world, Some(editor));
    world.despawn(editor);
    tap(&mut world, button);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    select(&mut world, Some(button));
    select(&mut world, None);
    tap(&mut world, button);
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
}

#[crate::event]
fn hide_parent(event: event!(FocusChanged), trace: res!(mut Trace), commands: commands!()) {
    if event.focused
        && let Some(node) = trace.hide_on_gain.take()
    {
        commands.insert(node, crate::ui::Hidden);
    }
}

#[test]
fn focus_callback_hiding_an_ancestor_cancels_the_original_tap() {
    let (mut world, [a, parent, _]) = setup();
    world.insert(a, crate::ui::Parent(parent));
    world.resource_mut::<Trace>().unwrap().hide_on_gain = Some(parent);
    runtime::install_entity(
        &mut world,
        a,
        FocusChanged::EVENT,
        hide_parent::callback::<NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        &mut world,
        a,
        Tap::EVENT,
        unexpected_tap::callback::<Tap, NodeContext>(),
    )
    .unwrap();
    crate::ui::delivery::dispatch_gesture(
        &mut world,
        &Tap {
            target: a,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        }
        .into(),
        0,
    )
    .unwrap();
    assert_eq!(world.resource::<FocusState>().unwrap().focused, None);
    let events = take(&mut world);
    assert_eq!(events.len(), 2);
    assert!(events[0].1.focused);
    assert!(!events[1].1.focused);
}

fn spawn_focus_box(world: &mut World, parent: Entity, x: i32, y: i32, w: i32, h: i32) -> Entity {
    let entity = crate::ui::builder::WidgetBuilder::new(world)
        .layout(crate::ui::layout::LayoutStyle {
            position: crate::ui::layout::Position::Absolute,
            left: crate::types::Dimension::Px(Fixed::from_int(x)),
            top: crate::types::Dimension::Px(Fixed::from_int(y)),
            width: crate::types::Dimension::Px(Fixed::from_int(w)),
            height: crate::types::Dimension::Px(Fixed::from_int(h)),
            ..Default::default()
        })
        .id();
    world.insert(entity, Focusable);
    crate::ui::builder::WidgetBuilder::from_entity(world, parent).child(entity);
    entity
}

#[test]
fn spatial_navigation_moves_across_grid_and_prefers_adjacent_tall_sidebar() {
    let mut app = crate::app::App::headless(300, 240);
    let root = app.spawn_root().id();
    let tl = spawn_focus_box(&mut app.world, root, 0, 0, 40, 40);
    let tr = spawn_focus_box(&mut app.world, root, 60, 0, 40, 40);
    let bl = spawn_focus_box(&mut app.world, root, 0, 60, 40, 40);
    let br = spawn_focus_box(&mut app.world, root, 60, 60, 40, 40);
    let sidebar = spawn_focus_box(&mut app.world, root, 110, 0, 40, 200);
    let far_card = spawn_focus_box(&mut app.world, root, 180, 0, 40, 40);
    app.step();

    // Entering with no current focus picks top-left reading order.
    assert_eq!(move_focus(&mut app.world, FocusDirection::Right), Some(tl));
    assert_eq!(move_focus(&mut app.world, FocusDirection::Right), Some(tr));
    // Adjacent tall sidebar (gap 10, center y=100) beats distant aligned card (gap 80, center y=20).
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Right),
        Some(sidebar)
    );
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Right),
        Some(far_card)
    );
    assert_eq!(move_focus(&mut app.world, FocusDirection::Right), None);

    // Move back and navigate down/left/up on the 2x2 grid.
    assert!(focus_entity(&mut app.world, tl));
    assert_eq!(move_focus(&mut app.world, FocusDirection::Down), Some(bl));
    assert_eq!(move_focus(&mut app.world, FocusDirection::Right), Some(br));
    assert_eq!(move_focus(&mut app.world, FocusDirection::Up), Some(tr));
    assert_eq!(move_focus(&mut app.world, FocusDirection::Left), Some(tl));
}

#[test]
fn spatial_navigation_skips_hidden_and_disabled_nodes() {
    let mut app = crate::app::App::headless(240, 100);
    let root = app.spawn_root().id();
    let left = spawn_focus_box(&mut app.world, root, 0, 10, 40, 40);
    let hidden_mid = spawn_focus_box(&mut app.world, root, 50, 10, 40, 40);
    let disabled_mid = spawn_focus_box(&mut app.world, root, 100, 10, 40, 40);
    let right = spawn_focus_box(&mut app.world, root, 150, 10, 40, 40);
    app.world.insert(hidden_mid, crate::ui::Hidden);
    app.world
        .insert(disabled_mid, crate::ui::UserState::Disabled);
    app.step();

    assert!(focus_entity(&mut app.world, left));
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Right),
        Some(right)
    );
    assert!(!focus_entity(&mut app.world, disabled_mid));
    assert!(!focus_entity(&mut app.world, hidden_mid));
}

#[test]
fn focus_scope_trap_on_top_layer_confines_navigation_and_auto_enters_initial() {
    let mut app = crate::app::App::headless(240, 160);
    let main = app.spawn_root().id();
    let bg_left = spawn_focus_box(&mut app.world, main, 10, 10, 40, 40);
    let bg_right = spawn_focus_box(&mut app.world, main, 180, 10, 40, 40);

    let top = app.spawn_top_layer().id();
    let modal = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(crate::ui::layout::LayoutStyle {
            position: crate::ui::layout::Position::Absolute,
            left: crate::types::Dimension::Px(Fixed::from_int(60)),
            top: crate::types::Dimension::Px(Fixed::from_int(40)),
            width: crate::types::Dimension::Px(Fixed::from_int(110)),
            height: crate::types::Dimension::Px(Fixed::from_int(60)),
            ..Default::default()
        })
        .id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(modal);
    let modal_cancel = spawn_focus_box(&mut app.world, modal, 0, 10, 40, 40);
    let modal_ok = spawn_focus_box(&mut app.world, modal, 50, 10, 40, 40);
    app.world
        .insert(modal, FocusScope::modal().with_initial(modal_ok));

    // Focus starts on Main before flush; once modal trap is observed, focus moves to modal_ok.
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(bg_left);
    app.step();

    assert_eq!(active_focus_trap(&app.world), Some(modal));
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(modal_ok)
    );
    // Out-of-trap entity cannot be focused while trap is active.
    assert!(!focus_entity(&mut app.world, bg_right));
    // Moving right from modal_ok cannot escape to bg_right!
    assert_eq!(move_focus(&mut app.world, FocusDirection::Right), None);
    // Moving left reaches modal_cancel; moving left again cannot escape to bg_left!
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Left),
        Some(modal_cancel)
    );
    assert_eq!(move_focus(&mut app.world, FocusDirection::Left), None);
    // focus_next wraps strictly inside the trap.
    assert_eq!(focus_next(&mut app.world), Some(modal_ok));
    assert_eq!(focus_next(&mut app.world), Some(modal_cancel));
    assert_eq!(focus_prev(&mut app.world), Some(modal_ok));

    // Hiding the modal releases the trap so Main focusables become reachable again.
    app.world.insert(modal, crate::ui::Hidden);
    app.step();
    assert_eq!(active_focus_trap(&app.world), None);
    assert!(focus_entity(&mut app.world, bg_left));
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Right),
        Some(bg_right)
    );
}

#[derive(Clone, Copy)]
struct NavRequest(FocusDirection);

#[crate::system]
fn drive_focus_nav(req: res!(NavRequest), commands: commands!()) {
    commands.move_focus(req.0);
}

#[crate::event]
fn drive_focus_nav_event(req: res!(NavRequest), commands: commands!()) {
    commands.move_focus(req.0);
}

#[test]
fn focus_navigation_and_deferred_commands_zero_alloc() {
    let mut app = crate::app::App::headless(200, 80);
    let root = app.spawn_root().id();
    let a = spawn_focus_box(&mut app.world, root, 0, 10, 40, 40);
    let b = spawn_focus_box(&mut app.world, root, 60, 10, 40, 40);
    let c = spawn_focus_box(&mut app.world, root, 120, 10, 40, 40);
    app.step(); // Initial layout computes ComputedRect for a, b, c.
    app.world.insert_resource(NavRequest(FocusDirection::Right));
    app.add_system(drive_focus_nav::system());
    assert!(focus_entity(&mut app.world, a));
    app.step();
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, Some(b));
    app.step();
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, Some(c));

    // Verify CommandCapacity::focus prepares and runs a deferred focus callback cleanly.
    let prepared = drive_focus_nav_event::callback::<Tap, NodeContext>()
        .prepare(&mut app.world, crate::ecs::CommandCapacity::new().focus(2))
        .unwrap();
    app.world.insert_resource(NavRequest(FocusDirection::Left));
    prepared
        .invoke(
            &mut app.world,
            &Tap {
                target: c,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            c,
        )
        .unwrap();
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, Some(b));

    // Warmup done — verify 0 heap allocations during steady-state spatial & Tab nav.
    let allocs = tracked_allocations(|| {
        assert_eq!(move_focus(&mut app.world, FocusDirection::Left), Some(a));
        assert_eq!(move_focus(&mut app.world, FocusDirection::Right), Some(b));
        assert_eq!(focus_next(&mut app.world), Some(c));
        assert_eq!(focus_prev(&mut app.world), Some(b));
    });
    assert_eq!(
        allocs, 0,
        "focus navigation must perform zero heap allocations"
    );
}

#[derive(Default)]
struct FocusUiLog {
    transitions: alloc::vec::Vec<(Entity, bool)>,
}

#[crate::event]
fn record_focus_ui(event: event!(FocusChanged), node: entity!(), log: res!(mut FocusUiLog)) {
    log.transitions.push((node, event.focused));
}

#[test]
fn ui_macro_modal_initial_focus_and_app_focus_methods() {
    use crate::app::App;

    let mut app = App::headless(240, 140);
    app.add_resource(FocusUiLog::default());
    let main = app.spawn_root().id();
    app.compose(main, |cx| {
        crate::ui! {
            Row (gap: 10) {
                Button ("Main A", id: "main_a", width: 60, height: 30) [Focusable]
                Button ("Main B", id: "main_b", width: 60, height: 30) [Focusable]
            }
        };
    });
    let main_a = app.find_by_id("main_a").unwrap();
    let main_b = app.find_by_id("main_b").unwrap();

    let top = app.spawn_top_layer().id();
    app.compose(top, |cx| {
        crate::ui! {
            Row (id: "modal", gap: 10) [FocusScope::modal()] {
                Button ("Cancel", id: "cancel", width: 60, height: 30)
                    [Focusable]
                    on FocusChanged(record_focus_ui::callback())
                Button ("OK", id: "ok", width: 60, height: 30)
                    [Focusable, InitialFocus]
                    on FocusChanged(record_focus_ui::callback())
            }
        };
    });
    let modal = app.find_by_id("modal").unwrap();
    let cancel = app.find_by_id("cancel").unwrap();
    let ok = app.find_by_id("ok").unwrap();

    app.step();
    assert_eq!(active_focus_trap(&app.world), Some(modal));
    // InitialFocus on "OK" beats earlier sibling "Cancel".
    assert_eq!(app.focused(), Some(ok));
    assert_eq!(
        app.world.resource::<FocusUiLog>().unwrap().transitions,
        alloc::vec![(ok, true)]
    );
    app.world
        .resource_mut::<FocusUiLog>()
        .unwrap()
        .transitions
        .clear();

    // App focus methods navigate strictly inside the modal and emit FocusChanged.
    assert!(!app.focus(main_a));
    assert_eq!(app.focused(), Some(ok));
    assert_eq!(app.move_focus(FocusDirection::Left), Some(cancel));
    assert_eq!(app.focused(), Some(cancel));
    assert_eq!(
        app.world.resource::<FocusUiLog>().unwrap().transitions,
        alloc::vec![(ok, false), (cancel, true)]
    );
    assert_eq!(app.focus_next(), Some(ok));
    assert_eq!(app.focus_prev(), Some(cancel));
    assert!(app.focus(ok));
    assert_eq!(app.focused(), Some(ok));
    assert!(app.blur());
    assert_eq!(app.focused(), None);
    assert!(!app.blur());

    // Without InitialFocus or explicit scope.initial, trap falls back to reading order ("Cancel").
    app.world.remove::<InitialFocus>(ok);
    app.detach_layer(crate::app::AppLayer::Top);
    app.step();
    assert!(app.focus(main_a));
    assert_eq!(app.move_focus(FocusDirection::Right), Some(main_b));
    app.set_layer(crate::app::AppLayer::Top, top);
    app.step();
    assert_eq!(app.focused(), Some(cancel));
}

#[test]
fn focus_scope_on_or_under_input_blocked_does_not_trap() {
    let mut app = crate::app::App::headless(240, 140);
    let main = app.spawn_root().id();
    let main_btn = spawn_focus_box(&mut app.world, main, 10, 10, 40, 40);

    let top = app.spawn_top_layer().id();
    let wrapper = crate::ui::builder::WidgetBuilder::new(&mut app.world).id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(wrapper);
    let modal = crate::ui::builder::WidgetBuilder::new(&mut app.world).id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, wrapper).child(modal);
    let modal_btn = spawn_focus_box(&mut app.world, modal, 60, 10, 40, 40);
    app.world.insert(modal, FocusScope::modal());
    app.step();
    assert_eq!(active_focus_trap(&app.world), Some(modal));
    assert_eq!(app.focused(), Some(modal_btn));

    // InputBlocked directly on the FocusScope disables the trap.
    app.world.insert(modal, super::super::InputBlocked);
    app.step();
    assert_eq!(active_focus_trap(&app.world), None);
    assert!(app.focus(main_btn));

    // Removing InputBlocked from modal and putting it on an ancestor also disables the trap.
    app.world.remove::<super::super::InputBlocked>(modal);
    app.world.insert(wrapper, super::super::InputBlocked);
    app.step();
    assert_eq!(active_focus_trap(&app.world), None);
    assert_eq!(app.focused(), Some(main_btn));

    // Removing InputBlocked from the ancestor re-activates the trap.
    app.world.remove::<super::super::InputBlocked>(wrapper);
    app.step();
    assert_eq!(active_focus_trap(&app.world), Some(modal));
    assert_eq!(app.focused(), Some(modal_btn));
}

#[test]
fn outside_trap_or_scrim_tap_preserves_current_focus_inside_modal() {
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};

    let mut app = crate::app::App::headless(240, 160);
    let main = app.spawn_root().id();
    let outside_btn = spawn_focus_box(&mut app.world, main, 10, 10, 40, 40);
    app.world.insert(outside_btn, crate::ui::HitTarget);

    let top = app.spawn_top_layer().id();
    // Non-focusable scrim covering the right half.
    let scrim = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(crate::ui::layout::LayoutStyle {
            position: crate::ui::layout::Position::Absolute,
            left: crate::types::Dimension::Px(Fixed::from_int(170)),
            top: crate::types::Dimension::Px(Fixed::from_int(0)),
            width: crate::types::Dimension::Px(Fixed::from_int(70)),
            height: crate::types::Dimension::Px(Fixed::from_int(160)),
            ..Default::default()
        })
        .id();
    app.world.insert(scrim, crate::ui::HitTarget);
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(scrim);

    let modal = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(crate::ui::layout::LayoutStyle {
            position: crate::ui::layout::Position::Absolute,
            left: crate::types::Dimension::Px(Fixed::from_int(60)),
            top: crate::types::Dimension::Px(Fixed::from_int(20)),
            width: crate::types::Dimension::Px(Fixed::from_int(100)),
            height: crate::types::Dimension::Px(Fixed::from_int(60)),
            ..Default::default()
        })
        .id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(modal);
    let cancel = spawn_focus_box(&mut app.world, modal, 0, 10, 40, 40);
    let ok = spawn_focus_box(&mut app.world, modal, 50, 10, 40, 40);
    app.world.insert(cancel, crate::ui::HitTarget);
    app.world.insert(ok, crate::ui::HitTarget);
    app.world.insert(ok, InitialFocus);
    app.world.insert(modal, FocusScope::modal());

    app.step();
    assert_eq!(app.focused(), Some(ok));

    // Move focus to cancel inside the modal.
    assert!(app.focus(cancel));
    assert_eq!(app.focused(), Some(cancel));

    let tap_at = |app: &mut crate::app::App<_>, x: i32, y: i32| {
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
    };

    // Tapping a focusable button outside the modal preserves `cancel` (does NOT clear or jump to `ok`).
    tap_at(&mut app, 25, 25);
    assert_eq!(app.focused(), Some(cancel));

    // Tapping a non-focusable scrim preserves `cancel`.
    tap_at(&mut app, 200, 50);
    assert_eq!(app.focused(), Some(cancel));

    // Tapping a different focusable control inside the modal moves focus to `ok`.
    tap_at(&mut app, 125, 45);
    assert_eq!(app.focused(), Some(ok));

    // Direct out-of-trap FocusState write + flush also preserves `cancel` instead of snapping back.
    assert!(app.focus(cancel));
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(outside_btn);
    crate::ui::delivery::flush(&mut app.world).unwrap();
    assert_eq!(app.focused(), Some(cancel));

    // If `cancel` becomes disabled while focused, trap falls back to `InitialFocus` (`ok`).
    app.world.insert(cancel, crate::ui::UserState::Disabled);
    crate::ui::delivery::flush(&mut app.world).unwrap();
    assert_eq!(app.focused(), Some(ok));
}

#[test]
fn empty_app_layers_falls_back_to_widget_root_for_focus_trap() {
    let mut world = World::new();
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let modal = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut world, root).child(modal);
    let ok = spawn_focus_box(&mut world, modal, 10, 10, 40, 40);
    world.insert(ok, InitialFocus);
    world.insert(modal, FocusScope::modal());

    // Install an empty AppLayers alongside WidgetRoot.
    world.insert_resource(crate::ui::layers::AppLayers::default());
    world.insert_resource(crate::ui::WidgetRoot(root));

    assert_eq!(active_focus_trap(&world), Some(modal));
    assert_eq!(focus_next(&mut world), Some(ok));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModalEventOrder {
    Focus(Entity, bool),
    Key(Entity),
}

#[derive(Default)]
struct KeyDeliveryLog {
    receivers: alloc::vec::Vec<Entity>,
    order: alloc::vec::Vec<ModalEventOrder>,
}

#[crate::event]
fn record_key_receiver(node: entity!(), log: res!(mut KeyDeliveryLog)) -> bool {
    log.receivers.push(node);
    log.order.push(ModalEventOrder::Key(node));
    true
}

#[crate::event]
fn record_modal_focus(event: event!(FocusChanged), node: entity!(), log: res!(mut KeyDeliveryLog)) {
    log.order.push(ModalEventOrder::Focus(node, event.focused));
}

#[test]
fn newly_composed_modal_blocks_main_keystroke_and_settles_focused_and_blur_immediately() {
    use crate::app::App;
    use crate::input::event::input::{InputEvent, KEY_RETURN};

    let mut app = App::headless(240, 140);
    app.add_resource(KeyDeliveryLog::default());
    let main = app.spawn_root().id();
    app.compose(main, |cx| {
        crate::ui! {
            Button ("Main", id: "main_btn", width: 60, height: 30)
                [Focusable]
                on FocusChanged(record_modal_focus::callback())
                on Key(record_key_receiver::callback())
        };
    });
    let main_btn = app.find_by_id("main_btn").unwrap();
    app.step();
    assert!(app.focus(main_btn));
    assert_eq!(app.focused(), Some(main_btn));
    app.world
        .resource_mut::<KeyDeliveryLog>()
        .unwrap()
        .order
        .clear();

    // Compose a modal on Top and send a Key IMMEDIATELY without calling `app.step()` first.
    let top = app.spawn_top_layer().id();
    app.compose(top, |cx| {
        crate::ui! {
            Row (id: "modal", gap: 10) [FocusScope::modal()] {
                Button ("Cancel", id: "cancel", width: 60, height: 30)
                    [Focusable]
                    on FocusChanged(record_modal_focus::callback())
                    on Key(record_key_receiver::callback())
                Button ("OK", id: "ok", width: 60, height: 30)
                    [Focusable, InitialFocus]
                    on FocusChanged(record_modal_focus::callback())
                    on Key(record_key_receiver::callback())
            }
        };
    });
    let ok = app.find_by_id("ok").unwrap();

    // Immediately after compose, `app.focused()` already points at `InitialFocus`.
    assert_eq!(app.focused(), Some(ok));

    // Immediate keystroke flushes `FocusChanged` BEFORE routing `Key` to `ok`
    // and never leaks to `main_btn`.
    app.send_input(InputEvent::Key {
        physical: None,
        code: KEY_RETURN,
        pressed: true,
        modifiers: None,
        repeat: Some(false),
    });
    let log = app.world.resource::<KeyDeliveryLog>().unwrap();
    assert_eq!(log.receivers, alloc::vec![ok]);
    assert_eq!(
        log.order,
        alloc::vec![
            ModalEventOrder::Focus(main_btn, false),
            ModalEventOrder::Focus(ok, true),
            ModalEventOrder::Key(ok),
        ]
    );

    // Immediate `app.blur()` works consistently after mounting a modal.
    assert!(app.blur());
    assert_eq!(app.focused(), None);
    assert!(!app.blur());
}

#[test]
fn detached_focus_scope_never_traps_when_all_layers_detached() {
    let mut app = crate::app::App::headless(160, 100);
    let top = app.spawn_top_layer().id();
    let modal = crate::ui::builder::WidgetBuilder::new(&mut app.world).id();
    crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(modal);
    let ok = spawn_focus_box(&mut app.world, modal, 10, 10, 40, 40);
    app.world.insert(ok, InitialFocus);
    app.world.insert(modal, FocusScope::modal());
    app.step();
    assert_eq!(active_focus_trap(&app.world), Some(modal));
    assert_eq!(app.focused(), Some(ok));

    // Detaching the sole layer leaves AppLayers installed with 0 live roots:
    // the detached modal must NOT trap focus.
    assert_eq!(app.detach_layer(crate::app::AppLayer::Top), Some(top));
    assert_eq!(active_focus_trap(&app.world), None);
    assert_eq!(app.focused(), None);
}

#[test]
fn hiding_or_retiring_focused_modal_control_falls_back_while_programmatic_blur_blurs() {
    let mut app = crate::app::App::headless(240, 140);
    let _main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    app.compose(top, |cx| {
        crate::ui! {
            Row (id: "modal", gap: 10) [FocusScope::modal()] {
                Button ("Cancel", id: "cancel", width: 60, height: 30) [Focusable]
                Button ("OK", id: "ok", width: 60, height: 30) [Focusable, InitialFocus]
            }
        };
    });
    let cancel = app.find_by_id("cancel").unwrap();
    let ok = app.find_by_id("ok").unwrap();
    app.step();
    assert_eq!(app.focused(), Some(ok));

    // Focus `cancel`, then hide and retire it (matching `Visible` / branch retirement).
    assert!(app.focus(cancel));
    assert_eq!(app.focused(), Some(cancel));
    app.world.insert(cancel, crate::ui::Hidden);
    crate::input::event::retire_subtree_interaction(&mut app.world, cancel);
    crate::ui::delivery::flush(&mut app.world).unwrap();
    assert_eq!(
        app.focused(),
        Some(ok),
        "hiding/retiring focused control inside active modal must fall back to InitialFocus"
    );

    // Programmatic `app.blur()` while `ok` is still live & valid must blur cleanly.
    assert!(app.blur());
    assert_eq!(app.focused(), None);
    crate::ui::delivery::flush(&mut app.world).unwrap();
    assert_eq!(app.focused(), None);
}

#[test]
fn active_focus_trap_ignores_dead_layer_root_and_matches_children_only_trees() {
    // 1. Orphaned modal whose Top layer root was despawned must NOT trap focus when Main is alive.
    {
        let mut app = crate::app::App::headless(160, 100);
        let _main = app.spawn_root().id();
        let top = app.spawn_top_layer().id();
        let modal = crate::ui::builder::WidgetBuilder::new(&mut app.world).id();
        crate::ui::builder::WidgetBuilder::from_entity(&mut app.world, top).child(modal);
        app.world.insert(modal, FocusScope::modal());
        assert_eq!(active_focus_trap(&app.world), Some(modal));

        // Despawn the layer root without stripping Parent(top) from `modal`.
        app.world.despawn(top);
        assert_eq!(
            active_focus_trap(&app.world),
            None,
            "active_focus_trap fast-path must ignore orphaned traps under a dead layer root"
        );
    }

    // 2. Single active trap attached only via `Children` (without `Parent`) or detached from
    //    `Children` (with stale `Parent`) must match subtree traversal.
    {
        let mut app = crate::app::App::headless(160, 100);
        let root = app.spawn_root().id();
        let trap = crate::ui::builder::WidgetBuilder::new(&mut app.world).id();
        app.world.insert(trap, FocusScope::modal());
        // Attached only via Children (no Parent component).
        app.world
            .insert(root, crate::ui::Children(alloc::vec![trap]));
        assert_eq!(
            active_focus_trap(&app.world),
            Some(trap),
            "single trap present in Children without Parent must still be found"
        );
        // Detached from Children while carrying stale Parent(root) must NOT match.
        app.world.insert(root, crate::ui::Children(alloc::vec![]));
        app.world.insert(trap, crate::ui::Parent(root));
        assert_eq!(
            active_focus_trap(&app.world),
            None,
            "trap removed from parent Children must not match via stale Parent component"
        );
    }

    // 3. Intermediate ancestor missing `Parent` (`root -> Children([wrapper])` without `Parent`,
    //    `wrapper -> Children([trap])` with `Parent(wrapper)`) must match subtree traversal.
    {
        let mut world = World::new();
        let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
        let wrapper = crate::ui::builder::WidgetBuilder::new(&mut world).id();
        let trap = crate::ui::builder::WidgetBuilder::new(&mut world).id();
        world.insert(trap, FocusScope::modal());
        world.insert(root, crate::ui::Children(alloc::vec![wrapper]));
        world.insert(wrapper, crate::ui::Children(alloc::vec![trap]));
        world.insert(trap, crate::ui::Parent(wrapper));
        world.insert_resource(crate::ui::WidgetRoot(root));
        assert_eq!(
            active_focus_trap(&world),
            Some(trap),
            "intermediate ancestor lacking Parent must fall back to Children scan"
        );
    }
}

#[test]
fn clicking_blank_background_blurs_text_input_unless_focus_trap_is_active() {
    use crate::app::App;
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use crate::prelude::*;

    let mut app = App::headless(200, 140);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (frame: (200, 140), padding: 10, gap: 10) {
                TextInput (
                    id: "editor",
                    width: 140,
                    height: 32,
                    focus_border_color: None,
                    selection_color: Color::rgba(80, 140, 255, 110),
                    preedit_underline_color: Color::rgb(255, 180, 40)
                )
            }
        }
    });
    app.tick();
    app.render().unwrap();

    let editor = app.world.find_by_id("editor").unwrap();
    // Click inside TextInput -> focused.
    for ev in [
        InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: 40.into(),
            y: 24.into(),
        },
        InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: 40.into(),
            y: 24.into(),
        },
    ] {
        crate::input::event::deliver_input(&mut app.world, Some(root), &ev, 10, 200, 140);
    }
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );
    // Borderless focused TextInput emits no overlay ring (keeps Scroll Blit eligible).
    let style = app.world.get::<crate::ui::Style>(editor).unwrap();
    assert_eq!(
        crate::ui::style_view::entity_overlay_width(&app.world, editor, style),
        Fixed::ZERO
    );
    assert!(
        crate::ui::style_view::resolve_entity_overlay(
            &app.world,
            editor,
            style,
            &Theme::dark(),
            crate::ui::theme::WidgetState::Enabled,
        )
        .is_none()
    );

    // Click empty non-HitTarget background below the editor -> focus is cleared.
    crate::input::event::deliver_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: 100.into(),
            y: 120.into(),
        },
        20,
        200,
        140,
    );
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, None);

    // With an active trapping FocusScope around the editor, clicking blank space preserves focus.
    app.world.insert(root, FocusScope::modal());
    assert!(focus_entity(&mut app.world, editor));
    crate::ui::delivery::flush(&mut app.world).unwrap();
    crate::input::event::deliver_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: 100.into(),
            y: 120.into(),
        },
        30,
        200,
        140,
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );
}
