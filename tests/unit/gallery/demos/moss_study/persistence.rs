use super::*;
use crate::core::{
    persistence::PersistenceStatus,
    storage::{MemoryStorage, Storage},
};
use crate::test_support::tracked_allocations;
use alloc::vec::Vec;

#[test]
fn the_garden_survives_a_restart_and_a_drag_waits() {
    let mut source = MossModel::default();
    source.step();
    source.paint_cell(0, 0);
    let mut bytes = Vec::new();
    MossArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(bytes.len(), SAVE_LEN);
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                MossArchive.encode(&source, &mut bytes).unwrap(),
                EncodeOutcome::Encoded
            );
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("moss_study/garden", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(MossArchive));
    let model = app.add_model(MossModel::default()).finish();
    assert_eq!(model.generation(), 1);
    assert_eq!(model.live_count(), source.live_count());
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);

    let mut drawing = source;
    drawing.begin_stroke(5, 5);
    assert_eq!(
        MossArchive.encode(&drawing, &mut bytes).unwrap(),
        EncodeOutcome::Deferred
    );
}

#[test]
fn a_broken_archive_keeps_the_seed_garden_and_is_not_overwritten() {
    let mut storage = MemoryStorage::new();
    storage.write("moss_study/garden", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(MossArchive));
    let model = app.add_model(MossModel::default()).finish();
    assert_eq!(model.generation(), 0);
    assert_eq!(model.live_count(), 15);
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
