use super::*;
use crate::app::App;
use crate::core::storage::MemoryStorage;

fn fresh_world() -> (World, PersistenceRegistry) {
    let world = World::new();
    let registry = PersistenceRegistry::new(
        Box::new(MemoryStorage::new()),
        Autosave::default(),
        codec_registry::CodecRegistry::default(),
        true,
    );
    (world, registry)
}

#[test]
fn autosave_runs_at_frame_boundaries_and_suspend_without_a_clock() {
    use core::cell::Cell;
    std::thread_local! {
        static NOW: Cell<u64> = const { Cell::new(0) };
    }
    let saves = alloc::rc::Rc::new(Cell::new(0));
    let recorded = saves.clone();
    let mut app = App::headless(16, 16);
    app.add_resource(crate::ecs::MonoClock::new(|| NOW.get()));
    app.add_plugin(
        PersistencePlugin::new(MemoryStorage::new())
            .autosave(core::time::Duration::from_nanos(500))
            .bytes(
                "count",
                move || {
                    recorded.set(recorded.get() + 1);
                    None
                },
                |_| Ok(()),
            ),
    );
    app.spawn_root().id();
    for (now, expected) in [(499, 0), (500, 1), (999, 1), (1000, 2)] {
        NOW.set(now);
        app.tick();
        assert_eq!(saves.get(), expected);
    }
    app.world
        .resource_mut::<PersistenceRegistry>()
        .unwrap()
        .autosave(0)
        .unwrap();
    NOW.set(10_000);
    app.tick();
    assert_eq!(saves.get(), 2);
    app.world.remove_resource::<crate::ecs::MonoClock>();
    app.suspend();
    assert_eq!(saves.get(), 3);
}

#[test]
fn signal_round_trip_through_storage() {
    let (world, mut reg) = fresh_world();
    let count = Signal::new(7i32);
    reg.signal("count", count.clone()).unwrap();
    count.set(42);
    reg.save_all(&world).unwrap();

    let count_back = Signal::new(0i32);
    let (_, mut restored) = fresh_world();
    core::mem::swap(
        &mut restored.shared.core.borrow_mut().storage,
        &mut reg.shared.core.borrow_mut().storage,
    );
    restored.signal("count", count_back.clone()).unwrap();
    assert_eq!(count_back.get_untracked(), 42);
}

#[test]
fn signal_first_register_seeds_from_disk() {
    let (_, mut reg) = fresh_world();
    write_value(
        &mut *reg.shared.core.borrow_mut().storage,
        "score",
        &postcard::to_allocvec(&99u32).unwrap(),
    )
    .unwrap();
    let score = Signal::new(0u32);
    reg.signal("score", score.clone()).unwrap();
    assert_eq!(score.get_untracked(), 99);
}

#[test]
fn save_single_key_skips_other_items() {
    let (world, mut reg) = fresh_world();
    let a = Signal::new(1i32);
    let b = Signal::new(2i32);
    reg.signal("a", a.clone()).unwrap();
    reg.signal("b", b.clone()).unwrap();
    a.set(10);
    b.set(20);
    reg.shared
        .core
        .borrow_mut()
        .save_key(Some(&world), "a")
        .unwrap();

    let storage_a = read_value(&*reg.shared.core.borrow().storage, "a").unwrap();
    let storage_b = read_value(&*reg.shared.core.borrow().storage, "b").unwrap();
    let decoded_a: i32 = postcard::from_bytes(&storage_a.expect("a written")).unwrap();
    assert_eq!(decoded_a, 10);
    assert!(storage_b.is_none(), "save(\"a\") must not flush b");
}

#[test]
fn unknown_key_returns_unregistered() {
    let (world, reg) = fresh_world();
    assert_eq!(
        reg.shared
            .core
            .borrow_mut()
            .save_key(Some(&world), "missing-key"),
        Err(PersistenceError::Unregistered)
    );
}

#[test]
fn corrupt_payload_prevents_registration_and_overwrite() {
    let (world, mut reg) = fresh_world();
    reg.shared
        .core
        .borrow_mut()
        .storage
        .write("count", b"garbage")
        .unwrap();
    let count = Signal::new(3i32);
    assert_eq!(
        reg.signal("count", count.clone()),
        Err(PersistenceError::InvalidArchive)
    );
    assert_eq!(
        count.get_untracked(),
        3,
        "garbage payload leaves signal default"
    );
    reg.save_all(&world).unwrap();
    assert_eq!(
        reg.shared.core.borrow().storage.read("count"),
        Ok(Some(b"garbage".to_vec()))
    );
}

#[test]
fn bytes_escape_hatch_round_trip() {
    let (world, mut reg) = fresh_world();
    use alloc::rc::Rc;
    use core::cell::Cell;
    let captured: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let captured_save = captured.clone();
    let captured_restore = captured.clone();
    // Raw bytes — no VALUE_VERSION frame.
    reg.shared
        .core
        .borrow_mut()
        .storage
        .write("custom", b"\x05")
        .unwrap();
    reg.bytes(
        "custom",
        move || Some(vec![captured_save.get() as u8]),
        move |bytes| {
            if let Some(b) = bytes.last() {
                captured_restore.set(*b as u32);
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(captured.get(), 5, "restore ran on register");
    captured.set(9);
    reg.save_all(&world).unwrap();
    let stored = reg
        .shared
        .core
        .borrow()
        .storage
        .read("custom")
        .unwrap()
        .expect("written");
    assert_eq!(stored, vec![9], "bytes() writes raw user bytes, no frame");
}

#[test]
fn plugin_restores_before_return_and_reuses_mutable_save_callbacks() {
    let state = Signal::new(0_u8);
    let restored = state.clone();
    let saved = state.clone();
    let mut calls = 0_u8;
    let mut storage = MemoryStorage::new();
    storage.write("custom", &[5]).unwrap();
    let plugin = PersistencePlugin::new(storage).bytes(
        "custom",
        move || {
            calls += 1;
            (calls != 2).then(|| vec![saved.get_untracked() + calls])
        },
        move |bytes| {
            restored.set(bytes[0]);
            Ok(())
        },
    );
    let mut app = App::headless(16, 16);
    assert_eq!(state.get_untracked(), 0);
    app.add_plugin(plugin);
    assert_eq!(state.get_untracked(), 5);
    for expected in [6_u8, 6, 8] {
        app.suspend();
        app.suspend();
        let registry = app.world.resource::<PersistenceRegistry>().unwrap();
        assert_eq!(
            registry.shared.core.borrow().storage.read("custom"),
            Ok(Some(vec![expected]))
        );
        app.resume();
    }
}

#[test]
fn unrecognized_framing_does_not_register_a_save_endpoint() {
    let (_, mut reg) = fresh_world();
    reg.shared
        .core
        .borrow_mut()
        .storage
        .write("k", &[99, 0x10, 0x00, 0x00, 0x00])
        .unwrap();
    let v = Signal::new(7i32);
    assert_eq!(
        reg.signal("k", v.clone()),
        Err(PersistenceError::InvalidArchive)
    );
    assert_eq!(v.get_untracked(), 7);
    assert!(reg.shared.core.borrow().items.is_empty());
}

#[test]
fn failed_item_does_not_block_others_and_is_retried() {
    use crate::core::storage::{StorageError, WriteOutcome};
    use alloc::rc::Rc;
    use core::cell::Cell;

    struct FailingStorage {
        inner: MemoryStorage,
        fail: Rc<Cell<bool>>,
    }
    impl Storage for FailingStorage {
        fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            if key == "unreadable" {
                Err(StorageError::Unavailable)
            } else {
                self.inner.read(key)
            }
        }
        fn write(&mut self, key: &str, bytes: &[u8]) -> Result<WriteOutcome, StorageError> {
            if key == "retry" && self.fail.get() {
                Err(StorageError::Io)
            } else {
                self.inner.write(key, bytes)
            }
        }
        fn remove(&mut self, key: &str) -> Result<(), StorageError> {
            self.inner.remove(key)
        }
    }

    let (world, mut registry) = fresh_world();
    let fail = Rc::new(Cell::new(true));
    registry.shared.core.borrow_mut().storage = Box::new(FailingStorage {
        inner: MemoryStorage::new(),
        fail: fail.clone(),
    });
    assert_eq!(
        registry.bytes("unreadable", || Some(vec![0]), |_| panic!("read failed")),
        Err(PersistenceError::Storage(StorageError::Unavailable))
    );
    registry
        .shared
        .core
        .borrow_mut()
        .storage
        .write("rejected", &[9])
        .unwrap();
    assert_eq!(
        registry.bytes(
            "rejected",
            || Some(vec![0]),
            |_| Err(PersistenceError::InvalidArchive)
        ),
        Err(PersistenceError::InvalidArchive)
    );
    registry
        .bytes("retry", || Some(vec![1]), |_| Ok(()))
        .unwrap();
    registry
        .bytes("other", || Some(vec![2]), |_| Ok(()))
        .unwrap();
    assert_eq!(registry.shared.core.borrow().items.len(), 2);
    assert_eq!(
        registry.save_all(&world),
        Err(PersistenceError::Storage(StorageError::Io))
    );
    assert_eq!(
        registry.shared.core.borrow().storage.read("retry"),
        Ok(None)
    );
    assert_eq!(
        registry.shared.core.borrow().storage.read("other"),
        Ok(Some(vec![2]))
    );
    assert_eq!(
        registry.shared.core.borrow().storage.read("rejected"),
        Ok(Some(vec![9]))
    );
    fail.set(false);
    registry.save_all(&world).unwrap();
    assert_eq!(
        registry.shared.core.borrow().storage.read("retry"),
        Ok(Some(vec![1]))
    );
}

#[test]
fn flush_retains_the_registry_allocation() {
    let (mut world, mut registry) = fresh_world();
    registry.bytes("unchanged", || None, |_| Ok(())).unwrap();
    world.insert_resource(registry);
    let address = world.resource::<PersistenceRegistry>().unwrap() as *const _;

    let allocations = crate::test_support::tracked_allocations(|| {
        for now_ns in 1..=16 {
            flush_and_stamp(&mut world, Some(now_ns));
        }
    });

    assert_eq!(allocations, 0);
    let registry = world.resource::<PersistenceRegistry>().unwrap();
    assert_eq!(registry as *const _, address);
    assert_eq!(registry.shared.core.borrow().items.len(), 1);
}

#[test]
fn flush_restores_the_registry_when_a_save_callback_unwinds() {
    let (mut world, mut registry) = fresh_world();
    let mut first = true;
    registry
        .bytes(
            "custom",
            move || {
                assert!(!core::mem::replace(&mut first, false), "save failed");
                Some(vec![7])
            },
            |_| Ok(()),
        )
        .unwrap();
    world.insert_resource(registry);
    let address = world.resource::<PersistenceRegistry>().unwrap() as *const _;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        flush_and_stamp(&mut world, Some(12));
    }));
    assert!(result.is_err());
    let registry = world.resource::<PersistenceRegistry>().unwrap();
    assert_eq!(registry as *const _, address);

    flush_and_stamp(&mut world, Some(20));
    let registry = world.resource::<PersistenceRegistry>().unwrap();
    assert_eq!(
        registry.shared.core.borrow().storage.read("custom"),
        Ok(Some(vec![7]))
    );
}

#[crate::model(persistence(key = "profile"))]
struct SyncProfile {
    #[observe]
    #[persist]
    score: u32,
}
#[crate::model]
impl SyncProfile {
    fn set_score(&mut self, score: u32) {
        self.score = score;
    }
}

#[derive(Default)]
struct SyncSaveLog {
    last: Option<Result<(), PersistenceError>>,
    calls: u32,
}

#[crate::system]
fn sync_save_system(
    profile: model!(SyncProfile),
    persistence: res!(PersistenceHandle),
    log: res!(mut SyncSaveLog),
) {
    profile.set_score(log.calls + 10);
    log.last = Some(persistence.save(profile));
    log.calls += 1;
}

#[test]
fn persistence_handle_saves_synchronously_in_systems_and_tracks_last_error() {
    use crate::core::storage::{SharedStorage, StorageError, WriteOutcome};
    use core::cell::Cell;

    #[derive(Clone)]
    struct ToggleStore {
        inner: SharedStorage,
        fail: Rc<Cell<bool>>,
    }
    impl Storage for ToggleStore {
        fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            self.inner.read(key)
        }
        fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
            if self.fail.get() {
                return Err(StorageError::Io);
            }
            self.inner.write(key, value)
        }
        fn remove(&mut self, key: &str) -> Result<(), StorageError> {
            self.inner.remove(key)
        }
    }

    let backing = MemoryStorage::new().into_shared();
    let fail = Rc::new(Cell::new(false));
    let store = ToggleStore {
        inner: backing.clone(),
        fail: fail.clone(),
    };

    let mut app = App::headless(16, 16);
    app.add_resource(SyncSaveLog::default());
    app.add_plugin(PersistencePlugin::new(store));
    let profile = app.add_model(SyncProfile { score: 0 }).finish();
    let handle = app.persistence_handle().expect("handle installed");
    let err_signal = handle.last_error_signal().expect("error signal installed");
    app.add_system(sync_save_system::system(profile.clone()));

    // System synchronously flushes model and observes Ok(()).
    app.tick();
    assert_eq!(
        app.world.resource::<SyncSaveLog>().unwrap().last,
        Some(Ok(()))
    );
    assert_eq!(handle.status(&profile), PersistenceStatus::Clean);
    assert_eq!(err_signal.get_untracked(), None);
    assert!(backing.read("profile").unwrap().is_some());

    // Auxiliary SharedStorage writes coexist with PersistencePlugin on the same store.
    let mut aux = backing.clone();
    aux.write("run_checkpoint", b"wave-5").unwrap();
    assert_eq!(
        backing.read("run_checkpoint").unwrap().as_deref(),
        Some(b"wave-5".as_slice())
    );

    // Storage failure propagates synchronously to the system AND updates last_error_signal.
    fail.set(true);
    app.tick();
    assert_eq!(
        app.world.resource::<SyncSaveLog>().unwrap().last,
        Some(Err(PersistenceError::Storage(StorageError::Io)))
    );
    assert_eq!(
        err_signal.get_untracked(),
        Some(PersistenceError::Storage(StorageError::Io))
    );
    assert_eq!(
        handle.last_error(),
        Some(PersistenceError::Storage(StorageError::Io))
    );

    // Recovery clears last_error_signal.
    fail.set(false);
    app.tick();
    assert_eq!(
        app.world.resource::<SyncSaveLog>().unwrap().last,
        Some(Ok(()))
    );
    assert_eq!(err_signal.get_untracked(), None);
    assert_eq!(handle.status(&profile), PersistenceStatus::Clean);

    // Handle expires cleanly after App drops.
    drop(app);
    assert_eq!(handle.save(&profile), Err(PersistenceError::Unavailable));
    assert_eq!(handle.status(&profile), PersistenceStatus::Unavailable);
    assert!(handle.last_error_signal().is_none());
}

#[test]
fn reentrant_persistence_handle_save_returns_model_busy() {
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(MemoryStorage::new()));
    let handle = app.persistence_handle().expect("handle installed");
    let nested = handle.clone();
    let seen = Rc::new(RefCell::new(None));
    let seen_cb = seen.clone();
    app.persistence()
        .register_bytes(
            "reentrant",
            move || {
                *seen_cb.borrow_mut() = Some(nested.save("reentrant"));
                Some(alloc::vec![1])
            },
            |_| Ok(()),
        )
        .unwrap();
    handle.save("reentrant").unwrap();
    assert_eq!(*seen.borrow(), Some(Err(PersistenceError::ModelBusy)));
}

#[test]
fn last_error_signal_effect_can_read_status_without_borrow_conflict() {
    use crate::core::reactive::Effect;
    use crate::core::storage::{SharedStorage, StorageError, WriteOutcome};
    use core::cell::Cell;

    #[derive(Clone)]
    struct FailSwitch {
        inner: SharedStorage,
        fail: Rc<Cell<bool>>,
    }
    impl Storage for FailSwitch {
        fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            self.inner.read(key)
        }
        fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
            if self.fail.get() {
                return Err(StorageError::Io);
            }
            self.inner.write(key, value)
        }
        fn remove(&mut self, key: &str) -> Result<(), StorageError> {
            self.inner.remove(key)
        }
    }

    let fail = Rc::new(Cell::new(false));
    let store = FailSwitch {
        inner: MemoryStorage::new().into_shared(),
        fail: fail.clone(),
    };
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(store));
    let profile = app.add_model(SyncProfile { score: 1 }).finish();
    let handle = app.persistence_handle().expect("handle installed");
    let err_sig = handle.last_error_signal().expect("error signal");

    let observed_status = Rc::new(RefCell::new(PersistenceStatus::Unavailable));
    let observed_err = Rc::new(RefCell::new(None));
    let h_obs = handle.clone();
    let p_obs = profile.clone();
    let st_obs = observed_status.clone();
    let err_obs = observed_err.clone();
    let _effect = Effect::new(move || {
        *err_obs.borrow_mut() = err_sig.get();
        // Reading status and last_error inside an effect triggered by record_save_result
        // must never panic with BorrowMutError or observe ModelBusy.
        *st_obs.borrow_mut() = h_obs.status(&p_obs);
    });

    fail.set(true);
    assert_eq!(
        handle.save(&profile),
        Err(PersistenceError::Storage(StorageError::Io))
    );
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        *observed_err.borrow(),
        Some(PersistenceError::Storage(StorageError::Io))
    );
    assert_eq!(
        *observed_status.borrow(),
        PersistenceStatus::Failed {
            error: PersistenceError::Storage(StorageError::Io),
            protected: false,
        }
    );

    fail.set(false);
    handle.save(&profile).unwrap();
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(*observed_err.borrow(), None);
    assert_eq!(*observed_status.borrow(), PersistenceStatus::Clean);
}

#[test]
fn last_error_signal_remains_accessible_while_persistence_core_is_borrowed() {
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(MemoryStorage::new()));
    let handle = app.persistence_handle().expect("handle installed");
    let nested = handle.clone();
    let signal_accessible = Rc::new(RefCell::new(false));
    let flag = signal_accessible.clone();
    app.persistence()
        .register_bytes(
            "probe",
            move || {
                *flag.borrow_mut() = nested.last_error_signal().is_some();
                Some(alloc::vec![1])
            },
            |_| Ok(()),
        )
        .unwrap();
    handle.save("probe").unwrap();
    assert!(*signal_accessible.borrow());
}

#[test]
fn handle_save_all_skips_world_only_resources_without_polluting_last_error() {
    use crate::core::storage::{SharedStorage, StorageError, WriteOutcome};
    use core::cell::Cell;

    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct AppSettings {
        volume: u8,
    }

    #[derive(Clone)]
    struct FailSwitch {
        inner: SharedStorage,
        fail: Rc<Cell<bool>>,
    }
    impl Storage for FailSwitch {
        fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            self.inner.read(key)
        }
        fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
            if self.fail.get() {
                return Err(StorageError::Io);
            }
            self.inner.write(key, value)
        }
        fn remove(&mut self, key: &str) -> Result<(), StorageError> {
            self.inner.remove(key)
        }
    }

    let backing = MemoryStorage::new().into_shared();
    let fail = Rc::new(Cell::new(false));
    let store = FailSwitch {
        inner: backing.clone(),
        fail: fail.clone(),
    };
    let mut app = App::headless(16, 16);
    app.add_resource(AppSettings { volume: 42 });
    let sig = Signal::new(9_u32);
    app.add_plugin(
        PersistencePlugin::new(store)
            .resource::<AppSettings>("settings")
            .signal("counter", sig.clone()),
    );
    let profile = app.add_model(SyncProfile { score: 77 }).finish();
    let handle = app.persistence_handle().expect("handle installed");
    let err_sig = handle.last_error_signal().expect("error signal");

    sig.set(123);
    assert_eq!(handle.save_all(), Ok(()));
    assert_eq!(handle.last_error(), None);
    assert_eq!(err_sig.get_untracked(), None);
    assert_eq!(handle.status(&profile), PersistenceStatus::Clean);
    assert!(backing.read("profile").unwrap().is_some());
    assert!(backing.read("counter").unwrap().is_some());
    assert_eq!(backing.read("settings").unwrap(), None);

    // Real storage errors still propagate and update last_error_signal even when
    // World-only resources are registered alongside models and signals.
    fail.set(true);
    sig.set(124);
    assert_eq!(
        handle.save_all(),
        Err(PersistenceError::Storage(StorageError::Io))
    );
    assert_eq!(
        handle.last_error(),
        Some(PersistenceError::Storage(StorageError::Io))
    );
    assert_eq!(
        err_sig.get_untracked(),
        Some(PersistenceError::Storage(StorageError::Io))
    );

    // Full Persistence::save_all with &World recovers and flushes the resource as well.
    fail.set(false);
    app.persistence().save_all().unwrap();
    assert!(backing.read("settings").unwrap().is_some());
    assert_eq!(handle.last_error(), None);
}

#[test]
fn bytes_restore_callback_can_query_handle_status_without_model_busy() {
    let mut backing = MemoryStorage::new().into_shared();
    backing.write("custom", b"seed").unwrap();

    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(backing));
    let profile = app.add_model(SyncProfile { score: 5 }).finish();
    let handle = app.persistence_handle().expect("handle installed");

    let observed = Rc::new(RefCell::new(PersistenceStatus::Unavailable));
    let observed_cb = observed.clone();
    let h_cb = handle.clone();
    let p_cb = profile.clone();
    app.persistence()
        .register_bytes(
            "custom",
            || None,
            move |bytes| {
                assert_eq!(bytes, b"seed");
                *observed_cb.borrow_mut() = h_cb.status(&p_cb);
                Ok(())
            },
        )
        .unwrap();

    assert_eq!(*observed.borrow(), PersistenceStatus::Pending);
}
