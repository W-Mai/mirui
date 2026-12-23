use super::*;

#[test]
fn elapsed_us_uses_single_source_clock() {
    let start = clock_now_ns();
    assert!(elapsed_us_since(start) < 1_000_000);
    assert_eq!(elapsed_us_since(u64::MAX), 0);
}

#[test]
fn file_watcher_throttles_and_detects_change() {
    let dir = mirui_test_support::temp::TempDir::new("mirvm-watcher-test");
    let path = dir.path().join("hud.mirx");
    std::fs::write(&path, b"v1").expect("write initial watch fixture");

    let mut list = file_watcher::WatchList::new();
    list.push(String::from("hud"), path.clone());
    let mut watcher = file_watcher::FileWatcher::new_at(1_000_000);
    let mut seen = Vec::new();
    list.drain_into(&mut watcher, |tok| seen.push(String::from(tok)));
    assert_eq!(seen, alloc::vec![String::from("hud")]);

    // Mutate file before 120 ms interval elapses -> throttled, no change reported yet.
    std::fs::write(&path, b"v2-longer").expect("update watch fixture");
    assert!(watcher.poll_changed_at(61_000_000).is_empty());

    // Advance past 120 ms interval -> reports changed token once, then settles.
    assert_eq!(
        watcher.poll_changed_at(121_000_000),
        alloc::vec![String::from("hud")]
    );
    assert!(watcher.poll_changed_at(321_000_000).is_empty());
}
