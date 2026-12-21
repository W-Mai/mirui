use super::*;
use crate::ecs::FrameStats;
use crate::ecs::World;
use core::sync::atomic::{AtomicU32, Ordering};

fn run(plugin: &mut BudgetReportPlugin, world: &mut World, frames: u32) {
    for _ in 0..frames {
        <BudgetReportPlugin as Plugin>::on_timing(
            plugin,
            world,
            &crate::ecs::TimingSample {
                operation: crate::ecs::FrameOperation::Tick,
                wall_ns: Some(1),
                thread_cpu_ns: None,
                instrumented: false,
                outcome: crate::ecs::TimingOutcome::Completed,
                phases: &timings(1),
                finished_at_ns: Some(1),
                accepted_submissions: 0,
                accepted_at_finish: Some(0),
            },
        );
    }
}

fn timings(value: u64) -> crate::ecs::FrameTimings {
    let mut t = crate::ecs::FrameTimings::new(crate::ecs::FrameOperation::Tick, true);
    t.record(crate::ecs::FramePhase::Render, Some(0), Some(value));
    t
}

fn fixture(samples: &[u64]) -> World {
    let mut world = World::new();
    let mut stats = FrameStats::default();
    for &v in samples {
        stats.push(&timings(v));
    }
    world.insert_resource(stats);
    world
}

static FIRES_AVG: AtomicU32 = AtomicU32::new(0);
static FIRES_UNDER: AtomicU32 = AtomicU32::new(0);
static FIRES_P99: AtomicU32 = AtomicU32::new(0);
static FIRES_ZERO: AtomicU32 = AtomicU32::new(0);

fn sink_avg(_v: BudgetViolation) {
    FIRES_AVG.fetch_add(1, Ordering::Relaxed);
}
fn sink_under(_v: BudgetViolation) {
    FIRES_UNDER.fetch_add(1, Ordering::Relaxed);
}
fn sink_p99(_v: BudgetViolation) {
    FIRES_P99.fetch_add(1, Ordering::Relaxed);
}
fn sink_zero(_v: BudgetViolation) {
    FIRES_ZERO.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn fires_when_avg_over_budget() {
    FIRES_AVG.store(0, Ordering::Relaxed);
    let mut world = fixture(&[20_000_000; 60]);
    let mut p = BudgetReportPlugin::new(60)
        .with_avg_budget(16_000_000)
        .with_sink(sink_avg);
    run(&mut p, &mut world, 60);
    assert_eq!(FIRES_AVG.load(Ordering::Relaxed), 1);
}

#[test]
fn does_not_fire_under_budget() {
    FIRES_UNDER.store(0, Ordering::Relaxed);
    let mut world = fixture(&[10_000_000; 60]);
    let mut p = BudgetReportPlugin::new(60)
        .with_avg_budget(16_000_000)
        .with_p99_budget(20_000_000)
        .with_sink(sink_under);
    run(&mut p, &mut world, 60);
    assert_eq!(FIRES_UNDER.load(Ordering::Relaxed), 0);
}

#[test]
fn fires_on_p99_alone() {
    FIRES_P99.store(0, Ordering::Relaxed);
    let mut samples = [10_000_000_u64; 256];
    for s in samples.iter_mut().take(10) {
        *s = 50_000_000;
    }
    let mut world = fixture(&samples);
    let mut p = BudgetReportPlugin::new(60)
        .with_p99_budget(20_000_000)
        .with_sink(sink_p99);
    run(&mut p, &mut world, 60);
    assert_eq!(FIRES_P99.load(Ordering::Relaxed), 1);
}

#[test]
fn zero_budget_disables_check() {
    FIRES_ZERO.store(0, Ordering::Relaxed);
    let mut world = fixture(&[100_000_000; 60]);
    let mut p = BudgetReportPlugin::new(60).with_sink(sink_zero);
    run(&mut p, &mut world, 60);
    assert_eq!(FIRES_ZERO.load(Ordering::Relaxed), 0);
}
