use super::*;

fn tmp_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("mirui-test-{}-{}.bin", name, std::process::id()));
    let _ = fs::remove_file(&p);
    p
}

#[test]
fn round_trip_persists_across_open() {
    let path = tmp_path("round_trip");
    {
        let mut s = FileStorage::open(&path).unwrap();
        s.write("k1", b"v1").unwrap();
        s.write("k2", b"v2").unwrap();
    }
    let s = FileStorage::open(&path).unwrap();
    assert_eq!(s.read("k1").unwrap().as_deref(), Some(b"v1".as_slice()));
    assert_eq!(s.read("k2").unwrap().as_deref(), Some(b"v2".as_slice()));
    let _ = fs::remove_file(&path);
}

#[test]
fn missing_file_starts_empty() {
    let path = tmp_path("missing");
    let s = FileStorage::open(&path).unwrap();
    assert_eq!(s.read("anything"), Ok(None));
}

#[test]
fn corrupt_file_is_rejected_without_overwriting_it() {
    let path = tmp_path("corrupt");
    fs::write(&path, b"this is not valid kv bytes").unwrap();
    assert!(matches!(
        FileStorage::open(&path),
        Err(StorageError::InvalidData)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"this is not valid kv bytes");
    let _ = fs::remove_file(&path);
}

#[test]
fn remove_drops_key_from_disk() {
    let path = tmp_path("remove");
    {
        let mut s = FileStorage::open(&path).unwrap();
        s.write("k", b"v").unwrap();
        s.remove("k").unwrap();
    }
    let s = FileStorage::open(&path).unwrap();
    assert_eq!(s.read("k"), Ok(None));
    let _ = fs::remove_file(&path);
}

#[test]
fn failed_writes_and_removals_leave_confirmed_value_retryable() {
    let path = tmp_path("retry");
    let mut storage = FileStorage::open(&path).unwrap();
    assert_eq!(storage.write("k", b"old"), Ok(WriteOutcome::Written));
    let temporary = temporary_path(&path);
    fs::create_dir(&temporary).unwrap();
    assert_eq!(storage.write("k", b"old"), Ok(WriteOutcome::Unchanged));
    assert_eq!(storage.write("k", b"new"), Err(StorageError::Io));
    assert_eq!(storage.write("new-key", b"new"), Err(StorageError::Io));
    assert_eq!(storage.remove("k"), Err(StorageError::Io));
    assert_eq!(
        storage.read("k").unwrap().as_deref(),
        Some(b"old".as_slice())
    );
    assert_eq!(storage.read("new-key"), Ok(None));
    fs::remove_dir(&temporary).unwrap();
    assert_eq!(storage.write("k", b"new"), Ok(WriteOutcome::Written));
    storage.remove("k").unwrap();
    assert_eq!(FileStorage::open(&path).unwrap().read("k"), Ok(None));
    fs::remove_file(path).unwrap();
}

#[test]
fn writes_return_before_the_device_sync_and_drop_waits_for_it() {
    let path = tmp_path("background_sync");
    let mut storage = FileStorage::open(&path).unwrap();
    for round in 0..20_u8 {
        storage.write("k", &[round]).unwrap();
        // The rename already happened, so a fresh open sees the bytes.
        assert_eq!(
            FileStorage::open(&path).unwrap().read("k").unwrap(),
            Some(alloc::vec![round])
        );
    }
    assert!(
        storage.syncer.get().is_some(),
        "one worker serves every write"
    );
    drop(storage);
    assert_eq!(
        FileStorage::open(&path).unwrap().read("k").unwrap(),
        Some(alloc::vec![19])
    );
    fs::remove_file(path).unwrap();
}

#[test]
fn streamed_payloads_do_not_allocate_per_chunk_or_replace_a_live_snapshot() {
    let path = tmp_path("snapshots");
    let mut store = FileStorage::open(&path).unwrap();
    store.write("a", b"before").unwrap();
    let payload: Vec<_> = (0..131_073).map(|n| (n % 251) as u8).collect();
    let mut writer = store.writer("blob").unwrap();
    let count = crate::test_support::tracked_allocations(|| {
        for chunk in payload.chunks(223) {
            writer.write_all(chunk).unwrap();
        }
        writer.flush().unwrap();
    });
    assert_eq!(count, 0);
    assert!(store.reader("blob").unwrap().is_none());
    assert_eq!(writer.commit(), Ok(WriteOutcome::Written));
    store.write("z", b"after").unwrap();
    let mut reader = store.reader("blob").unwrap().unwrap();
    let mut result = alloc::vec![0; payload.len()];
    reader.read_exact(&mut result[..1]).unwrap();
    store.write("blob", b"short").unwrap();
    assert_eq!(store.read("blob").unwrap().unwrap(), b"short");
    store.remove("blob").unwrap();
    let count = crate::test_support::tracked_allocations(|| {
        for chunk in result[1..].chunks_mut(4097) {
            reader.read_exact(chunk).unwrap();
        }
        assert_eq!(reader.read(&mut [0u8]), Ok(0));
    });
    assert_eq!(count, 0);
    assert_eq!(result, payload);
    let values = super::super::decode_kv(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values["a"], b"before");
    assert_eq!(values["z"], b"after");
    drop(store);
    fs::remove_file(path).unwrap();
}

#[test]
fn dropping_a_candidate_releases_the_store_for_another_handle() {
    let path = tmp_path("abandon");
    let mut store = FileStorage::open(&path).unwrap();
    store.write("k", b"old").unwrap();
    let mut second = FileStorage::open(&path).unwrap();
    let mut writer = store.writer("k").unwrap();
    writer.write_all(b"unfinished").unwrap();
    writer.flush().unwrap();
    assert_eq!(second.read("k").unwrap().unwrap(), b"old");
    assert!(matches!(second.writer("k"), Err(StorageError::Unavailable)));
    assert_eq!(store.write("k", b"old"), Err(StorageError::Unavailable));
    assert_eq!(second.remove("k"), Err(StorageError::Unavailable));
    drop(writer);
    assert!(!temporary_path(&path).exists());
    second.writer("k").unwrap().commit().unwrap();
    assert_eq!(store.read("k"), Ok(Some(Vec::new())));
    drop((store, second));
    fs::remove_file(path).unwrap();
}

#[test]
fn invalid_directory_never_replaces_the_original_or_leaks_a_candidate() {
    let path = tmp_path("invalid_directory");
    let mut store = FileStorage::open(&path).unwrap();
    for bytes in [
        &b"\x01\0\0\0\x01\0a\xff\xff\xff\xff"[..],
        b"\x02\0\0\0\x01\0a\0\0\0\0\x01\0a\0\0\0\0",
        b"\0\0\0\0trailing",
        b"\x01\0\0\0\x01\0\xff\0\0\0\0",
    ] {
        fs::write(&path, bytes).unwrap();
        assert!(matches!(store.writer("k"), Err(StorageError::InvalidData)));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!temporary_path(&path).exists());
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn temporary_path_never_aliases_a_tmp_extension_destination() {
    let path = Path::new("settings.tmp");
    assert_eq!(temporary_path(path), Path::new("settings.tmp.tmp"));
}

#[test]
fn app_data_dir_validates_name_and_resolves_platform_directory() {
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "bad\0name",
        "C:save.bin",
        "save:ads",
    ] {
        assert!(FileStorage::app_data_dir(bad).is_none(), "{bad:?}");
        assert_eq!(
            FileStorage::open_app_data(bad, "save.bin").err(),
            Some(StorageError::Unavailable)
        );
        assert_eq!(
            FileStorage::open_app_data("mirui-test-app", bad).err(),
            Some(StorageError::Unavailable)
        );
        assert_eq!(
            FileStorage::open_app_data_with(
                bad,
                "save.bin",
                FileStorageOptions::new().with_quarantine_corrupt(true),
            )
            .err(),
            Some(StorageError::Unavailable)
        );
        assert_eq!(
            FileStorage::open_app_data_with(
                "mirui-test-app",
                bad,
                FileStorageOptions::new().with_quarantine_corrupt(true),
            )
            .err(),
            Some(StorageError::Unavailable)
        );
    }
    if let Some(dir) = FileStorage::app_data_dir("mirui-test-app") {
        assert_eq!(
            dir.file_name().and_then(|s| s.to_str()),
            Some("mirui-test-app")
        );
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        assert!(dir.ends_with(Path::new("Library/Application Support/mirui-test-app")));
    }
}

#[test]
fn open_with_quarantine_preserves_corrupt_files_sequentially_and_starts_fresh() {
    let path = tmp_path("quarantine");
    let quarantine = FileStorageOptions::new().with_quarantine_corrupt(true);
    assert!(quarantine.quarantine_corrupt());
    assert!(!FileStorageOptions::default().quarantine_corrupt());

    let clean_quarantines = |base: &Path| {
        let _ = fs::remove_file(base);
        for index in 0..QUARANTINE_LIMIT {
            let mut name = base.as_os_str().to_owned();
            name.push(format!(".corrupt-{index}"));
            let _ = fs::remove_file(PathBuf::from(name));
        }
    };
    clean_quarantines(&path);

    // Valid or missing file opens without quarantining anything.
    let mut opened = FileStorage::open_with(&path, quarantine).unwrap();
    assert!(opened.quarantined.is_none());
    assert_eq!(opened.storage.path(), path.as_path());
    opened.storage.write("ok", b"good").unwrap();
    drop(opened);

    // Default options reject a corrupt store without quarantining it.
    fs::write(&path, b"corrupt-payload-0").unwrap();
    assert_eq!(
        FileStorage::open_with(&path, FileStorageOptions::default()).err(),
        Some(StorageError::InvalidData)
    );
    assert_eq!(fs::read(&path).unwrap(), b"corrupt-payload-0");

    // First corrupt payload moves to .corrupt-0, preserving bytes intact.
    let mut fresh = FileStorage::open_with(&path, quarantine).unwrap();
    let aside0 = fresh.quarantined.expect("first corrupt file quarantined");
    assert_eq!(fs::read(&aside0).unwrap(), b"corrupt-payload-0");
    assert_eq!(fresh.storage.read("ok"), Ok(None));
    fresh.storage.write("ok", b"recovered").unwrap();
    drop(fresh.storage);

    // Second corrupt payload moves to .corrupt-1 without clobbering .corrupt-0.
    fs::write(&path, b"corrupt-payload-1").unwrap();
    let fresh2 = FileStorage::open_with(&path, quarantine).unwrap();
    let aside1 = fresh2.quarantined.expect("second corrupt file quarantined");
    assert_ne!(aside0, aside1);
    assert_eq!(fs::read(aside0.path()).unwrap(), b"corrupt-payload-0");
    assert_eq!(fs::read(aside1.path()).unwrap(), b"corrupt-payload-1");

    // Exhausting all 16 slots fails with Capacity without deleting the file.
    for index in 2..QUARANTINE_LIMIT {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".corrupt-{index}"));
        fs::write(PathBuf::from(name), b"slot").unwrap();
    }
    fs::write(&path, b"corrupt-overflow").unwrap();
    assert_eq!(
        FileStorage::open_with(&path, quarantine).err(),
        Some(StorageError::Capacity)
    );
    assert_eq!(fs::read(&path).unwrap(), b"corrupt-overflow");

    clean_quarantines(&path);

    // Non-InvalidData error (directory at store path) propagates untouched.
    let dir_path = tmp_path("quarantine_dir");
    let _ = fs::remove_dir_all(&dir_path);
    fs::create_dir(&dir_path).unwrap();
    assert_eq!(
        FileStorage::open_with(&dir_path, quarantine).err(),
        Some(StorageError::Io)
    );
    assert!(dir_path.is_dir());
    let _ = fs::remove_dir(&dir_path);
}

#[test]
fn shared_file_storage_serializes_plugin_and_auxiliary_writes() {
    let path = tmp_path("shared_file");
    let shared = FileStorage::open(&path).unwrap().into_shared();
    let mut a = shared.clone();
    let mut b = shared.clone();
    a.write("profile", b"p1").unwrap();
    b.write("run", b"r1").unwrap();
    assert_eq!(
        b.read("profile").unwrap().as_deref(),
        Some(b"p1".as_slice())
    );
    assert_eq!(a.read("run").unwrap().as_deref(), Some(b"r1".as_slice()));
    drop((a, b, shared));
    let reopened = FileStorage::open(&path).unwrap();
    assert_eq!(
        reopened.read("profile").unwrap().as_deref(),
        Some(b"p1".as_slice())
    );
    assert_eq!(
        reopened.read("run").unwrap().as_deref(),
        Some(b"r1".as_slice())
    );
    drop(reopened);
    let _ = fs::remove_file(&path);
}
