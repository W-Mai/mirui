use super::*;
use crate::core::model::ModelHandle;
use crate::gallery::play::post::PostModal;
use crate::input::event::{dispatch_input, input::PhysicalKey};

#[derive(Default)]
struct Unhandled(Option<PhysicalKey>);

#[event]
fn unhandled(input: event!(Key), seen: res!(mut Unhandled)) -> bool {
    seen.0 = input.physical;
    true
}

#[test]
fn keyboard_commands_keep_using_the_registered_model_after_the_original_handle_is_dropped() {
    let mut app = App::headless(1, 1);
    let model = app.add_model(PostModel::default()).finish();
    let observer = model.clone();
    app.world.insert_resource(Unhandled::default());
    app.on_event(Key::EVENT, keyboard::callback(model.clone()))
        .on_event(Key::EVENT, unhandled::callback());
    drop(model);

    for position in [PhysicalKey::KeyA, PhysicalKey::KeyS, PhysicalKey::Space] {
        dispatch_input(
            &mut app.world,
            None,
            &crate::test_support::physical_key(position).into(),
            0,
            1,
            1,
        );
    }
    observer.read(|model| {
        assert_eq!(model.switch(0), 1);
        assert_eq!(model.switch(1), 1);
        assert!(model.running());
    });

    observer.open_shifts();
    for position in [PhysicalKey::KeyA, PhysicalKey::KeyS, PhysicalKey::Space] {
        dispatch_input(
            &mut app.world,
            None,
            &crate::test_support::physical_key(position).into(),
            1,
            1,
            1,
        );
    }
    observer.read(|model| {
        assert_eq!(model.modal(), PostModal::Shifts);
        assert_eq!(model.switch(0), 1);
        assert_eq!(model.switch(1), 1);
        assert!(!model.running());
    });
    assert_eq!(app.world.resource::<Unhandled>().unwrap().0, None);
    dispatch_input(
        &mut app.world,
        None,
        &crate::test_support::physical_key(PhysicalKey::KeyX).into(),
        2,
        1,
        1,
    );
    assert_eq!(
        app.world.resource::<Unhandled>().unwrap().0,
        Some(PhysicalKey::KeyX)
    );
    observer.read(|model| {
        assert_eq!(model.switch(0), 1);
        assert_eq!(model.switch(1), 1);
        assert!(!model.running());
    });

    for (at, position) in [(3, PhysicalKey::Escape), (4, PhysicalKey::KeyR)] {
        dispatch_input(
            &mut app.world,
            None,
            &crate::test_support::physical_key(position).into(),
            at,
            1,
            1,
        );
    }
    observer.read(|model| assert_eq!(model.modal(), PostModal::Reset));
    dispatch_input(
        &mut app.world,
        None,
        &crate::test_support::physical_key(PhysicalKey::Enter).into(),
        5,
        1,
        1,
    );
    observer.read(|model| {
        assert_eq!(model.modal(), PostModal::None);
        assert!(!model.started(), "Enter confirmed the restart");
    });
}
