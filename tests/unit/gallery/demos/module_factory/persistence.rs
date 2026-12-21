use super::*;
use crate::core::{
    persistence::PersistenceStatus,
    storage::{MemoryStorage, Storage},
};
use crate::gallery::play::factory::FactoryModal;
use crate::test_support::tracked_allocations;
use alloc::vec::Vec;

fn finished_order(mission: u8) -> FactoryModel {
    let mut model = FactoryModel::default();
    model.request_mission(mission, true);
    while model.step_once().is_ok() && model.modal() != FactoryModal::Result {}
    model.close_modal();
    model
}

#[test]
fn codec_restores_stars_and_the_open_order_and_reuses_its_buffer() {
    let source = finished_order(2);
    let mut bytes = Vec::new();
    FactoryArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(bytes.len(), SAVE_LEN);
    assert_eq!(&bytes[..4], b"MFC1");
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                FactoryArchive.encode(&source, &mut bytes).unwrap(),
                EncodeOutcome::Encoded
            );
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("module_factory/progress", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(FactoryArchive));
    let model = app.add_model(FactoryModel::default()).finish();
    assert_eq!(model.mission_index(), 2);
    assert_eq!(model.stars()[2], 3);
    assert_eq!(model.completed(), 1 << 2);
    assert_eq!(model.modal(), FactoryModal::None);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);

    model.request_mission(0, false);
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Pending);
    app.persistence().save_all().unwrap();
    app.persistence().restore(&model).unwrap();
    assert_eq!(model.mission_index(), 0);
    assert_eq!(model.stars()[2], 3);
}

#[test]
fn invalid_archive_keeps_a_fresh_start_and_blocks_automatic_overwrite() {
    let mut storage = MemoryStorage::new();
    storage.write("module_factory/progress", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(FactoryArchive));
    let model = app.add_model(FactoryModel::default()).finish();
    assert_eq!(model.mission_index(), 0);
    assert_eq!(model.completed(), 0);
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
