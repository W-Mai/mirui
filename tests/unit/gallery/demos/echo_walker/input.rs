use super::*;
use crate::core::model::ModelHandle;
use crate::input::event::{dispatch_input, input::PhysicalKey};

#[derive(Default)]
struct Unhandled(Option<PhysicalKey>);

#[event]
fn unhandled(input: event!(Key), seen: res!(mut Unhandled)) -> bool {
    seen.0 = input.physical;
    true
}

#[test]
fn committed_words_do_not_trigger_individual_game_shortcuts() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(EchoModel::default()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    for text in ["wasd", " ", "w"] {
        dispatch_input(
            &mut app.world,
            None,
            &TextCommitted::new(text).into(),
            0,
            32,
            32,
        );
        assert_eq!(model.tick(), 0);
    }
}

#[test]
fn game_positions_ignore_releases_and_shortcuts_but_preserve_shift_and_repeat() {
    use crate::input::event::input::KeyModifiers;
    let mut app = App::headless(32, 32);
    let model = app.add_model(EchoModel::default()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    let base = crate::test_support::physical_key(PhysicalKey::Space);
    for event in [
        Key {
            pressed: false,
            ..base
        },
        Key {
            modifiers: Some(KeyModifiers {
                control: true,
                ..Default::default()
            }),
            ..base
        },
        Key {
            modifiers: Some(KeyModifiers {
                meta: true,
                ..Default::default()
            }),
            ..base
        },
        Key {
            modifiers: Some(KeyModifiers {
                alt: true,
                ..Default::default()
            }),
            ..base
        },
        Key {
            physical: None,
            ..base
        },
    ] {
        dispatch_input(&mut app.world, None, &event.into(), 0, 32, 32);
        assert_eq!(model.tick(), 0);
    }
    for event in [
        Key {
            modifiers: Some(KeyModifiers {
                shift: true,
                ..Default::default()
            }),
            ..base
        },
        Key {
            repeat: Some(true),
            ..base
        },
    ] {
        model.rewind();
        dispatch_input(&mut app.world, None, &event.into(), 0, 32, 32);
        assert_eq!(model.tick(), 1);
    }
}

#[test]
fn keyboard_keeps_the_registered_model_instance() {
    let mut app = App::headless(1, 1);
    let model = app.add_model(EchoModel::default()).finish();
    let observer = model.clone();
    app.world.insert_resource(Unhandled::default());
    app.on_event(Key::EVENT, keyboard::callback(model.clone()))
        .on_event(Key::EVENT, unhandled::callback());
    drop(model);

    dispatch_input(
        &mut app.world,
        None,
        &crate::test_support::physical_key(PhysicalKey::Space).into(),
        0,
        1,
        1,
    );
    observer.read(|model| {
        assert_eq!(model.tick(), 1);
    });
    assert_eq!(app.world.resource::<Unhandled>().unwrap().0, None);
    dispatch_input(
        &mut app.world,
        None,
        &crate::test_support::physical_key(PhysicalKey::KeyX).into(),
        1,
        1,
        1,
    );
    observer.read(|model| assert_eq!(model.tick(), 1));
    assert_eq!(
        app.world.resource::<Unhandled>().unwrap().0,
        Some(PhysicalKey::KeyX)
    );
}
