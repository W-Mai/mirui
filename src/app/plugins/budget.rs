use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;

/// Watches `FrameStats` and fires a sink whenever avg or p99
/// recorded phase wall time exceeds a configured budget. `budget_*_ns = 0`
/// disables that threshold.
///
/// **Inserts**
/// - resource: `FrameStats` (via `enable_timing_reports`)
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build`, `on_timing` (every `operations_per_check` completed operations, reads
///   `FrameStats` and may invoke the sink)
pub struct BudgetReportPlugin {
    operations_per_check: u32,
    operation_count: u32,
    budget_avg_ns: u64,
    budget_p99_ns: u64,
    on_violation: fn(report: BudgetViolation),
}

/// Snapshot handed to the [`BudgetReportPlugin`] sink when a
/// threshold is breached. Sinks may compare `avg_ns` / `p99_ns`
/// against `budget_avg_ns` / `budget_p99_ns` to format the message.
pub struct BudgetViolation {
    pub operation: crate::ecs::FrameOperation,
    pub phases: crate::ecs::FramePhases,
    pub avg_ns: u64,
    pub p99_ns: u64,
    pub jitter_ns: u64,
    pub budget_avg_ns: u64,
    pub budget_p99_ns: u64,
}

impl BudgetReportPlugin {
    /// Check the current operation's phase budget every `operations_per_check` completed operations.
    pub fn new(operations_per_check: u32) -> Self {
        Self {
            operations_per_check: operations_per_check.max(1),
            operation_count: 0,
            budget_avg_ns: 0,
            budget_p99_ns: 0,
            on_violation: default_violation,
        }
    }

    pub fn with_avg_budget(mut self, ns: u64) -> Self {
        self.budget_avg_ns = ns;
        self
    }

    pub fn with_p99_budget(mut self, ns: u64) -> Self {
        self.budget_p99_ns = ns;
        self
    }

    pub fn with_sink(mut self, sink: fn(BudgetViolation)) -> Self {
        self.on_violation = sink;
        self
    }
}

impl Default for BudgetReportPlugin {
    fn default() -> Self {
        Self::new(60)
    }
}

impl Plugin for BudgetReportPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        app.enable_timing_reports();
    }

    fn on_timing(&mut self, world: &mut World, sample: &crate::ecs::TimingSample<'_>) {
        if sample.outcome != crate::ecs::TimingOutcome::Completed
            || sample.phases.phase_wall_ns().is_none()
        {
            return;
        }
        self.operation_count += 1;
        if self.operation_count < self.operations_per_check {
            return;
        }
        self.operation_count = 0;
        let Some(stats) = world.resource::<crate::ecs::FrameStats>() else {
            return;
        };
        let Some(stats) = stats.summary(sample.operation, sample.phases.phases()) else {
            return;
        };
        let avg = stats.avg_ns;
        let p99 = stats.p99_ns;
        let avg_over = self.budget_avg_ns != 0 && avg > self.budget_avg_ns;
        let p99_over = self.budget_p99_ns != 0 && p99 > self.budget_p99_ns;
        if avg_over || p99_over {
            (self.on_violation)(BudgetViolation {
                operation: sample.operation,
                phases: sample.phases.phases(),
                avg_ns: avg,
                p99_ns: p99,
                jitter_ns: stats.jitter_ns(),
                budget_avg_ns: self.budget_avg_ns,
                budget_p99_ns: self.budget_p99_ns,
            });
        }
    }
}

fn default_violation(v: BudgetViolation) {
    crate::warn!(
        target: "mirui::budget",
        "{:?} {:?} phase budget avg {}us (budget {}us) p99 {}us (budget {}us) jitter {}us",
        v.operation,
        v.phases,
        v.avg_ns / 1000,
        v.budget_avg_ns / 1000,
        v.p99_ns / 1000,
        v.budget_p99_ns / 1000,
        v.jitter_ns / 1000,
    );
}

#[cfg(test)]
#[path = "../../../tests/unit/app/plugins/budget.rs"]
mod tests;
