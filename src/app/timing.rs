use super::{App, RendererFactory};
use crate::ecs::{
    FrameOperation, FramePhase, FrameStats, FrameTimings, TimingOutcome, TimingSample,
};
use crate::surface::Surface;

#[derive(Default)]
pub(super) struct OperationTiming {
    active: bool,
    measuring: bool,
    reporting: bool,
    requested: bool,
    published: bool,
    start: Option<u64>,
    pub(super) phases: FrameTimings,
    pub(super) outcome: TimingOutcome,
    pub(super) report: bool,
    cpu: bool,
    accepted: u64,
    accepted_last_ns: Option<u64>,
    accepted_last_count: u64,
}

impl OperationTiming {
    pub(super) fn request_timings(&mut self, world: &mut crate::ecs::World, requested: bool) {
        self.requested = requested;
        if !requested && !self.active && !self.report && !crate::core::perf::is_enabled() {
            self.clear_timings(world);
        }
    }

    pub(super) fn clear_timings(&mut self, world: &mut crate::ecs::World) {
        if !self.published {
            return;
        }
        if let Some(current) = world.resource_mut::<FrameTimings>() {
            *current = FrameTimings::default();
        }
        if let Some(stats) = world.resource_mut::<FrameStats>() {
            stats.clear();
        }
        self.published = false;
    }

    pub(super) fn enable_cpu(&mut self) {
        self.cpu = true;
    }

    pub(super) fn record_phase(&mut self, phase: FramePhase, start: Option<u64>, end: Option<u64>) {
        if self.measuring {
            self.phases.record(phase, start, end);
        }
    }
}

impl<B: Surface, F: RendererFactory<B>> App<B, F> {
    /// Request timing samples and statistics without installing a reporter. The request applies to the next outer operation. Releasing it does not disable registered reporters or an active trace capture.
    ///
    /// When no demand remains, the last sample becomes unavailable and the statistics window becomes empty. Capture changes are reconciled at the next App operation; an explicit release outside an operation clears results immediately.
    pub fn request_timings(&mut self, requested: bool) -> &mut Self {
        self.timing.request_timings(&mut self.world, requested);
        self
    }

    fn clear_timings(&mut self) {
        self.timing.clear_timings(&mut self.world);
    }

    pub(super) fn record_acceptance(&mut self) {
        crate::core::perf::accepted();
        if !self.timing.reporting {
            return;
        }
        let now = self.timing_clock_ns();
        self.timing.accepted += 1;
        let Some((last, now)) = self
            .timing
            .accepted_last_ns
            .zip(now)
            .filter(|(last, now)| now >= last)
        else {
            self.timing.accepted_last_ns = None;
            return;
        };
        if now == last {
            self.timing.accepted_last_count += 1;
        } else {
            self.timing.accepted_last_count = 1;
        }
        self.timing.accepted_last_ns = Some(now);
    }

    #[cfg(test)]
    pub(crate) fn enable_timing_reports(&mut self) {
        self.timing.report = true;
    }

    pub(super) fn timing_clock_ns(&self) -> Option<u64> {
        if !self.timing.measuring {
            return None;
        }
        self.world
            .resource::<crate::ecs::MonoClock>()
            .and_then(|clock| (!clock.is_manual()).then(|| clock.now_ns()))
            .or_else(crate::core::time::try_clock_now_ns)
    }

    pub(super) fn timing_clock_fn(&self) -> Option<fn() -> u64> {
        if !self.timing.measuring {
            return None;
        }
        if let Some(clock) = self.world.resource::<crate::ecs::MonoClock>()
            && let Some(clock_fn) = clock.clock_fn()
        {
            return Some(clock_fn);
        }
        crate::core::time::is_clock_installed().then_some(crate::core::time::clock_now_ns)
    }

    pub(super) fn record_phase(&mut self, phase: FramePhase, start: Option<u64>, end: Option<u64>) {
        if !self.timing.measuring {
            return;
        }
        self.timing.phases.record(phase, start, end);
    }

    pub(super) fn timing_outcome(&mut self, outcome: TimingOutcome) {
        if self.timing.measuring && self.timing.outcome != TimingOutcome::Failed {
            self.timing.outcome = outcome;
        }
    }

    pub(super) fn with_timing<R>(
        &mut self,
        kind: FrameOperation,
        action: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.timing.active {
            return action(self);
        }
        self.timing.active = true;
        let instrumented = crate::core::perf::is_enabled();
        let report = self.timing.report || self.timing.requested;
        self.timing.reporting = report;
        self.timing.measuring = report || instrumented;
        if !self.timing.measuring {
            self.clear_timings();
            let result = action(self);
            self.timing.active = false;
            return result;
        }
        self.with_timing_measured(kind, instrumented, report, action)
    }

    #[cold]
    #[inline(never)]
    fn with_timing_measured<R>(
        &mut self,
        kind: FrameOperation,
        instrumented: bool,
        report: bool,
        action: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.timing.phases = FrameTimings::new(
            kind,
            self.world
                .resource::<crate::ecs::MonoClock>()
                .is_some_and(|clock| !clock.is_manual())
                || crate::core::time::is_clock_installed(),
        );
        self.timing.outcome = TimingOutcome::Idle;
        let trace = instrumented
            .then(|| crate::core::perf::operation(self.world.id().diagnostic_id(), kind));
        let measure_cpu =
            self.timing.cpu || (instrumented && crate::core::perf::thread_cpu_time_enabled());
        self.timing.start = report.then(|| self.timing_clock_ns()).flatten();
        if report {
            self.timing.accepted = 0;
            self.timing.accepted_last_ns = self.timing.start;
            self.timing.accepted_last_count = 0;
        }
        let cpu_start = measure_cpu.then(crate::core::perf::cpu::now_ns).flatten();
        let result = action(self);
        let thread_cpu_ns = cpu_start
            .zip(measure_cpu.then(crate::core::perf::cpu::now_ns).flatten())
            .and_then(|(a, b)| b.checked_sub(a));
        let end = report.then(|| self.timing_clock_ns()).flatten();
        let wall_ns = self
            .timing
            .start
            .zip(end)
            .and_then(|(a, b)| b.checked_sub(a));
        if report && wall_ns.is_none() {
            self.timing.phases.invalidate_clock();
        }
        if self.quitting {
            self.timing.outcome = TimingOutcome::Quit;
        } else if self.is_suspended() {
            self.timing.outcome = TimingOutcome::Suspended;
        }
        let phases = self.timing.phases;
        let outcome = self.timing.outcome;
        self.timing.active = false;
        self.timing.measuring = false;
        self.timing.reporting = false;
        let trace_id = trace.and_then(|trace| trace.close_operation(outcome, thread_cpu_ns));
        self.publish_timings(&phases, outcome);
        if report {
            let _context = crate::core::perf::report_context(trace_id);
            let sample = TimingSample {
                operation: kind,
                wall_ns,
                thread_cpu_ns,
                instrumented,
                outcome,
                phases: &phases,
                finished_at_ns: end,
                accepted_submissions: self.timing.accepted,
                accepted_at_finish: self
                    .timing
                    .accepted_last_ns
                    .zip(end)
                    .filter(|(last, end)| last <= end)
                    .map(|(last, end)| {
                        if last == end {
                            self.timing.accepted_last_count
                        } else {
                            0
                        }
                    }),
            };
            for plugin in &mut self.plugins {
                plugin.on_timing(&mut self.world, &sample);
            }
        }
        result
    }

    #[cold]
    #[inline(never)]
    pub(super) fn publish_timings(&mut self, phases: &FrameTimings, outcome: TimingOutcome) {
        self.timing.published = true;
        if let Some(current) = self.world.resource_mut::<FrameTimings>() {
            *current = *phases;
        } else {
            self.world.insert_resource(*phases);
        }
        if outcome == TimingOutcome::Completed && phases.phase_wall_ns().is_some() {
            if let Some(stats) = self.world.resource_mut::<FrameStats>() {
                stats.push(phases);
            } else {
                let mut stats = FrameStats::default();
                stats.push(phases);
                self.world.insert_resource(stats);
            }
        }
    }

    pub(super) fn record_render_result<T>(
        &mut self,
        result: &Result<T, crate::render::RenderError>,
    ) {
        use crate::render::RenderError;
        if let Err(error) = result {
            let outcome = if matches!(
                error,
                RenderError::ResourcePending | RenderError::SurfaceUnavailable
            ) {
                TimingOutcome::Idle
            } else {
                TimingOutcome::Failed
            };
            self.timing_outcome(outcome);
        }
    }
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/app/timing.rs"]
mod tests;
