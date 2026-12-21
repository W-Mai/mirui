use super::*;

#[test]
fn elapsed_us_uses_single_source_clock() {
    let _mock = mirui::core::time::mock::install();
    mirui::core::time::mock::set_ns(5_000_000);
    let start = clock_now_ns();
    mirui::core::time::mock::advance_ms(3);
    assert_eq!(elapsed_us_since(start), 3_000);
}

#[test]
fn file_watcher_throttles_and_detects_change_via_mock_clock() {
    let _mock = mirui::core::time::mock::install();
    mirui::core::time::mock::set_ns(1_000_000);

    let path = std::env::temp_dir().join(format!("mirvm-watcher-test-{}.mirx", std::process::id()));
    std::fs::write(&path, b"v1").expect("write initial watch fixture");

    let mut list = file_watcher::WatchList::new();
    list.push(String::from("hud"), path.clone());
    let mut watcher = file_watcher::FileWatcher::new();
    let mut seen = Vec::new();
    list.drain_into(&mut watcher, |tok| seen.push(String::from(tok)));
    assert_eq!(seen, alloc::vec![String::from("hud")]);

    // Mutate file before 120 ms interval elapses -> throttled, no change reported yet.
    std::fs::write(&path, b"v2-longer").expect("update watch fixture");
    mirui::core::time::mock::advance_ms(60);
    assert!(watcher.poll_changed().is_empty());

    // Advance past 120 ms interval -> reports changed token once, then settles.
    mirui::core::time::mock::advance_ms(60);
    assert_eq!(watcher.poll_changed(), alloc::vec![String::from("hud")]);
    mirui::core::time::mock::advance_ms(200);
    assert!(watcher.poll_changed().is_empty());

    let _ = std::fs::remove_file(&path);
}
