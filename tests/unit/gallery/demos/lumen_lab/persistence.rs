use super::*;
use crate::core::{
    persistence::PersistenceStatus,
    storage::{MemoryStorage, Storage},
};
use crate::test_support::tracked_allocations;
use alloc::vec::Vec;

fn solved_first_then_on_the_fourth() -> LumenModel {
    let mut model = LumenModel::new();
    model.rotate(1);
    model.select_level(3);
    model
}

#[test]
fn stars_and_the_puzzle_in_play_survive_a_restart() {
    let source = solved_first_then_on_the_fourth();
    let mut bytes = Vec::new();
    LumenArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(bytes.len(), SAVE_LEN);
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                LumenArchive.encode(&source, &mut bytes).unwrap(),
                EncodeOutcome::Encoded
            );
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("lumen_lab/progress", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(LumenArchive));
    let model = app.add_model(LumenModel::new()).finish();
    assert_eq!(model.level_index(), 3);
    assert_eq!(model.stars()[0], 3);
    assert_eq!(model.total_stars(), 3);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    model.select_level(0);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Pending);
    app.persistence().save_all().unwrap();
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.level_index(), 0);
}

#[test]
fn a_broken_archive_keeps_the_fresh_game_and_is_not_overwritten() {
    let mut storage = MemoryStorage::new();
    storage.write("lumen_lab/progress", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(LumenArchive));
    let model = app.add_model(LumenModel::new()).finish();
    assert_eq!(model.level_index(), 0);
    assert_eq!(model.total_stars(), 0);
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
