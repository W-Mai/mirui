use super::*;
use crate::core::persistence::PersistenceStatus;
use crate::core::storage::{MemoryStorage, Storage};
use crate::gallery::play::marble::Page;
use crate::test_support::tracked_allocations;
use crate::types::Fixed64;
use alloc::vec::Vec;

#[test]
fn the_pads_come_back_after_a_restart() {
    let mut source = MarbleModel::new();
    let _ = source.reset_scene(1);
    let _ = source.set_page(Page::Edit);
    let _ = source.remove_selected();
    let _ = source.set_bpm(Fixed64::from_int(120));
    let mut bytes = Vec::new();
    MarbleArchive.encode(&source, &mut bytes).unwrap();
    assert_eq!(bytes.len(), SAVE_LEN);
    assert_eq!(&bytes[..4], b"MRB1");
    assert_eq!(
        tracked_allocations(|| {
            MarbleArchive.encode(&source, &mut bytes).unwrap();
        }),
        0
    );
    let mut storage = MemoryStorage::new();
    storage.write("marble_play/layout", &bytes).unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(MarbleArchive));
    let model = app.add_model(MarbleModel::new()).finish();
    assert_eq!(app.persistence().status(&model), PersistenceStatus::Clean);
    assert_eq!(model.scene(), 1);
    assert_eq!(model.bpm(), 120);
    assert_eq!(model.pad_count(), 4);
    assert_eq!(model.page(), Page::Play);
}

#[test]
fn a_broken_save_keeps_the_first_scene_and_is_not_overwritten() {
    let mut storage = MemoryStorage::new();
    storage.write("marble_play/layout", b"broken").unwrap();
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(storage).codec(MarbleArchive));
    let model = app.add_model(MarbleModel::new()).finish();
    assert_eq!(model.scene(), 0);
    assert_eq!(model.pad_count(), 5);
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
