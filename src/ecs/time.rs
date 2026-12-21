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

/// Monotonic clock resource for an [`App`][crate::app::App].
///
/// Animation, gesture recognition, simulated input, timers, and render timing
/// all read from this resource. A clock can either poll a stateless function
/// pointer (`MonoClock::new` / `MonoClock::from_time_source`) or store an
/// independent per-instance manual timestamp (`MonoClock::manual`) driven by
/// an embedding host.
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
