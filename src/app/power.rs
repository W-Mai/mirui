//! System-level multi-level low-power, ambient (AOD), and standby management.
//!
//! Unifies [`crate::app::App::suspend`], [`crate::app::App::resume`],
//! [`crate::app::plugins::AutoSuspendPlugin`], [`crate::core::persistence::PersistencePlugin`],
//! declarative [`KeepAwake`] wake locks, and zero-allocation [`crate::app::App::next_wake_ns`]
//! sleep scheduling under a single ordered [`PowerLevel`] hierarchy.

use crate::core::reactive::Signal;
use crate::ecs::{Entity, World};
use crate::ui::layers::AppLayers;

/// System-wide ordered power states from full interactive operation to deep sleep.
///
/// Ordering encodes depth (`Active < Dimmed < Ambient < Standby < DeepSleep`):
/// - [`Active`][Self::Active]: full framerate, brightness, animations, and timers.
/// - [`Dimmed`][Self::Dimmed]: pre-standby dim; still interactive with optional FPS/brightness reduction.
/// - [`Ambient`][Self::Ambient]: Always-On Display (AOD); high-FPS property animations pause while
///   low-rate timers and wall/RTC monotonic time stay live for clock faces.
/// - [`Standby`][Self::Standby]: light sleep (`App::is_suspended() == true`); rendering, audio,
///   and normal ticks pause while RAM and Models remain intact for millisecond wake.
/// - [`DeepSleep`][Self::DeepSleep]: deep sleep / power-off (`App::is_suspended() == true`);
///   persistence flushes before the platform cuts rails or enters µA RTC sleep.
#[mirui::native]
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PowerLevel {
    #[default]
    Active = 0,
    Dimmed = 1,
    Ambient = 2,
    Standby = 3,
    DeepSleep = 4,
}

impl PowerLevel {
    /// Convert a wire / serialized byte (`0..=4`) into a [`PowerLevel`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Active),
            1 => Some(Self::Dimmed),
            2 => Some(Self::Ambient),
            3 => Some(Self::Standby),
            4 => Some(Self::DeepSleep),
            _ => None,
        }
    }
}

#[mirui::native]
impl PowerLevel {
    /// Returns `true` when normal UI ticks and rendering are suspended (`Standby` or `DeepSleep`).
    #[inline]
    pub const fn is_suspended(self) -> bool {
        matches!(self, Self::Standby | Self::DeepSleep)
    }

    /// Returns `true` when the display accepts direct interactive UI events (`Active` or `Dimmed`).
    #[inline]
    pub const fn is_interactive(self) -> bool {
        matches!(self, Self::Active | Self::Dimmed)
    }

    /// Returns `true` when continuous high-FPS property animations should pause (`Ambient` or deeper).
    #[inline]
    pub const fn pauses_animations(self) -> bool {
        matches!(self, Self::Ambient | Self::Standby | Self::DeepSleep)
    }
}

/// Configurable idle timeout ladder and wake behavior installed on [`crate::app::App`].
///
/// All timeouts default to `None` so applications opt in explicitly to automatic
/// idle escalation without altering default test or desktop behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerPolicy {
    /// Idle time before escalating from `Active` to `Dimmed`.
    pub dim_after_ms: Option<u32>,
    /// Idle time before escalating to `Ambient` (AOD).
    pub ambient_after_ms: Option<u32>,
    /// Idle time before escalating to `Standby` (light sleep).
    pub standby_after_ms: Option<u32>,
    /// Idle time before escalating to `DeepSleep`.
    pub deep_sleep_after_ms: Option<u32>,
    /// Wake back to `Active` automatically when user input arrives.
    pub wake_on_input: bool,
    /// When waking from `Ambient` or `Standby` via `PointerDown`, suppress the
    /// entire pointer gesture (`PointerDown..PointerUp/Cancel`) so the waking tap
    /// never accidentally activates an underlying widget or leaks orphan `Move`/`Up` events.
    pub absorb_wake_tap: bool,
    /// Suppress automatic escalation into `DeepSleep` (for example while a USB/BLE
    /// Live-Link debugging session is attached).
    pub inhibit_deep_sleep: bool,
}

impl Default for PowerPolicy {
    fn default() -> Self {
        Self {
            dim_after_ms: None,
            ambient_after_ms: None,
            standby_after_ms: None,
            deep_sleep_after_ms: None,
            wake_on_input: true,
            absorb_wake_tap: true,
            inhibit_deep_sleep: false,
        }
    }
}

impl PowerPolicy {
    /// Create a policy with no automatic idle escalation (`wake_on_input = true`,
    /// `absorb_wake_tap = true`).
    #[inline]
    pub const fn manual() -> Self {
        Self {
            dim_after_ms: None,
            ambient_after_ms: None,
            standby_after_ms: None,
            deep_sleep_after_ms: None,
            wake_on_input: true,
            absorb_wake_tap: true,
            inhibit_deep_sleep: false,
        }
    }

    /// Sensible wearable / watch idle ladder (`10s Dimmed -> 20s Ambient -> 60s Standby -> 5m DeepSleep`).
    #[inline]
    pub const fn wearable() -> Self {
        Self {
            dim_after_ms: Some(10_000),
            ambient_after_ms: Some(20_000),
            standby_after_ms: Some(60_000),
            deep_sleep_after_ms: Some(300_000),
            wake_on_input: true,
            absorb_wake_tap: true,
            inhibit_deep_sleep: false,
        }
    }

    #[inline]
    #[must_use]
    pub const fn dim_after_ms(mut self, ms: Option<u32>) -> Self {
        self.dim_after_ms = ms;
        self
    }

    #[inline]
    #[must_use]
    pub const fn ambient_after_ms(mut self, ms: Option<u32>) -> Self {
        self.ambient_after_ms = ms;
        self
    }

    #[inline]
    #[must_use]
    pub const fn standby_after_ms(mut self, ms: Option<u32>) -> Self {
        self.standby_after_ms = ms;
        self
    }

    #[inline]
    #[must_use]
    pub const fn deep_sleep_after_ms(mut self, ms: Option<u32>) -> Self {
        self.deep_sleep_after_ms = ms;
        self
    }

    #[inline]
    #[must_use]
    pub const fn wake_on_input(mut self, enabled: bool) -> Self {
        self.wake_on_input = enabled;
        self
    }

    #[inline]
    #[must_use]
    pub const fn absorb_wake_tap(mut self, enabled: bool) -> Self {
        self.absorb_wake_tap = enabled;
        self
    }

    #[inline]
    #[must_use]
    pub const fn inhibit_deep_sleep(mut self, inhibited: bool) -> Self {
        self.inhibit_deep_sleep = inhibited;
        self
    }

    /// Compute the target idle [`PowerLevel`] for `idle_ms`, clamped by
    /// `max_allowed` (derived from mounted visible [`KeepAwake`] locks and
    /// `inhibit_deep_sleep`).
    #[inline]
    pub const fn target_level_for(&self, idle_ms: u64, max_allowed: PowerLevel) -> PowerLevel {
        let mut target = PowerLevel::Active;
        if let Some(ms) = self.dim_after_ms
            && idle_ms >= ms as u64
        {
            target = PowerLevel::Dimmed;
        }
        if let Some(ms) = self.ambient_after_ms
            && idle_ms >= ms as u64
        {
            target = PowerLevel::Ambient;
        }
        if let Some(ms) = self.standby_after_ms
            && idle_ms >= ms as u64
        {
            target = PowerLevel::Standby;
        }
        if !self.inhibit_deep_sleep
            && let Some(ms) = self.deep_sleep_after_ms
            && idle_ms >= ms as u64
        {
            target = PowerLevel::DeepSleep;
        }
        let capped = if self.inhibit_deep_sleep && matches!(max_allowed, PowerLevel::DeepSleep) {
            PowerLevel::Standby
        } else {
            max_allowed
        };
        if (target as u8) <= (capped as u8) {
            target
        } else {
            capped
        }
    }

    /// Compute remaining nanoseconds until the next automatic idle escalation
    /// deeper than `current` (and allowed by `max_allowed`), or `None` if no
    /// further automatic transition can occur.
    #[inline]
    pub const fn next_transition_ns(
        &self,
        current: PowerLevel,
        idle_ns: u64,
        max_allowed: PowerLevel,
    ) -> Option<u64> {
        let cap = if self.inhibit_deep_sleep && matches!(max_allowed, PowerLevel::DeepSleep) {
            PowerLevel::Standby
        } else {
            max_allowed
        };
        if (current as u8) >= (cap as u8) {
            return None;
        }
        let candidates: [(PowerLevel, Option<u32>); 4] = [
            (PowerLevel::Dimmed, self.dim_after_ms),
            (PowerLevel::Ambient, self.ambient_after_ms),
            (PowerLevel::Standby, self.standby_after_ms),
            (PowerLevel::DeepSleep, self.deep_sleep_after_ms),
        ];
        let mut best: Option<u64> = None;
        let mut i = 0;
        while i < candidates.len() {
            let (level, threshold_ms) = candidates[i];
            if (level as u8) > (current as u8)
                && (level as u8) <= (cap as u8)
                && let Some(ms) = threshold_ms
            {
                let target_ns = (ms as u64).saturating_mul(1_000_000);
                let rem = target_ns.saturating_sub(idle_ns);
                best = match best {
                    Some(prev) if prev <= rem => Some(prev),
                    _ => Some(rem),
                };
            }
            i += 1;
        }
        best
    }
}

/// Reactive power-level signal published by [`crate::app::App`].
///
/// Views can subscribe via `res!(PowerLevelSignal).get()` to render minimal
/// Always-On Display layouts in [`PowerLevel::Ambient`] or pause decorative UI.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct PowerLevelSignal(Signal<PowerLevel>);

impl Default for PowerLevelSignal {
    fn default() -> Self {
        Self::new(PowerLevel::Active)
    }
}

#[mirui::native]
impl PowerLevelSignal {
    pub(crate) fn new(initial: PowerLevel) -> Self {
        Self(Signal::new(initial))
    }

    /// Read the current power level and subscribe the active reactive owner.
    pub fn get(&self) -> PowerLevel {
        self.0.get()
    }

    /// Read the current power level without creating a reactive dependency.
    pub fn get_untracked(&self) -> PowerLevel {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: PowerLevel) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Declarative ECS wake-lock component preventing automatic idle escalation
/// past `min_level` while attached to a **mounted, effectively visible** widget.
///
/// Entities that are hidden (`Hidden`, inactive `TabContent` branches, hidden
/// popovers/follow-bounds) or detached from active layers (such as pooled
/// `LazyList` rows) never hold a wake lock.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepAwake {
    pub min_level: PowerLevel,
}

#[mirui::native]
impl Default for KeepAwake {
    fn default() -> Self {
        Self::active()
    }
}

#[mirui::native]
impl KeepAwake {
    /// Prevent automatic idle escalation past [`PowerLevel::Active`].
    #[inline]
    pub const fn active() -> Self {
        Self {
            min_level: PowerLevel::Active,
        }
    }

    /// Prevent automatic idle escalation deeper than `min_level`.
    #[inline]
    pub const fn at_least(min_level: PowerLevel) -> Self {
        Self { min_level }
    }
}

/// Deferred `World` resource inserted by `commands.set_power_level(...)` /
/// `commands.wake()` and drained by [`crate::app::App`] at input/frame boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingPowerLevel(pub(crate) PowerLevel);

#[mirui::native(name = "power")]
impl crate::ecs::commands::DeferredCommands<'_> {
    /// Request transitioning the application to `level` at the next boundary.
    pub fn set_power_level(&mut self, level: PowerLevel) {
        self.insert_resource(PendingPowerLevel(level));
    }

    /// Wake the application back to [`PowerLevel::Active`] and reset the idle clock.
    pub fn wake(&mut self) {
        self.insert_resource(PendingPowerLevel(PowerLevel::Active));
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve a deferred power-level transition (`commands.set_power_level(...)`).
    pub const fn set_power_level(self) -> Self {
        self.insert_resource::<PendingPowerLevel>(1)
    }

    /// Reserve a deferred wake request (`commands.wake()`).
    pub const fn wake(self) -> Self {
        self.insert_resource::<PendingPowerLevel>(1)
    }
}

/// Return `true` iff `entity` is alive, belongs to an active mounted layer in
/// `layers`, and neither `entity` nor any ancestor up to that layer root is
/// effectively hidden. Zero heap allocations.
pub(crate) fn is_mounted_and_visible(world: &World, layers: &AppLayers, entity: Entity) -> bool {
    if !world.is_alive(entity) {
        return false;
    }
    let mut cur = entity;
    let mut depth = 0usize;
    loop {
        if crate::ui::branch::is_effectively_hidden(world, cur) {
            return false;
        }
        if layers.stage() == Some(cur) || layers.bottom_up().any(|(_, root)| root == cur) {
            return true;
        }
        match world.get::<crate::ui::Parent>(cur) {
            Some(parent) => {
                cur = parent.0;
                depth += 1;
                if depth > 256 {
                    return false;
                }
            }
            None => return false,
        }
    }
}

/// Scan mounted, effectively visible [`KeepAwake`] components in-place with
/// zero heap allocations and return the deepest allowed automatic idle level.
pub(crate) fn effective_max_idle_level(world: &World, layers: &AppLayers) -> PowerLevel {
    let mut deepest = PowerLevel::DeepSleep;
    for (entity, lock) in world.query::<KeepAwake>().iter() {
        if is_mounted_and_visible(world, layers, entity) && lock.min_level < deepest {
            deepest = lock.min_level;
            if deepest == PowerLevel::Active {
                break;
            }
        }
    }
    deepest
}

#[cfg(test)]
#[path = "../../tests/unit/app/power.rs"]
mod tests;
