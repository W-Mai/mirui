/// Outermost App operation owning a timing sample.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum FrameOperation {
    #[default]
    Tick,
    Update,
    Draw,
    Maintenance,
}

/// Recorded phases within an App operation.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FramePhase {
    Input,
    Systems,
    Layout,
    Render,
    Flush,
    SeedPrev,
}

/// A fixed set of recorded phases. Empty and absent phases are distinct from measured zero duration.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FramePhases(u8);

#[mirui::native]
impl FramePhases {
    pub const fn with(self, phase: FramePhase) -> Self {
        Self(self.0 | (1 << phase as u8))
    }

    pub const fn contains(self, phase: FramePhase) -> bool {
        self.0 & (1 << phase as u8) != 0
    }
}

/// Phase wall times for one closed operation, including failed attempts and excluding work outside these six phases. Values include blocking and instrumentation within each phase; their sum is neither CPU time nor a display interval.
#[mirui::native(opaque, resource)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameTimings {
    values: [u64; 6],
    phases: FramePhases,
    operation: FrameOperation,
    clock_valid: bool,
}

#[mirui::native]
impl FrameTimings {
    pub(crate) fn new(operation: FrameOperation, clock_valid: bool) -> Self {
        Self {
            operation,
            clock_valid,
            ..Self::default()
        }
    }

    pub fn operation(&self) -> FrameOperation {
        self.operation
    }
    pub fn phases(&self) -> FramePhases {
        self.phases
    }
    pub fn clock_valid(&self) -> bool {
        self.clock_valid
    }
    pub fn has_phase(&self, phase: FramePhase) -> bool {
        self.phases.contains(phase)
    }

    #[native(no_panic = "FramePhase discriminant is in 0..6 matching values: [u64; 6]")]
    pub fn phase_ns(&self, phase: FramePhase) -> Option<u64> {
        (self.clock_valid && self.has_phase(phase)).then_some(self.values[phase as usize])
    }

    pub fn phase_wall_ns(&self) -> Option<u64> {
        if !self.clock_valid || self.phases.0 == 0 {
            return None;
        }
        self.values
            .iter()
            .try_fold(0u64, |sum, &value| sum.checked_add(value))
    }

    pub fn input_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::Input)
    }
    pub fn systems_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::Systems)
    }
    pub fn layout_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::Layout)
    }
    pub fn render_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::Render)
    }
    pub fn flush_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::Flush)
    }
    pub fn seed_prev_ns(&self) -> Option<u64> {
        self.phase_ns(FramePhase::SeedPrev)
    }

    pub(crate) fn invalidate_clock(&mut self) {
        self.clock_valid = false;
    }

    pub(crate) fn record(&mut self, phase: FramePhase, start: Option<u64>, end: Option<u64>) {
        self.phases = self.phases.with(phase);
        let elapsed = start.zip(end).and_then(|(a, b)| b.checked_sub(a));
        let value = &mut self.values[phase as usize];
        if let Some(total) = elapsed.and_then(|elapsed| value.checked_add(elapsed)) {
            *value = total;
        } else {
            self.clock_valid = false;
        }
    }

    fn tag(&self) -> u8 {
        ((self.operation as u8) << 6) | self.phases.0
    }
}

/// Result of an App operation; accepted presentation is independent of physical display completion.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum TimingOutcome {
    Completed,
    #[default]
    Idle,
    Suspended,
    Quit,
    Failed,
}

/// Closed operation wall time before reporting and pacing. Instrumentation within the operation remains included. Missing CPU timing is unavailable, not zero.
pub struct TimingSample<'a> {
    pub operation: FrameOperation,
    pub wall_ns: Option<u64>,
    pub thread_cpu_ns: Option<u64>,
    /// Detailed tracing was enabled for this operation; its inline overhead remains in the measurements.
    pub instrumented: bool,
    pub outcome: TimingOutcome,
    pub phases: &'a FrameTimings,
    /// End timestamp in this App's operation clock domain, not a platform presentation timestamp.
    pub finished_at_ns: Option<u64>,
    /// Actual App acceptances during this operation, independent of its final outcome.
    pub accepted_submissions: u64,
    pub(crate) accepted_at_finish: Option<u64>,
}

/// Statistics for samples with exactly the same operation and phase set.
#[derive(Clone, Copy, Debug)]
pub struct PhaseStatistics {
    pub count: usize,
    pub avg_ns: u64,
    pub min_ns: u64,
    pub max_ns: u64,
    pub p99_ns: u64,
}

impl PhaseStatistics {
    pub fn jitter_ns(&self) -> u64 {
        self.max_ns - self.min_ns
    }
}

const CAP: usize = 256;

/// Recent valid, completed phase budgets. One ring retains at most 256 operations; queries select an exact operation and phase set instead of mixing update and draw samples.
pub struct FrameStats {
    samples: alloc::boxed::Box<[u64]>,
    tags: alloc::boxed::Box<[u8]>,
    head: usize,
    len: usize,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            samples: alloc::vec![0; CAP].into_boxed_slice(),
            tags: alloc::vec![0; CAP].into_boxed_slice(),
            head: 0,
            len: 0,
        }
    }
}

impl FrameStats {
    pub(crate) fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub(crate) fn push(&mut self, timings: &FrameTimings) {
        let Some(value) = timings.phase_wall_ns() else {
            return;
        };
        self.samples[self.head] = value;
        self.tags[self.head] = timings.tag();
        self.head = (self.head + 1) % CAP;
        self.len = (self.len + 1).min(CAP);
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn summary(
        &self,
        operation: FrameOperation,
        phases: FramePhases,
    ) -> Option<PhaseStatistics> {
        let tag = ((operation as u8) << 6) | phases.0;
        self.summary_for_tag(tag)
    }

    /// Summary statistics for the phase-set of the most recently recorded completed frame.
    pub fn latest_summary(&self) -> Option<PhaseStatistics> {
        if self.len == 0 {
            return None;
        }
        let latest = (self.head + CAP - 1) % CAP;
        self.summary_for_tag(self.tags[latest])
    }

    fn summary_for_tag(&self, tag: u8) -> Option<PhaseStatistics> {
        let mut count = 0usize;
        let mut sum = 0u128;
        let mut min = u64::MAX;
        // At most 256 samples: nearest-rank p99 is among the largest three.
        let mut largest = [0u64; 3];
        for (&value, &sample_tag) in self.samples[..self.len].iter().zip(&self.tags[..self.len]) {
            if sample_tag != tag {
                continue;
            }
            count += 1;
            sum += u128::from(value);
            min = min.min(value);
            let mut candidate = value;
            for slot in &mut largest {
                if candidate > *slot {
                    core::mem::swap(&mut candidate, slot);
                }
            }
        }
        if count == 0 {
            return None;
        }
        let rank_from_top = count - (count * 99).div_ceil(100);
        Some(PhaseStatistics {
            count,
            avg_ns: (sum / count as u128) as u64,
            min_ns: min,
            max_ns: largest[0],
            p99_ns: largest[rank_from_top],
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ecs/frame_timing.rs"]
mod tests;
