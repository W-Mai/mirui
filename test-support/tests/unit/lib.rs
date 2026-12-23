use crate::alloc_track::{
    failing_allocations_after, tracked_allocations, tracked_requests, tracked_storage,
};
use crate::png::{assert_valid_png_bytes, minimal_rgba_png};
use crate::temp::TempDir;

crate::install_tracking_allocator!();

#[test]
fn tracking_allocator_counts_bytes_freed_and_recovers_on_panic() {
    let stats = tracked_storage(|| {
        let mut buf = Vec::<u8>::with_capacity(64);
        buf.push(1);
        drop(buf);
    });
    assert!(stats.count >= 1);
    assert!(stats.dealloc_count >= 1);
    assert_eq!(stats.net_live_allocations(), 0);
    assert_eq!(stats.net_live_bytes(), 0);
    assert!(stats.allocated >= 64);
    assert!(stats.freed >= 64);

    let panicked = std::panic::catch_unwind(|| {
        tracked_allocations(|| {
            let _ = Box::new(42_u64);
            panic!("intentional unwind");
        });
    });
    assert!(panicked.is_err());

    let (count, bytes) = tracked_requests(|| {
        let _x = 1 + 2;
    });
    assert_eq!((count, bytes), (0, 0));
}

#[test]
fn oom_injection_triggers_and_restores_on_unwind() {
    let mut v = Vec::<u8>::new();
    let res = failing_allocations_after(0, || v.try_reserve(64));
    assert!(res.is_err());
    // Restored after closure returns
    assert!(v.try_reserve(64).is_ok());
}

#[test]
fn temp_dir_cleans_up_on_drop_and_png_is_valid() {
    let dir_path = {
        let dir = TempDir::new("mirui-test-support");
        let file = dir.write(
            "nested/sample.png",
            minimal_rgba_png(2, 2, [10, 20, 30, 255]),
        );
        assert!(file.exists());
        let bytes = crate::png::assert_valid_png_file(&file);
        assert_valid_png_bytes(&bytes);
        dir.path().to_path_buf()
    };
    assert!(!dir_path.exists());
}
