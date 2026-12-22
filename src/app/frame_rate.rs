use crate::ecs::MonoClock;

/// Mutable frame-rate cap resource read by [`crate::app::App`] on every tick.
///
/// `None` disables frame pacing (unlimited); a non-zero value caps ticks to
/// `fps` Hz. Configure the initial cap with [`crate::app::AppBuilder::max_fps`],
/// update it from host code with [`crate::app::App::set_max_fps`], or mutate
/// the installed `FpsLimit` resource directly from `#[system]` / `#[event]`
/// callbacks via `res!(mut FpsLimit)`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FpsLimit(Option<::core::num::NonZeroU32>);

impl FpsLimit {
    /// Unlimited (uncapped) frame pacing.
    pub const fn unlimited() -> Self {
        Self(None)
    }

    /// Caps pacing to `fps` Hz. Passing `0` yields [`Self::unlimited`].
    pub const fn capped(fps: u32) -> Self {
        Self(::core::num::NonZeroU32::new(fps))
    }

    /// Current FPS limit, or `None` when unlimited.
    pub const fn fps(&self) -> Option<u32> {
        match self.0 {
            Some(fps) => Some(fps.get()),
            None => None,
        }
    }

    /// Updates the runtime FPS limit (`0`, `None`, or [`Self::unlimited`] disables capping).
    pub fn set(&mut self, limit: impl Into<Self>) {
        *self = limit.into();
    }

    /// Target frame interval in nanoseconds, or `None` when unlimited.
    pub const fn frame_interval_ns(&self) -> Option<u64> {
        match self.0 {
            Some(fps) => {
                let ns = 1_000_000_000 / (fps.get() as u64);
                Some(if ns == 0 { 1 } else { ns })
            }
            None => None,
        }
    }
}

impl From<u32> for FpsLimit {
    fn from(fps: u32) -> Self {
        Self::capped(fps)
    }
}

impl From<Option<u32>> for FpsLimit {
    fn from(fps: Option<u32>) -> Self {
        match fps {
            Some(fps) => Self::capped(fps),
            None => Self::unlimited(),
        }
    }
}

impl From<::core::num::NonZeroU32> for FpsLimit {
    fn from(fps: ::core::num::NonZeroU32) -> Self {
        Self(Some(fps))
    }
}

pub(crate) struct FramePacing {
    /// Target timestamp of the last completed capped tick.
    anchor_ns: Option<u64>,
    sleep_ns: fn(u64),
}

impl FramePacing {
    pub(crate) fn new(sleep_ns: fn(u64)) -> Self {
        Self {
            anchor_ns: None,
            sleep_ns,
        }
    }

    #[cfg(any(
        test,
        feature = "softbuffer",
        all(feature = "wgpu", any(target_os = "android", target_os = "ios"))
    ))]
    fn remaining_for(&self, now_ns: u64, period_ns: u64) -> u64 {
        self.anchor_ns.map_or(0, |anchor| {
            anchor.saturating_add(period_ns).saturating_sub(now_ns)
        })
    }

    #[cfg(any(test, all(target_arch = "wasm32", feature = "web-canvas")))]
    fn should_skip(&mut self, now_ns: u64, period_ns: Option<u64>) -> bool {
        let Some(period_ns) = period_ns else {
            self.anchor_ns = None;
            return false;
        };
        let Some(anchor) = self.anchor_ns else {
            return false;
        };
        // Small tolerance prevents skipping 60 Hz RAF frames when capped at 60 FPS due to timer jitter.
        let tolerance = (period_ns / 8).min(1_500_000);
        now_ns.saturating_add(tolerance) < anchor.saturating_add(period_ns)
    }

    fn complete_for(&mut self, now_ns: u64, period_ns: Option<u64>, blocking: bool) {
        let Some(period_ns) = period_ns else {
            self.anchor_ns = None;
            return;
        };
        let target = self
            .anchor_ns
            .map_or(now_ns, |anchor| anchor.saturating_add(period_ns));
        let wait = target.saturating_sub(now_ns);
        if blocking && wait > 0 {
            (self.sleep_ns)(wait);
        }
        self.anchor_ns = Some(target.max(now_ns));
    }
}

fn current_period_ns(world: &crate::ecs::World) -> Option<u64> {
    world
        .resource::<FpsLimit>()
        .and_then(FpsLimit::frame_interval_ns)
}

pub(crate) fn install(world: &mut crate::ecs::World, limit: FpsLimit, sleep_ns: Option<fn(u64)>) {
    world.insert_resource(limit);
    if let Some(sleep_ns) = sleep_ns {
        world.insert_resource(FramePacing::new(sleep_ns));
    } else {
        #[cfg(feature = "std")]
        world.insert_resource(FramePacing::new(std_sleep));
        #[cfg(not(feature = "std"))]
        if limit.fps().is_some() {
            crate::warn!(
                target: "mirui::app",
                "max_fps configured without AppBuilder::sleep(...); pacing is inactive on no_std"
            );
        }
    }
}

#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", any(target_os = "android", target_os = "ios"))
))]
pub(crate) fn remaining(world: &crate::ecs::World) -> Option<u64> {
    let now = world.resource::<MonoClock>()?.now_ns();
    let period_ns = current_period_ns(world)?;
    let pacing = world.resource::<FramePacing>()?;
    Some(pacing.remaining_for(now, period_ns))
}

#[cfg(any(test, all(target_arch = "wasm32", feature = "web-canvas")))]
pub(crate) fn should_skip_frame(world: &mut crate::ecs::World) -> bool {
    let Some(now) = world.resource::<MonoClock>().map(MonoClock::now_ns) else {
        return false;
    };
    let period_ns = current_period_ns(world);
    world
        .resource_mut::<FramePacing>()
        .is_some_and(|pacing| pacing.should_skip(now, period_ns))
}

pub(crate) fn set_limit(world: &mut crate::ecs::World, limit: FpsLimit) {
    if let Some(installed) = world.resource_mut::<FpsLimit>() {
        *installed = limit;
    } else {
        world.insert_resource(limit);
    }
    if let Some(pacing) = world.resource_mut::<FramePacing>() {
        if limit.frame_interval_ns().is_none() {
            pacing.anchor_ns = None;
        }
    } else {
        #[cfg(feature = "std")]
        world.insert_resource(FramePacing::new(std_sleep));
        #[cfg(not(feature = "std"))]
        if limit.fps().is_some() {
            crate::warn!(
                target: "mirui::app",
                "max_fps set without AppBuilder::sleep(...); pacing is inactive on no_std"
            );
        }
    }
}

pub(crate) fn complete(world: &mut crate::ecs::World, blocking: bool) {
    let Some(now) = world.resource::<MonoClock>().map(MonoClock::now_ns) else {
        return;
    };
    let period_ns = current_period_ns(world);
    if let Some(pacing) = world.resource_mut::<FramePacing>() {
        pacing.complete_for(now, period_ns, blocking);
    }
}

#[cfg(feature = "std")]
fn std_sleep(ns: u64) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(::core::time::Duration::from_nanos(ns));
    #[cfg(target_arch = "wasm32")]
    let _ = ns;
}

#[cfg(test)]
#[path = "../../tests/unit/app/frame_rate.rs"]
mod tests;
