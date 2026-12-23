/// Delta time in integer milliseconds — avoids floating point in
/// animation hot paths on targets without an FPU.
#[mirui::native(resource)]
#[derive(Clone, Copy)]
pub struct DeltaTimeMs(pub u16);

#[derive(Clone, Copy, Debug)]
enum ClockSource {
    Fn(fn() -> u64),
    Manual(u64),
}

/// Monotonic simulation clock resource for an [`App`][crate::app::App].
///
/// Animation deltas, gesture recognition, simulated input, timers, scroll
/// inertia, cursor blink, and persistence throttling all read from this
/// resource. A clock can either poll a stateless function pointer
/// (`MonoClock::new` / `MonoClock::from_time_source`) or store an independent
/// per-instance manual timestamp (`MonoClock::manual`) driven by a test,
/// benchmark, or embedding host.
///
/// Wall-clock profiling (`FrameTimings`, `SystemScheduler` timings,
/// `core::perf`, and `core::log`) bypasses `MonoClock::manual` and reads
/// [`crate::core::time`] directly so deterministic simulation time never
/// zeroes out real performance measurements.
#[mirui::native(opaque, resource)]
#[derive(Clone, Copy, Debug)]
pub struct MonoClock {
    source: ClockSource,
    pub last_ns: u64,
    rem_ns: u32,
}

#[mirui::native]
impl MonoClock {
    #[native(skip)]
    pub fn new(clock: fn() -> u64) -> Self {
        let now = clock();
        Self {
            source: ClockSource::Fn(clock),
            last_ns: now,
            rem_ns: 0,
        }
    }

    /// Reads `core::time::clock_now_ns` so ECS timestamps stay in
    /// sync with `mirui::info!` and `trace_span!`.
    pub fn from_time_source() -> Self {
        Self::new(crate::core::time::clock_now_ns)
    }

    /// Create an instance-local manual clock starting at `initial_ns`.
    pub const fn manual(initial_ns: u64) -> Self {
        Self {
            source: ClockSource::Manual(initial_ns),
            last_ns: initial_ns,
            rem_ns: 0,
        }
    }

    /// Return the underlying stateless clock function when backed by one.
    #[native(skip)]
    pub const fn clock_fn(&self) -> Option<fn() -> u64> {
        match self.source {
            ClockSource::Fn(clock) => Some(clock),
            ClockSource::Manual(_) => None,
        }
    }

    /// Return `true` when this clock stores a manual per-instance timestamp.
    pub const fn is_manual(&self) -> bool {
        matches!(self.source, ClockSource::Manual(_))
    }

    /// Set the timestamp of a manual clock (switches the clock to manual mode).
    pub fn set_ns(&mut self, now_ns: u64) {
        self.source = ClockSource::Manual(now_ns);
    }

    /// Set the timestamp of a manual clock in milliseconds (switches the clock to manual mode).
    #[native(skip)]
    pub fn set_ms(&mut self, now_ms: u64) {
        self.set_ns(now_ms.saturating_mul(1_000_000));
    }

    /// Advance a manual clock by `delta_ns`, returning the new timestamp.
    ///
    /// If the clock is currently function-backed, switches to manual mode
    /// starting from the current reading before adding `delta_ns`.
    pub fn advance_ns(&mut self, delta_ns: u64) -> u64 {
        let next = self.now_ns().saturating_add(delta_ns);
        self.source = ClockSource::Manual(next);
        next
    }

    /// Advance a manual clock by `delta_ms` milliseconds, returning the new timestamp in nanoseconds.
    pub fn advance_ms(&mut self, delta_ms: u32) -> u64 {
        self.advance_ns(u64::from(delta_ms).saturating_mul(1_000_000))
    }

    pub fn now_ns(&self) -> u64 {
        match self.source {
            ClockSource::Fn(clock) => clock(),
            ClockSource::Manual(now_ns) => now_ns,
        }
    }

    pub fn now_ms(&self) -> u32 {
        (self.now_ns() / 1_000_000) as u32
    }

    /// Re-anchor the frame baseline to the current clock reading and drop any
    /// carried sub-millisecond remainder (for example after returning from
    /// suspension so paused wall time does not leak into the next frame delta).
    pub fn resync(&mut self) {
        self.last_ns = self.now_ns();
        self.rem_ns = 0;
    }

    #[native(skip)]
    pub(crate) fn step_delta_ms(&mut self, max_ms: u16) -> u16 {
        let now = self.now_ns();
        let elapsed_ns = now.saturating_sub(self.last_ns);
        self.last_ns = now;
        let total_ns = elapsed_ns.saturating_add(u64::from(self.rem_ns));
        let ms = total_ns / 1_000_000;
        let max_ms_u64 = u64::from(max_ms.max(1));
        if ms == 0 {
            self.rem_ns = 0;
            1
        } else if ms >= max_ms_u64 {
            self.rem_ns = 0;
            max_ms.max(1)
        } else {
            self.rem_ns = (total_ns % 1_000_000) as u32;
            ms as u16
        }
    }
}

/// Zero-allocation, `no_std` fixed-timestep accumulator for deterministic simulation loops.
///
/// Accumulates sub-millisecond elapsed nanoseconds from [`MonoClock`] or an external clock,
/// clamps frame spikes (`max_frame_ns`) and per-frame work (`max_substeps`) to prevent
/// spiral-of-death lag, and exposes the remaining fractional blend factor via [`Self::alpha`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedTimestep {
    step_ns: u64,
    max_frame_ns: u64,
    max_substeps: u32,
    accumulator_ns: u64,
    last_ns: Option<u64>,
}

impl FixedTimestep {
    /// Default per-frame delta clamp (100 ms).
    pub const DEFAULT_MAX_FRAME_NS: u64 = 100_000_000;
    /// Default substep limit per frame.
    pub const DEFAULT_MAX_SUBSTEPS: u32 = 8;

    /// Create a fixed-timestep accumulator with a step duration in nanoseconds (`>= 1`).
    pub const fn new(step_ns: u64) -> Self {
        let step_ns = if step_ns == 0 { 1 } else { step_ns };
        Self {
            step_ns,
            max_frame_ns: Self::DEFAULT_MAX_FRAME_NS,
            max_substeps: Self::DEFAULT_MAX_SUBSTEPS,
            accumulator_ns: 0,
            last_ns: None,
        }
    }

    /// Create a fixed-timestep accumulator from an integer tick rate in Hz (`>= 1`).
    pub const fn from_hz(hz: u32) -> Self {
        let hz = if hz == 0 { 1 } else { hz as u64 };
        Self::new((1_000_000_000 + hz / 2) / hz)
    }

    /// Create a fixed-timestep accumulator from a step duration in milliseconds (`>= 1`).
    pub const fn from_ms(step_ms: u32) -> Self {
        let ms = if step_ms == 0 { 1 } else { step_ms as u64 };
        Self::new(ms * 1_000_000)
    }

    /// Clamp individual frame deltas to `max_frame_ns` nanoseconds (`>= 1`) before accumulating.
    pub const fn with_max_frame_ns(mut self, max_frame_ns: u64) -> Self {
        self.max_frame_ns = if max_frame_ns == 0 { 1 } else { max_frame_ns };
        self
    }

    /// Clamp individual frame deltas to `max_frame_ms` milliseconds (`>= 1`) before accumulating.
    pub const fn with_max_frame_ms(self, max_frame_ms: u32) -> Self {
        let ms = if max_frame_ms == 0 {
            1
        } else {
            max_frame_ms as u64
        };
        self.with_max_frame_ns(ms.saturating_mul(1_000_000))
    }

    /// Limit how many simulation substeps a single `advance*` call may return (clamped to `>= 1`).
    pub const fn with_max_substeps(mut self, max_substeps: u32) -> Self {
        self.max_substeps = if max_substeps == 0 { 1 } else { max_substeps };
        self
    }

    /// Fixed simulation step duration in nanoseconds.
    pub const fn step_ns(&self) -> u64 {
        self.step_ns
    }

    /// Per-frame delta clamp in nanoseconds.
    pub const fn max_frame_ns(&self) -> u64 {
        self.max_frame_ns
    }

    /// Maximum simulation substeps returned by a single `advance*` call (`>= 1`).
    pub const fn max_substeps(&self) -> u32 {
        self.max_substeps
    }

    /// Unconsumed sub-step remainder currently stored in the accumulator, in nanoseconds.
    pub const fn accumulator_ns(&self) -> u64 {
        self.accumulator_ns
    }

    /// Normalized interpolation factor `accumulator_ns / step_ns` in `[0, 1)`.
    pub const fn alpha(&self) -> crate::types::Fixed {
        let raw = ((self.accumulator_ns as u128 * 256) / self.step_ns as u128) as i32;
        let clamped = if raw < 0 {
            0
        } else if raw > 255 {
            255
        } else {
            raw
        };
        crate::types::Fixed::from_bits(clamped)
    }

    /// Drop accumulated remainder and clear the anchored timestamp (for example on pause).
    pub fn reset(&mut self) {
        self.accumulator_ns = 0;
        self.last_ns = None;
    }

    /// Drop accumulated remainder and re-anchor the baseline timestamp to `now_ns`.
    pub fn resync(&mut self, now_ns: u64) {
        self.accumulator_ns = 0;
        self.last_ns = Some(now_ns);
    }

    /// Accumulate `delta_ns` (clamped to `max_frame_ns`) and return how many fixed substeps
    /// should run this frame (bounded by `max_substeps`).
    pub fn advance(&mut self, delta_ns: u64) -> u32 {
        let clamped = delta_ns.min(self.max_frame_ns);
        self.accumulator_ns = self.accumulator_ns.saturating_add(clamped);
        let max_substeps = self.max_substeps.max(1);
        let mut steps = 0u32;
        while steps < max_substeps && self.accumulator_ns >= self.step_ns {
            self.accumulator_ns -= self.step_ns;
            steps += 1;
        }
        if self.accumulator_ns >= self.step_ns {
            // Drop unpayable backlog past `max_substeps` to prevent spiral-of-death drift.
            self.accumulator_ns = self.step_ns - 1;
        }
        steps
    }

    /// Advance using an absolute monotonic timestamp in nanoseconds.
    ///
    /// The first call (or the first call after [`Self::reset`]) anchors the baseline and returns `0`.
    pub fn advance_to(&mut self, now_ns: u64) -> u32 {
        let Some(prev) = self.last_ns else {
            self.last_ns = Some(now_ns);
            return 0;
        };
        self.last_ns = Some(now_ns);
        self.advance(now_ns.saturating_sub(prev))
    }

    /// Advance using the current reading of a [`MonoClock`].
    pub fn advance_from_clock(&mut self, clock: &MonoClock) -> u32 {
        self.advance_to(clock.now_ns())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ecs/time.rs"]
mod tests;
