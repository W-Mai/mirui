//! Typed declarative timers driven by [`MonoClock`].
//!
//! Timer callbacks receive only the capabilities declared by `#[timer]`.
//! Model handles are captured when a timer is installed, structural changes
//! are deferred, and the runtime reuses its entity and command buffers.
//! Unavailable declared Model bindings skip the body and retain normal schedule advancement.

use alloc::rc::Rc;
use alloc::vec::Vec;

use crate::core::model::ModelHandle;
use crate::ecs::commands::{CommandError, CommandQueue, DeferredCommands};
use crate::ecs::world::WorldId;
use crate::ecs::{Entity, MonoClock, World};

/// Lifecycle mode of an installed [`Timer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerMode {
    /// Fire once after the configured delay.
    After,
    /// Fire at every configured interval.
    Every,
    /// Fire until the remaining invocation count reaches zero.
    Repeat { remaining: u32 },
    /// Fire at each interval before the absolute deadline.
    Until { deadline_ms: u32 },
}

type StaticTimerCallback = for<'commands> fn(Entity, DeferredCommands<'commands>);
type BoundTimerCallback = dyn for<'commands> Fn(Entity, DeferredCommands<'commands>);
type WorldTimerCallback = dyn for<'commands> Fn(
    &mut World,
    Entity,
    DeferredCommands<'commands>,
) -> Result<(), CommandError>;

#[derive(Clone)]
enum TimerCallback {
    Static(StaticTimerCallback),
    Bound(Rc<BoundTimerCallback>),
    WorldBound(Rc<WorldTimerCallback>),
}

impl TimerCallback {
    fn invoke(&self, entity: Entity, commands: DeferredCommands<'_>) {
        match self {
            Self::Static(run) => run(entity, commands),
            Self::Bound(run) => run(entity, commands),
            Self::WorldBound(_) => debug_assert!(false, "world-bound timer needs a World"),
        }
    }
}

type TimerInstallHook = dyn Fn(&mut World, Entity);

/// Runtime timer installed by the module generated from `#[timer]`.
///
/// `next_at_ms` uses wrapping `u32` clock arithmetic. Periods must remain
/// below half the clock range for ordering across the wrap boundary.
pub struct Timer {
    period_ms: u32,
    next_at_ms: u32,
    mode: TimerMode,
    paused_at_ms: Option<u32>,
    armed: bool,
    callback: TimerCallback,
    owner: Option<WorldId>,
    on_install: Option<Rc<TimerInstallHook>>,
}

impl crate::ecs::Component for Timer {}

impl Timer {
    fn new(
        schedule: generated::TimerSchedule,
        callback: TimerCallback,
        owner: Option<WorldId>,
    ) -> Self {
        Self {
            period_ms: schedule.period_ms(),
            next_at_ms: 0,
            mode: schedule.mode(),
            paused_at_ms: None,
            armed: false,
            callback,
            owner,
            on_install: None,
        }
    }

    /// Returns whether this timer is currently paused.
    pub const fn is_paused(&self) -> bool {
        self.paused_at_ms.is_some()
    }

    /// Returns the timer's current lifecycle mode.
    pub const fn mode(&self) -> TimerMode {
        self.mode
    }

    /// Pause the timer at `now_ms`. Repeated calls are no-ops.
    pub fn pause(&mut self, now_ms: u32) {
        if self.paused_at_ms.is_none() {
            self.paused_at_ms = Some(now_ms);
        }
    }

    /// Resume the timer and preserve the remaining duration.
    pub fn resume(&mut self, now_ms: u32) {
        if let Some(paused_at) = self.paused_at_ms.take() {
            let slept = now_ms.wrapping_sub(paused_at);
            self.next_at_ms = self.next_at_ms.wrapping_add(slept);
        }
    }

    fn assert_owner(&self, world: &World) {
        self.assert_owner_id(world.id());
    }

    fn assert_owner_id(&self, world: WorldId) {
        if let Some(owner) = self.owner {
            assert_eq!(owner, world, "bound timer belongs to a different App");
        }
    }

    fn require_model<H: ModelHandle>(mut self, model: &H) -> Self {
        assert_eq!(
            self.owner,
            Some(crate::core::model::registered_owner(model)),
            "bound timer models belong to different Apps"
        );
        let binding = model.access().clone();
        let callback = self.callback;
        self.callback = TimerCallback::Bound(Rc::new(move |entity, commands| {
            if !binding.callback_ready() {
                crate::warn!(target: "mirui::timer", "timer callback skipped: unavailable model binding");
                return;
            }
            callback.invoke(entity, commands);
        }));
        self
    }
}

pub(crate) mod generated {
    use super::{DeferredCommands, Entity, ModelHandle, Rc, Timer, TimerCallback, TimerMode};

    /// Schedule descriptor emitted by `#[timer]`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TimerSchedule {
        After { period_ms: u32 },
        Every { period_ms: u32 },
        Repeat { count: u32, period_ms: u32 },
        Until { deadline_ms: u32, period_ms: u32 },
    }

    impl TimerSchedule {
        pub const fn after(period_ms: u32) -> Self {
            Self::After { period_ms }
        }

        pub const fn every(period_ms: u32) -> Self {
            Self::Every { period_ms }
        }

        pub fn repeat(count: u32, period_ms: u32) -> Self {
            assert!(count > 0, "timer repeat count must be greater than zero");
            Self::Repeat { count, period_ms }
        }

        pub const fn until(deadline_ms: u32, period_ms: u32) -> Self {
            Self::Until {
                deadline_ms,
                period_ms,
            }
        }

        pub(super) const fn period_ms(self) -> u32 {
            match self {
                Self::After { period_ms }
                | Self::Every { period_ms }
                | Self::Repeat { period_ms, .. }
                | Self::Until { period_ms, .. } => period_ms,
            }
        }

        pub(super) const fn mode(self) -> TimerMode {
            match self {
                Self::After { .. } => TimerMode::After,
                Self::Every { .. } => TimerMode::Every,
                Self::Repeat { count, .. } => TimerMode::Repeat { remaining: count },
                Self::Until { deadline_ms, .. } => TimerMode::Until { deadline_ms },
            }
        }
    }

    /// Constructor seam used by generated timer modules without Model captures.
    pub fn static_timer(
        schedule: TimerSchedule,
        run: for<'commands> fn(Entity, DeferredCommands<'commands>),
    ) -> Timer {
        Timer::new(schedule, TimerCallback::Static(run), None)
    }

    /// Constructor seam used by generated timer modules with Model captures.
    pub fn bound_timer<H: ModelHandle>(
        schedule: TimerSchedule,
        model: &H,
        run: impl for<'commands> Fn(Entity, DeferredCommands<'commands>) + 'static,
    ) -> Timer {
        let binding = model.access().clone();
        Timer::new(
            schedule,
            TimerCallback::Bound(Rc::new(move |entity, commands| {
                if !binding.callback_ready() {
                    crate::warn!(target: "mirui::timer", "timer callback skipped: unavailable model binding");
                    return;
                }
                run(entity, commands);
            })),
            Some(crate::core::model::registered_owner(model)),
        )
    }

    /// Require an additional captured Model to belong to the timer's App.
    pub fn require_timer_model<H: ModelHandle>(timer: Timer, model: &H) -> Timer {
        timer.require_model(model)
    }

    /// Construct an owner-bound timer for a dynamic module.
    pub fn dynamic_world_timer(
        schedule: TimerSchedule,
        owner: impl Into<crate::ecs::world::WorldToken>,
        run: Rc<super::WorldTimerCallback>,
        on_install: Option<Rc<super::TimerInstallHook>>,
    ) -> Timer {
        let mut timer = Timer::new(
            schedule,
            TimerCallback::WorldBound(run),
            Some(owner.into().0),
        );
        timer.on_install = on_install;
        timer
    }

    /// Update an installed timer's schedule in place (for dynamic module hot reload).
    /// Returns `false` if an `Until` deadline has already elapsed.
    pub fn reschedule_timer(
        timer: &mut Timer,
        schedule: TimerSchedule,
        now_ms: Option<u32>,
    ) -> bool {
        timer.period_ms = schedule.period_ms();
        timer.mode = schedule.mode();
        if let (TimerMode::Until { deadline_ms }, Some(now)) = (timer.mode, now_ms)
            && (now.wrapping_add(timer.period_ms).wrapping_sub(deadline_ms) as i32) > 0
        {
            return false;
        }
        match now_ms {
            Some(now_ms) if timer.paused_at_ms.is_none() => {
                timer.next_at_ms = now_ms.wrapping_add(timer.period_ms);
                timer.armed = true;
            }
            _ => {
                timer.armed = false;
            }
        }
        true
    }
}

#[derive(Default)]
struct TimerRuntime {
    entities: Vec<Entity>,
    commands: CommandQueue,
}

impl TimerRuntime {
    fn reserve_timers(&mut self, required: usize) {
        self.entities
            .try_reserve(required.saturating_sub(self.entities.len()))
            .expect("timer entity buffer capacity exhausted");
    }

    fn tick(&mut self, world: &mut World, now_ms: u32) -> Result<(), CommandError> {
        world.query::<Timer>().collect_into(&mut self.entities);
        let owner = world.id();

        for index in 0..self.entities.len() {
            let entity = self.entities[index];
            let callback = {
                let Some(timer) = world.get_mut::<Timer>(entity) else {
                    continue;
                };
                timer.assert_owner_id(owner);
                if timer.paused_at_ms.is_some() {
                    continue;
                }
                if !timer.armed {
                    timer.next_at_ms = now_ms.wrapping_add(timer.period_ms);
                    timer.armed = true;
                    continue;
                }
                if (now_ms.wrapping_sub(timer.next_at_ms) as i32) < 0 {
                    continue;
                }
                timer.callback.clone()
            };

            let mut batch = self.commands.begin();
            let result = match &callback {
                TimerCallback::WorldBound(run) => run(world, entity, batch.commands()),
                _ => {
                    callback.invoke(entity, batch.commands());
                    Ok(())
                }
            }
            .and_then(|()| batch.finish(world));
            world.callback_completed();

            if let Some(timer) = world.get_mut::<Timer>(entity) {
                let remove = match timer.mode {
                    TimerMode::After => true,
                    TimerMode::Every => {
                        timer.next_at_ms = now_ms.wrapping_add(timer.period_ms);
                        false
                    }
                    TimerMode::Repeat { remaining } => {
                        if remaining <= 1 {
                            true
                        } else {
                            timer.mode = TimerMode::Repeat {
                                remaining: remaining - 1,
                            };
                            timer.next_at_ms = now_ms.wrapping_add(timer.period_ms);
                            false
                        }
                    }
                    TimerMode::Until { deadline_ms } => {
                        let candidate = now_ms.wrapping_add(timer.period_ms);
                        if (candidate.wrapping_sub(deadline_ms) as i32) > 0 {
                            true
                        } else {
                            timer.next_at_ms = candidate;
                            false
                        }
                    }
                };
                if remove {
                    let _ = world.remove::<Timer>(entity);
                }
            }
            result?;
        }
        Ok(())
    }
}

/// Install a timer and return the entity used by its `entity!()` capability.
pub(crate) fn install(world: &mut World, mut timer: Timer) -> Entity {
    timer.assert_owner(world);
    let on_install = timer.on_install.take();
    let required = world.query::<Timer>().iter().count().saturating_add(1);
    if world.resource::<TimerRuntime>().is_none() {
        world.insert_resource(TimerRuntime::default());
    }
    world
        .resource_mut::<TimerRuntime>()
        .expect("TimerRuntime was just inserted")
        .reserve_timers(required);
    let entity = world.spawn_empty();
    world.insert(entity, timer);
    if let Some(hook) = on_install {
        hook(world, entity);
    }
    entity
}

/// Compute the earliest remaining nanoseconds until any active unpaused [`Timer`]
/// is due to fire, with zero heap allocations. Returns `None` when no active timers exist.
pub(crate) fn next_deadline_ns(world: &World, now_ms: u32) -> Option<u64> {
    let mut best_ms: Option<u32> = None;
    for (_, timer) in world.query::<Timer>().iter() {
        if timer.paused_at_ms.is_some() {
            continue;
        }
        let rem_ms = if !timer.armed {
            timer.period_ms
        } else {
            let diff = timer.next_at_ms.wrapping_sub(now_ms) as i32;
            if diff <= 0 { 0 } else { diff as u32 }
        };
        best_ms = match best_ms {
            Some(prev) if prev <= rem_ms => Some(prev),
            _ => Some(rem_ms),
        };
        if best_ms == Some(0) {
            break;
        }
    }
    best_ms.map(|ms| u64::from(ms).saturating_mul(1_000_000))
}

/// Advance every installed timer. Missing [`MonoClock`] or runtime state is a no-op.
///
/// A completed callback advances or ends its schedule even if command submission fails. The first failure stops the remaining timers and preserves completed updates.
pub(crate) fn timer_system(world: &mut World) -> Result<(), CommandError> {
    let Some(now_ms) = world.resource::<MonoClock>().map(MonoClock::now_ms) else {
        return Ok(());
    };
    world
        .with_resource_box::<TimerRuntime, _>(|runtime, world| runtime.tick(world, now_ms))
        .unwrap_or(Ok(()))
}

crate::ecs::system::framework_system!(pub timer_system, Timer, expect = [Timer]);

#[cfg(test)]
#[path = "../../../tests/unit/core/timer/tests.rs"]
mod tests;
