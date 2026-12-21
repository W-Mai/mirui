use super::*;
use crate::core::{
    persistence::PersistenceStatus,
    storage::{MemoryStorage, Storage},
};
use crate::test_support::tracked_allocations;
use alloc::vec::Vec;

#[test]
fn codec_restores_registered_state_and_reuses_encoding_storage() {
    let mut source = TwinModel::default();
    source.move_direction(source.level().solution(0).unwrap());
    let mut bytes = Vec::new();
    TwinArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(bytes.len(), SAVE_LEN);
    assert_eq!(&bytes[..4], b"TWB1");
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                TwinArchive.encode(&source, &mut bytes).unwrap(),
                EncodeOutcome::Encoded
            );
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("twin_beacons/save", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(TwinArchive));
    let model = app.add_model(TwinModel::default()).finish();
    assert_eq!(model.steps(), 1);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    model.restart();
    assert_eq!(model.steps(), 0);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Pending);
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.steps(), 1);
    model.restart();
    app.persistence().save_all().unwrap();
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.steps(), 0);
}

#[test]
fn invalid_archive_preserves_initial_data_and_blocks_automatic_overwrite() {
    let mut storage = MemoryStorage::new();
    storage.write("twin_beacons/save", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(TwinArchive));
    let model = app.add_model(TwinModel::default()).finish();
    assert_eq!(model.steps(), 0);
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
