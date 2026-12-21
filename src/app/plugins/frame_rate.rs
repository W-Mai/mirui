use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::MonoClock;

/// Mutable frame-rate cap resource read by [`FrameRateCapPlugin`] on every tick.
///
/// `None` disables frame pacing (unlimited); a non-zero value caps ticks to
/// `fps` Hz. Systems and event handlers can update this resource at runtime
/// (for example from a settings menu or via [`crate::app::App::set_frame_rate_limit`])
/// without rebuilding the plugin.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FrameRateLimit(Option<::core::num::NonZeroU32>);

impl FrameRateLimit {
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

    /// Updates the runtime FPS limit (`None` or `Some(0)` disables capping).
    pub fn set_fps(&mut self, fps: Option<u32>) {
        self.0 = fps.and_then(::core::num::NonZeroU32::new);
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

/// Caps logical ticks, including idle and failed drawing attempts. Blocking hosts sleep after surface maintenance; mobile hosts use the same deadline to schedule updates without blocking window events; web hosts skip surplus `requestAnimationFrame` callbacks without blocking.
///
/// Time comes from the `MonoClock` resource, installed automatically on `std`
/// or via `AppBuilder::clock(...)` on `no_std`; without it the cap is a no-op.
/// Update the installed [`FrameRateLimit`] resource at runtime to change or
/// disable the cap dynamically.
///
/// **Inserts**
/// - resource: [`FrameRateLimit`] and private tick pacing state
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build`
pub struct FrameRateCapPlugin {
    initial_limit: FrameRateLimit,
    sleep_ns: fn(u64),
}

pub(crate) struct FramePacing {
    period_ns: u64,
    next_tick_ns: Option<u64>,
    sleep_ns: fn(u64),
}

impl FramePacing {
    fn sync_period(&mut self, period_ns: Option<u64>, now_ns: u64) -> Option<u64> {
        let Some(period_ns) = period_ns else {
            self.period_ns = 0;
            self.next_tick_ns = None;
            return None;
        };
        if self.period_ns != period_ns {
            self.period_ns = period_ns;
            // Re-anchor immediately so increasing FPS never stalls on a stale long deadline.
            if let Some(deadline) = self.next_tick_ns {
                let cap = now_ns.saturating_add(period_ns);
                if deadline > cap {
                    self.next_tick_ns = Some(cap);
                }
            }
        }
        Some(period_ns)
    }

    fn remaining(&self, now_ns: u64) -> u64 {
        if self.period_ns == 0 {
            return 0;
        }
        self.next_tick_ns.unwrap_or(now_ns).saturating_sub(now_ns)
    }

    #[cfg(any(
        test,
        feature = "softbuffer",
        all(feature = "wgpu", any(target_os = "android", target_os = "ios"))
    ))]
    fn remaining_for(&self, now_ns: u64, period_ns: Option<u64>) -> u64 {
        let Some(period_ns) = period_ns else {
            return 0;
        };
        let deadline = self.next_tick_ns.unwrap_or(now_ns);
        deadline
            .min(now_ns.saturating_add(period_ns))
            .saturating_sub(now_ns)
    }

    #[cfg(any(test, all(target_arch = "wasm32", feature = "web-canvas")))]
    fn should_skip(&mut self, now_ns: u64, period_ns: Option<u64>) -> bool {
        let Some(period_ns) = self.sync_period(period_ns, now_ns) else {
            return false;
        };
        let Some(deadline) = self.next_tick_ns else {
            return false;
        };
        // Small tolerance prevents skipping 60 Hz RAF frames when capped at 60 FPS due to timer jitter.
        let tolerance = (period_ns / 8).min(1_500_000);
        now_ns.saturating_add(tolerance) < deadline
    }

    fn complete(&mut self, now_ns: u64, blocking: bool) {
        if self.period_ns == 0 {
            self.next_tick_ns = None;
            return;
        }
        let target = self.next_tick_ns.unwrap_or(now_ns);
        let wait = self.remaining(now_ns);
        if blocking && wait > 0 {
            (self.sleep_ns)(wait);
        }
        self.next_tick_ns = Some(target.max(now_ns).saturating_add(self.period_ns));
    }

    fn complete_for(&mut self, now_ns: u64, period_ns: Option<u64>, blocking: bool) {
        if self.sync_period(period_ns, now_ns).is_none() {
            return;
        }
        self.complete(now_ns, blocking);
    }
}

fn current_period_ns(world: &crate::ecs::World) -> Option<u64> {
    if let Some(limit) = world.resource::<FrameRateLimit>() {
        limit.frame_interval_ns()
    } else {
        world
            .resource::<FramePacing>()
            .and_then(|pacing| (pacing.period_ns > 0).then_some(pacing.period_ns))
    }
}

#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", any(target_os = "android", target_os = "ios"))
))]
pub(crate) fn remaining(world: &crate::ecs::World) -> Option<u64> {
    let now = world.resource::<MonoClock>()?.now_ns();
    let pacing = world.resource::<FramePacing>()?;
    Some(pacing.remaining_for(now, current_period_ns(world)))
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

pub(crate) fn set_limit(world: &mut crate::ecs::World, limit: FrameRateLimit) {
    if let Some(installed) = world.resource_mut::<FrameRateLimit>() {
        *installed = limit;
    } else {
        world.insert_resource(limit);
    }
    if world.resource::<FramePacing>().is_none() {
        #[cfg(feature = "std")]
        world.insert_resource(FramePacing {
            period_ns: limit.frame_interval_ns().unwrap_or(0),
            next_tick_ns: None,
            sleep_ns: std_sleep,
        });
        #[cfg(not(feature = "std"))]
        if limit.fps().is_some() {
            crate::warn!(
                target: "mirui::app",
                "FrameRateLimit set without FrameRateCapPlugin::with_sleep_fn installed; pacing is inactive on no_std"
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
    std::thread::sleep(core::time::Duration::from_nanos(ns));
    #[cfg(target_arch = "wasm32")]
    let _ = ns;
}

impl FrameRateCapPlugin {
    /// Caps pacing to `target_fps` Hz using a custom sleep function (`0` starts
    /// unlimited, matching [`FrameRateLimit::capped`]). On `std` prefer
    /// [`Self::new`]; on `no_std` pass an MCU blocking delay
    /// (`embassy::time::Timer`, `Ets::delay_us`, FreeRTOS `vTaskDelay`).
    pub const fn with_sleep_fn(target_fps: u32, sleep_ns: fn(u64)) -> Self {
        Self {
            initial_limit: FrameRateLimit::capped(target_fps),
            sleep_ns,
        }
    }

    /// Starts unlimited while keeping pacing hooks installed so systems can
    /// enable a cap later through [`FrameRateLimit`].
    pub const fn unlimited_with_sleep_fn(sleep_ns: fn(u64)) -> Self {
        Self {
            initial_limit: FrameRateLimit::unlimited(),
            sleep_ns,
        }
    }

    /// Caps pacing to `target_fps` Hz on `std` targets (`0` starts unlimited,
    /// matching [`FrameRateLimit::capped`]).
    #[cfg(feature = "std")]
    pub const fn new(target_fps: u32) -> Self {
        Self::with_sleep_fn(target_fps, std_sleep)
    }

    /// Starts unlimited on `std` targets; update [`FrameRateLimit`] at runtime
    /// to enable capping.
    #[cfg(feature = "std")]
    pub const fn unlimited() -> Self {
        Self::unlimited_with_sleep_fn(std_sleep)
    }
}

impl Plugin for FrameRateCapPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        app.world.insert_resource(self.initial_limit);
        app.world.insert_resource(FramePacing {
            period_ns: self.initial_limit.frame_interval_ns().unwrap_or(0),
            next_tick_ns: None,
            sleep_ns: self.sleep_ns,
        });
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/app/plugins/frame_rate.rs"]
mod tests;
