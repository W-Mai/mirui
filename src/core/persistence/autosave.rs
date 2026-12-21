use core::time::Duration;

/// An autosave interval supplied as a duration or an integer number of milliseconds.
///
/// Implemented for `Duration` and signed and unsigned integer types. Negative or unrepresentable intervals are rejected.
pub trait IntoDuration: sealed::Sealed {
    /// Convert the interval without truncation. Integer values are milliseconds.
    fn try_into_duration(self) -> Option<Duration>;
}

mod sealed {
    pub trait Sealed {}
}

impl sealed::Sealed for Duration {}

impl IntoDuration for Duration {
    fn try_into_duration(self) -> Option<Duration> {
        Some(self)
    }
}

macro_rules! integer_intervals {
    ($($ty:ty),+ $(,)?) => {$ (
        impl sealed::Sealed for $ty {}

        impl IntoDuration for $ty {
            fn try_into_duration(self) -> Option<Duration> {
                let milliseconds = u128::try_from(self).ok()?;
                let seconds = u64::try_from(milliseconds / 1000).ok()?;
                Some(Duration::new(seconds, ((milliseconds % 1000) as u32) * 1_000_000))
            }
        }
    )+};
}

integer_intervals!(
    u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize
);

#[derive(Default)]
pub(super) struct Autosave {
    interval: Duration,
    elapsed: Duration,
    last_ns: Option<u64>,
}

impl Autosave {
    pub(super) fn configure(&mut self, interval: impl IntoDuration) {
        let Some(interval) = interval.try_into_duration() else {
            crate::warn!(target: "mirui::persistence", "invalid autosave interval; configuration unchanged");
            return;
        };
        self.interval = interval;
        self.reset(None);
    }

    pub(super) fn enabled(&self) -> bool {
        !self.interval.is_zero()
    }

    pub(super) fn reset(&mut self, now_ns: Option<u64>) {
        self.elapsed = Duration::ZERO;
        self.last_ns = now_ns;
    }

    pub(super) fn due(&mut self, now_ns: Option<u64>) -> bool {
        let previous = core::mem::replace(&mut self.last_ns, now_ns);
        let Some((previous, now)) = previous.zip(now_ns) else {
            self.elapsed = Duration::ZERO;
            return false;
        };
        if !self.enabled() {
            return false;
        }
        self.elapsed = self
            .elapsed
            .saturating_add(Duration::from_nanos(now.wrapping_sub(previous)));
        self.elapsed >= self.interval
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/persistence/autosave.rs"]
mod tests;
