use super::{FrameOperation, SummaryWindow};

#[test]
fn acceptance_windows_use_events_instead_of_operation_outcomes() {
    use crate::ecs::{FrameTimings, TimingOutcome, TimingSample};
    let mut window = SummaryWindow::default();
    let phases = FrameTimings::new(FrameOperation::Draw, true);
    let observe = |window: &mut SummaryWindow, end, count, boundary| {
        window.observe_sample(&TimingSample {
            operation: FrameOperation::Draw,
            wall_ns: Some(1),
            thread_cpu_ns: None,
            instrumented: false,
            // A later failure does not erase earlier successful acceptances.
            outcome: TimingOutcome::Failed,
            phases: &phases,
            finished_at_ns: Some(end),
            accepted_submissions: count,
            accepted_at_finish: boundary,
        });
    };
    observe(&mut window, 10, 7, Some(2));
    observe(&mut window, 20, 3, Some(1));
    assert_eq!(window.close(), ([0, 0, 1, 0, 4], Some(10)));
    observe(&mut window, 20, 2, Some(2));
    observe(&mut window, 30, 0, Some(0));
    assert_eq!(window.close(), ([0, 0, 2, 0, 3], Some(10)));
    observe(&mut window, 40, 1, None);
    assert_eq!(window.close(), ([0; 5], None));
    observe(&mut window, 50, 2, Some(0));
    assert_eq!(window.close(), ([0, 0, 1, 0, 2], Some(10)));
}

#[test]
fn rate_windows_count_boundaries_once() {
    let mut window = SummaryWindow::default();
    window.observe(Some(0), FrameOperation::Tick);
    assert_eq!(window.close(), ([0; 5], None));
    window.observe(Some(10), FrameOperation::Tick);
    window.observe(Some(20), FrameOperation::Tick);
    assert_eq!(window.close(), ([2, 0, 0, 0, 0], Some(20)));
    window.observe(Some(30), FrameOperation::Tick);
    window.observe(Some(40), FrameOperation::Tick);
    assert_eq!(window.close(), ([2, 0, 0, 0, 0], Some(20)));
}

#[test]
fn equal_timestamps_remain_in_the_next_half_open_window() {
    let mut window = SummaryWindow::default();
    for t in [10, 10, 20, 20, 20] {
        window.observe(Some(t), FrameOperation::Tick);
    }
    assert_eq!(window.close(), ([2, 0, 0, 0, 0], Some(10)));
    assert_eq!(window.close(), ([0; 5], None));
    window.observe(Some(30), FrameOperation::Tick);
    assert_eq!(window.close(), ([3, 0, 0, 0, 0], Some(10)));
}

#[test]
fn missing_or_rewound_clock_invalidates_the_entire_window() {
    for gap in [None, Some(5)] {
        let mut window = SummaryWindow::default();
        window.observe(Some(10), FrameOperation::Tick);
        window.observe(gap, FrameOperation::Tick);
        window.observe(Some(20), FrameOperation::Tick);
        assert_eq!(window.close(), ([0; 5], None));
        window.observe(Some(30), FrameOperation::Tick);
        assert_eq!(window.close(), ([1, 0, 0, 0, 0], Some(10)));
    }
}
