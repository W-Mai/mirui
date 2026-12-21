use super::*;
use crate::core::{
    persistence::PersistenceStatus,
    storage::{MemoryStorage, Storage},
};
use crate::gallery::play::echo::Direction;
use crate::test_support::tracked_allocations;
use alloc::vec::Vec;

#[test]
fn replay_codec_restores_before_registration_and_uses_root_save_candidates() {
    let mut source = EchoModel::default();
    source.step(Direction::Wait);
    let mut bytes = Vec::new();
    EchoArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(&bytes[..4], b"MAH1");
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                EchoArchive.encode(&source, &mut bytes).unwrap(),
                EncodeOutcome::Encoded
            );
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("echo_walker/replay", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(EchoArchive));
    let model = app.add_model(EchoModel::default()).finish();
    assert_eq!(model.tick(), 1);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    model.step(Direction::Wait);
    assert_eq!(model.tick(), 2);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Pending);
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.tick(), 1);
    model.step(Direction::Wait);
    app.persistence().save_all().unwrap();
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.tick(), 2);
}

#[test]
fn an_idle_board_does_not_ask_for_a_save() {
    use crate::ecs::{DeltaTimeMs, SystemScheduler};

    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(MemoryStorage::new()).codec(EchoArchive));
    let model = app.add_model(EchoModel::default()).finish();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(super::super::input::echo_tick_system::system(model.clone()));
    app.world.insert_resource(DeltaTimeMs(16));
    // The first room eases in, then the board rests.
    for _ in 0..40 {
        scheduler.run_all(&mut app.world).unwrap();
    }
    app.persistence().save_all().unwrap();
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    for _ in 0..40 {
        scheduler.run_all(&mut app.world).unwrap();
    }
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    model.step(Direction::Wait);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Pending);
}

#[test]
fn invalid_replay_protects_the_archive_without_mutating_the_initial_game() {
    let mut storage = MemoryStorage::new();
    storage.write("echo_walker/replay", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(EchoArchive));
    let model = app.add_model(EchoModel::default()).finish();
    assert_eq!(model.tick(), 0);
    assert_eq!(
        app.persistence().status(&model),
        PersistenceStatus::Failed {
            error: PersistenceError::InvalidArchive,
            protected: true
        }
    );
    assert_eq!(
        app.persistence().save_all(),
        Err(PersistenceError::InvalidArchive)
    );
}
