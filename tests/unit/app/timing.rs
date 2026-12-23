use super::*;
use crate::app::plugin::Plugin;
use crate::ecs::World;
use std::{cell::RefCell, rc::Rc};

std::thread_local! {
    static CLOCK_READS: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

fn counted_clock() -> u64 {
    CLOCK_READS.with(|reads| {
        let next = reads.get() + 1;
        reads.set(next);
        next
    })
}

fn record_input<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) {
    let start = app.timing_clock_ns();
    app.record_phase(FramePhase::Input, start, app.timing_clock_ns());
    app.timing_outcome(TimingOutcome::Completed);
}

#[test]
fn absent_demand_skips_measurement_resources_and_clock_reads() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::headless(8, 8);
    app.add_resource(crate::ecs::MonoClock::new(counted_clock));
    CLOCK_READS.with(|reads| reads.set(0));
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..100 {
                app.with_timing(FrameOperation::Tick, record_input);
            }
        }),
        0
    );
    CLOCK_READS.with(|reads| assert_eq!(reads.get(), 0));
    assert!(app.world.resource::<FrameTimings>().is_none());
    assert!(app.world.resource::<FrameStats>().is_none());
}

#[test]
fn explicit_release_invalidates_results_and_reuses_statistics_storage() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::headless(8, 8);
    app.add_resource(crate::ecs::MonoClock::new(counted_clock));
    app.request_timings(true);
    app.with_timing(FrameOperation::Tick, |app| {
        record_input(app);
        app.with_timing(FrameOperation::Draw, record_input);
    });
    assert_eq!(
        app.world.resource::<FrameTimings>().unwrap().operation(),
        FrameOperation::Tick
    );
    let stats = app.world.resource::<FrameStats>().unwrap() as *const FrameStats;
    assert_eq!(app.world.resource::<FrameStats>().unwrap().len(), 1);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            app.request_timings(false);
            assert!(
                app.world
                    .resource::<FrameTimings>()
                    .unwrap()
                    .phase_wall_ns()
                    .is_none()
            );
            assert!(app.world.resource::<FrameStats>().unwrap().is_empty());
            app.request_timings(true);
            app.with_timing(FrameOperation::Tick, record_input);
        }),
        0
    );
    assert_eq!(
        stats,
        app.world.resource::<FrameStats>().unwrap() as *const FrameStats
    );
    assert_eq!(app.world.resource::<FrameStats>().unwrap().len(), 1);
}

#[test]
fn requests_during_operations_apply_at_the_next_outer_boundary() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::headless(8, 8);
    app.add_resource(crate::ecs::MonoClock::new(counted_clock));
    app.with_timing(FrameOperation::Tick, |app| {
        app.request_timings(true);
        app.with_timing(FrameOperation::Draw, record_input);
        assert!(app.timing_clock_ns().is_none());
    });
    assert!(app.world.resource::<FrameTimings>().is_none());
    app.with_timing(FrameOperation::Tick, |app| {
        app.request_timings(false);
        record_input(app);
    });
    assert!(
        app.world
            .resource::<FrameTimings>()
            .unwrap()
            .phase_wall_ns()
            .is_some()
    );
    app.with_timing(FrameOperation::Draw, record_input);
    assert!(
        app.world
            .resource::<FrameTimings>()
            .unwrap()
            .phase_wall_ns()
            .is_none()
    );
    assert!(app.world.resource::<FrameStats>().unwrap().is_empty());
}

#[test]
fn explicit_release_preserves_reporter_demand_and_apps_are_independent() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut first = App::headless(8, 8);
    let mut second = App::headless(8, 8);
    first.add_resource(crate::ecs::MonoClock::new(counted_clock));
    first.add_plugin(Samples(Rc::new(RefCell::new(Vec::new()))));
    first.enable_timing_reports();
    first.request_timings(false);
    first.with_timing(FrameOperation::Tick, record_input);
    second.with_timing(FrameOperation::Tick, record_input);
    assert!(
        first
            .world
            .resource::<FrameTimings>()
            .unwrap()
            .phase_wall_ns()
            .is_some()
    );
    assert!(second.world.resource::<FrameTimings>().is_none());
}

#[test]
fn post_render_remains_active_without_fabricating_a_duration() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    struct RenderSamples(Rc<RefCell<Vec<Option<u64>>>>);
    impl Plugin for RenderSamples {
        fn build(&mut self, _: &mut crate::app::PluginContext<'_>) {}
        fn post_render(&mut self, _: &mut World, nanos: Option<u64>) {
            self.0.borrow_mut().push(nanos);
        }
    }
    let mut app = App::headless(8, 8);
    app.spawn_root().id();
    app.add_resource(crate::ecs::MonoClock::new(counted_clock));
    let values = Rc::new(RefCell::new(Vec::new()));
    app.add_plugin(RenderSamples(values.clone()));
    app.render().unwrap();
    app.request_timings(true).render().unwrap();
    app.request_timings(false).render().unwrap();
    let values = values.borrow();
    assert_eq!(values.len(), 3);
    assert_eq!(values[0], None);
    assert!(values[1].is_some());
    assert_eq!(values[2], None);
}

struct Samples(Rc<RefCell<Vec<(u64, TimingOutcome)>>>);

impl Plugin for Samples {
    fn build(&mut self, app: &mut crate::app::PluginContext<'_>) {
        app.request_timings(true);
    }
    fn on_timing(&mut self, _: &mut World, sample: &TimingSample<'_>) {
        self.0
            .borrow_mut()
            .push((sample.accepted_submissions, sample.outcome));
    }
}

#[test]
fn nested_draws_count_actual_acceptances_even_before_later_failure() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::headless(8, 8);
    app.spawn_root().id();
    let samples = Rc::new(RefCell::new(Vec::new()));
    app.add_plugin(Samples(samples.clone()));
    app.with_timing(FrameOperation::Tick, |app| {
        app.render().unwrap();
        app.render().unwrap();
        app.timing_outcome(TimingOutcome::Failed);
    });
    app.render_dirty().unwrap();
    assert_eq!(
        &*samples.borrow(),
        &[(2, TimingOutcome::Failed), (0, TimingOutcome::Idle)]
    );
}

#[test]
fn manual_clock_keeps_wall_timing_from_core_time() {
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(16, 16))
        .manual_clock()
        .build();
    app.spawn_root().id();
    let captured = Rc::new(RefCell::new(Vec::new()));
    struct WallCapture(Rc<RefCell<Vec<(Option<u64>, Option<u64>)>>>);
    impl Plugin for WallCapture {
        fn build(&mut self, app: &mut crate::app::PluginContext<'_>) {
            app.request_timings(true);
        }
        fn on_timing(&mut self, _: &mut World, sample: &TimingSample<'_>) {
            self.0
                .borrow_mut()
                .push((sample.wall_ns, sample.phases.phase_wall_ns()));
        }
    }
    app.add_plugin(WallCapture(captured.clone()));
    app.render().unwrap();
    // Simulation clock stayed frozen at 0 ns while wall-clock timing still measured real ns.
    assert_eq!(
        app.world
            .resource::<crate::ecs::MonoClock>()
            .unwrap()
            .now_ns(),
        0
    );
    let samples = captured.borrow();
    assert_eq!(samples.len(), 1);
    let (wall_ns, phase_wall_ns) = samples[0];
    assert!(wall_ns.is_some());
    assert!(phase_wall_ns.is_some());
    assert!(
        app.world
            .resource::<FrameTimings>()
            .unwrap()
            .phase_wall_ns()
            .is_some()
    );
}
