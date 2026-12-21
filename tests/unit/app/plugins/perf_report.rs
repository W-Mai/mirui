use super::*;
use crate::app::App;

#[test]
fn reports_borrow_reused_storage_and_duplicate_consumers_do_not_reset_it() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::headless(8, 8);
    app.spawn_root().id();
    app.add_plugin(PerfReportPlugin::new(1).with_sink(|report| {
        assert_eq!(report.operations, 1);
        assert!(report.stage_stats.iter().any(|s| s.name == "frame.full"));
    }));
    app.world.resource_mut::<PerfResetFlag>().unwrap().0 = true;
    app.add_plugin(PerfReportPlugin::new(1).with_sink(|_| panic!("second consumer ran")));
    assert!(app.world.resource::<PerfResetFlag>().unwrap().0);
    app.render().unwrap();
    let allocations = crate::test_support::tracked_allocations(|| app.render().unwrap());
    assert_eq!(allocations, 0);
}
