use super::*;
use crate::input::event::contract::Event;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::gesture::Tap;
use crate::types::{Fixed, Rect};
use crate::ui::ComputedRect;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::button::Button;
use crate::ui::widgets::checkbox::Checkbox;
use crate::ui::widgets::tabbar::TabBar;
use crate::ui::widgets::text_input::TextInput;
use crate::ui::{HitTarget, InteractionFeedback};

#[derive(Default)]
struct UserCalls(usize);

#[crate::component]
struct LifecycleOwner;

#[derive(Default)]
struct RetirementLog(Vec<Entity>);

fn record_retirement(world: &mut World, entity: Entity) {
    world
        .resource_mut::<RetirementLog>()
        .unwrap()
        .0
        .push(entity);
}

#[test]
fn registered_retirement_precedes_replacement_and_does_not_touch_reused_entities() {
    let mut world = World::default();
    world.insert_resource(RetirementLog::default());
    let mut registry = ViewRegistry::default();
    registry.insert(
        crate::ui::View::systems_only("LifecycleOwner", &[])
            .with_filter::<LifecycleOwner>()
            .with_retire(record_retirement),
    );
    world.insert_resource(registry);
    let entity = world.spawn_empty();
    world.insert(entity, LifecycleOwner);
    attach_handlers_for(&mut world, entity);
    prepare(&mut world);
    world.insert(entity, LifecycleOwner);
    prepare(&mut world);
    assert_eq!(world.resource::<RetirementLog>().unwrap().0, [entity]);
    world.remove::<LifecycleOwner>(entity);
    prepare(&mut world);
    prepare(&mut world);
    assert_eq!(
        world.resource::<RetirementLog>().unwrap().0,
        [entity, entity]
    );
    world.insert(entity, LifecycleOwner);
    prepare(&mut world);
    world.despawn(entity);
    let replacement = world.spawn_empty();
    assert_eq!(replacement.id, entity.id);
    assert_ne!(replacement, entity);
    world.insert(replacement, LifecycleOwner);
    attach_handlers_for(&mut world, replacement);
    prepare(&mut world);
    assert_eq!(
        world.resource::<RetirementLog>().unwrap().0,
        [entity, entity, entity]
    );
    let plan = input_attach_plan(&world).unwrap();
    assert!(plan[0].ready(&world, replacement));
}

#[crate::event]
fn user_handler(calls: res!(mut UserCalls)) -> bool {
    calls.0 += 1;
    false
}

#[test]
fn tabbar_tap_picks_correct_tab() {
    let mut world = World::default();
    let e = world.spawn_empty();
    world.insert(e, ComputedRect(Rect::new(0, 0, 300, 40)));
    world.insert(e, TabBar::new(3));
    for (x, expected) in [(150, 1u8), (270, 2), (0, 0), (299, 2)] {
        crate::input::event::view_input::invoke_gesture(
            crate::ui::widgets::tabbar::view(),
            &mut world,
            e,
            &GestureEvent::Tap {
                x: Fixed::from_int(x),
                y: Fixed::from_int(20),
                target: e,
            },
        )
        .unwrap();
        let tb = world.get::<TabBar>(e).unwrap();
        assert_eq!(tb.selected, expected, "x={x} → expected {expected}");
    }
}

#[test]
fn button_attach_marks_hit_target() {
    let mut world = World::default();
    let mut registry = ViewRegistry::default();
    registry.insert(crate::ui::widgets::button::view());
    world.insert_resource(registry);
    let entity = world.spawn_empty();
    world.insert(entity, Button::new());

    attach_handlers_for(&mut world, entity);

    assert!(world.has::<HitTarget>(entity));
    assert!(world.has::<InteractionFeedback>(entity));
}

#[test]
fn button_attach_plan_ignores_layout_entities() {
    let mut world = World::default();
    let mut registry = ViewRegistry::default();
    registry.insert(crate::ui::widgets::button::view());
    world.insert_resource(registry);
    let entity = world.spawn_empty();

    attach_handlers_for(&mut world, entity);

    assert!(!world.has::<HitTarget>(entity));
    assert!(!world.has::<InteractionFeedback>(entity));
}

#[test]
fn user_gesture_handler_survives_button_attach() {
    let mut world = World::default();
    let mut reg = ViewRegistry::default();
    reg.insert(crate::ui::widgets::button::view());
    world.insert_resource(reg);

    let e = world.spawn_empty();
    world.insert(e, Button::new());
    world.insert_resource(UserCalls::default());
    crate::input::event::binding::install_entity_event(
        &mut world,
        e,
        Tap::EVENT,
        user_handler::callback::<Tap, crate::input::event::callback::NodeContext>(),
    );

    attach_handlers_for(&mut world, e);

    assert!(world.has::<HitTarget>(e));
    assert!(world.has::<InteractionFeedback>(e));

    assert!(crate::input::event::runtime::has_entity_listener::<Tap>(&world, e).unwrap());
    crate::ui::delivery::dispatch_gesture(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: e,
        },
        0,
    )
    .unwrap();
    assert_eq!(world.resource::<UserCalls>().unwrap().0, 1);
}

#[test]
fn delegated_gesture_target_does_not_gain_control_feedback() {
    let mut world = World::default();
    world.insert_resource(ViewRegistry::default());
    let entity = world.spawn_empty();
    world.insert_resource(UserCalls::default());
    crate::input::event::binding::install_entity_event(
        &mut world,
        entity,
        Tap::EVENT,
        user_handler::callback::<Tap, crate::input::event::callback::NodeContext>(),
    );

    attach_handlers_for(&mut world, entity);

    assert!(world.has::<HitTarget>(entity));
    assert!(!world.has::<InteractionFeedback>(entity));
}

#[test]
fn raw_editor_data_attaches_inputs_only_when_editing_is_present() {
    use crate::input::event::focus::Focusable;
    use crate::ui::widgets::TextEditing;

    let mut world = World::default();
    let mut reg = ViewRegistry::default();
    reg.insert(crate::ui::widgets::text_input::view());
    reg.insert(crate::ui::widgets::text_editing::view());
    world.insert_resource(reg);

    let e = world.spawn_empty();
    world.insert(e, TextInput::new());
    attach_handlers_for(&mut world, e);
    assert!(!world.has::<TextEditing>(e));

    world.insert(e, TextEditing::default());
    attach_handlers_for(&mut world, e);

    assert!(world.get::<Focusable>(e).is_some());
    assert!(world.get::<TextEditing>(e).is_some());
    assert!(world.has::<HitTarget>(e));
    assert!(world.has::<InteractionFeedback>(e));
    assert!(
        crate::ui::widgets::text_editing::view().inputs().is_some(),
        "TextEditing owns the typed input callbacks"
    );
}

#[test]
fn registry_carries_progress_bar_internal_gesture() {
    let view = crate::ui::widgets::progress_bar::view();
    assert!(
        view.inputs().is_some(),
        "ProgressBar view must expose an internal gesture handler"
    );
}

#[test]
fn built_in_gesture_widgets_become_hit_targets() {
    let mut world = World::default();
    world.insert_resource(ViewRegistry::with_builtins());
    let slider = world.spawn_empty();
    world.insert(
        slider,
        crate::ui::widgets::Slider::new(Fixed::ZERO, Fixed::from_int(100)),
    );
    let switch = world.spawn_empty();
    world.insert(switch, crate::ui::widgets::Switch::new());

    attach_handlers_for(&mut world, slider);
    attach_handlers_for(&mut world, switch);

    assert!(world.has::<HitTarget>(slider));
    assert!(world.has::<HitTarget>(switch));
    assert!(world.has::<InteractionFeedback>(slider));
    assert!(world.has::<InteractionFeedback>(switch));
}

#[test]
fn registry_carries_checkbox_internal_gesture() {
    let view = crate::ui::widgets::checkbox::view();
    assert!(
        view.inputs().is_some(),
        "Checkbox view must expose an internal gesture handler"
    );
}

#[test]
fn checkbox_tap_toggles_checked() {
    let mut world = World::default();
    let mut reg = ViewRegistry::default();
    reg.insert(crate::ui::widgets::checkbox::view());
    world.insert_resource(reg);

    let e = world.spawn_empty();
    world.insert(e, Checkbox::new());
    attach_handlers_for(&mut world, e);

    let consumed = crate::input::event::view_input::invoke_gesture(
        crate::ui::widgets::checkbox::view(),
        &mut world,
        e,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: e,
        },
    );
    assert_eq!(consumed, Ok(true));
    assert!(world.get::<Checkbox>(e).unwrap().checked);
}

#[test]
fn tabbar_ignores_non_tap() {
    let mut world = World::default();
    let e = world.spawn_empty();
    world.insert(e, ComputedRect(Rect::new(0, 0, 300, 40)));
    world.insert(e, TabBar::new(3));
    let consumed = crate::input::event::view_input::invoke_gesture(
        crate::ui::widgets::tabbar::view(),
        &mut world,
        e,
        &GestureEvent::DragMove {
            x: Fixed::from_int(50),
            y: Fixed::from_int(20),
            dx: Fixed::ZERO,
            dy: Fixed::ZERO,
            target: e,
        },
    );
    assert_eq!(consumed, Ok(false));
    assert_eq!(world.get::<TabBar>(e).unwrap().selected, 0);
}

#[test]
fn registered_attach_plan_is_allocation_free_and_frozen_during_invocation() {
    use crate::test_support::tracked_allocations;
    use crate::ui::view::{View, ViewRegistry};

    #[derive(Default)]
    struct Calls {
        first: u32,
        second: u32,
        third: u32,
        append: bool,
        replace: bool,
    }
    fn first(scope: &mut crate::ui::UiScope<'_>) {
        let world = scope.world_mut();
        let calls = world.resource_mut::<Calls>().unwrap();
        calls.first += 1;
        if calls.replace {
            world.insert_resource(ViewRegistry::default());
        } else if calls.append {
            calls.append = false;
            world
                .resource_mut::<ViewRegistry>()
                .unwrap()
                .insert(View::systems_only("third", &[]).with_attach(third));
        }
    }
    fn second(scope: &mut crate::ui::UiScope<'_>) {
        let world = scope.world_mut();
        world.resource_mut::<Calls>().unwrap().second += 1;
    }
    fn third(scope: &mut crate::ui::UiScope<'_>) {
        let world = scope.world_mut();
        world.resource_mut::<Calls>().unwrap().third += 1;
    }
    let mut world = World::default();
    let node = world.spawn_empty();
    let mut registry = ViewRegistry::default();
    registry.insert(View::systems_only("first", &[]).with_attach(first));
    registry.insert(View::systems_only("second", &[]).with_attach(second));
    world.insert_resource(registry);
    world.insert_resource(Calls {
        append: true,
        ..Calls::default()
    });
    drop(crate::ui::UiScope::new(&mut world, node));
    attach_handlers_for(&mut world, node);
    assert_eq!(world.resource::<Calls>().unwrap().first, 1);
    assert_eq!(world.resource::<Calls>().unwrap().second, 1);
    assert_eq!(world.resource::<Calls>().unwrap().third, 0);
    attach_handlers_for(&mut world, node);
    assert_eq!(world.resource::<Calls>().unwrap().third, 1);
    assert_eq!(
        tracked_allocations(|| attach_handlers_for(&mut world, node)),
        0
    );
    assert_eq!(world.resource::<Calls>().unwrap().first, 1);
    assert_eq!(world.resource::<Calls>().unwrap().second, 1);
    world.resource_mut::<Calls>().unwrap().replace = true;
    let second = world.spawn_empty();
    attach_handlers_for(&mut world, second);
    assert_eq!(world.resource::<Calls>().unwrap().first, 2);
    assert_eq!(world.resource::<Calls>().unwrap().second, 2);
    assert_eq!(world.resource::<Calls>().unwrap().third, 2);
    attach_handlers_for(&mut world, node);
    assert_eq!(world.resource::<Calls>().unwrap().first, 2);
}
