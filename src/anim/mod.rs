pub mod ease;
pub(crate) mod property;
pub use mirui_schema::anim::AnimSlot;
pub use property::*;

use mirui_schema::{
    anim::AnimTransitionSpec,
    ease::{BUILTIN_EASES, EaseId},
};

pub(crate) fn wire_easing(id: EaseId) -> &'static Easing {
    match id {
        EaseId::Linear => &ease::LINEAR,
        EaseId::EaseIn => &ease::IN,
        EaseId::EaseOut => &ease::OUT,
        EaseId::EaseInOut => &ease::IN_OUT,
        EaseId::EaseInQuad => &ease::IN_QUAD,
        EaseId::EaseOutQuad => &ease::OUT_QUAD,
        EaseId::EaseInOutQuad => &ease::IN_OUT_QUAD,
        EaseId::EaseInCubic => &ease::IN_CUBIC,
        EaseId::EaseOutCubic => &ease::OUT_CUBIC,
        EaseId::EaseInOutCubic => &ease::IN_OUT_CUBIC,
        EaseId::EaseOutBack => &ease::OUT_BACK,
        EaseId::EaseOutBounce => &ease::OUT_BOUNCE,
    }
}

impl TryFrom<AnimTransitionSpec> for Transition {
    type Error = ();

    fn try_from(spec: AnimTransitionSpec) -> Result<Self, Self::Error> {
        if !spec.is_valid() {
            return Err(());
        }
        if spec.kind_or_ease == AnimTransitionSpec::SPRING {
            return Ok(Self::spring(
                spec.duration_ms,
                Fixed::from_bits(spec.param_raw),
            ));
        }
        let id = EaseId::from_u8(spec.kind_or_ease).ok_or(())?;
        Ok(Self::tween(spec.duration_ms, wire_easing(id)))
    }
}

impl TryFrom<Transition> for AnimTransitionSpec {
    type Error = ();

    fn try_from(transition: Transition) -> Result<Self, Self::Error> {
        let (kind_or_ease, duration_ms, param_raw) = match transition {
            Transition::Spring(config) => {
                (Self::SPRING, config.duration_ms, config.bounce.to_bits())
            }
            Transition::Tween(config) => {
                let id = BUILTIN_EASES
                    .iter()
                    .find_map(|&(id, _)| (wire_easing(id) == config.ease).then_some(id))
                    .ok_or(())?;
                (id as u8, config.duration_ms, 0)
            }
        };
        Ok(Self {
            kind_or_ease,
            pad: 0,
            duration_ms,
            param_raw,
        })
    }
}

crate::types::wire_mirror!(
    PlayMode = mirui_schema::anim::PlayMode {
        Once,
        Loop,
        PingPong
    }
);

#[cfg(test)]
#[path = "../../tests/unit/anim/transition_tests.rs"]
mod transition_tests;
#[cfg(test)]
#[path = "../../tests/unit/anim/tween_tests.rs"]
mod tween_tests;

use crate::ecs::{Component, DeltaTimeMs, MonoClock};
use crate::types::{Fixed, Fixed64};

pub use ease::{EaseFn, Easing};

/// Upper bound on a single frame's delta, applied where dt is sourced.
/// Caps the semi-implicit Euler step so a stalled clock can't diverge the
/// integrators; motion freezes and resumes instead of taking one huge step.
pub const MAX_FRAME_DT_MS: u16 = 100;

#[mirui::native]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlayMode {
    Once,
    Loop,
    PingPong,
}

#[mirui::native]
#[derive(Clone, Copy)]
pub struct Tween {
    pub from: Fixed,
    pub to: Fixed,
    pub duration_ms: u16,
    pub elapsed_ms: u16,
    pub ease: &'static Easing,
    pub mode: PlayMode,
}

#[mirui::native]
impl Tween {
    pub fn new(
        from: Fixed,
        to: Fixed,
        duration_ms: u16,
        ease: &'static Easing,
        mode: PlayMode,
    ) -> Self {
        Self {
            from,
            to,
            duration_ms,
            elapsed_ms: if mode == PlayMode::Once && from == to {
                duration_ms
            } else {
                0
            },
            ease,
            mode,
        }
    }

    /// Restart this tween in loop mode.
    pub fn looping(self) -> Self {
        Self::new(
            self.from,
            self.to,
            self.duration_ms,
            self.ease,
            PlayMode::Loop,
        )
    }

    /// Restart this tween in alternating forward and reverse cycles.
    pub fn ping_pong(self) -> Self {
        Self::new(
            self.from,
            self.to,
            self.duration_ms,
            self.ease,
            PlayMode::PingPong,
        )
    }

    pub fn ease_to(from: Fixed, to: Fixed, duration_ms: u16) -> Self {
        Self::new(from, to, duration_ms, &ease::OUT_QUAD, PlayMode::Once)
    }

    pub fn preset(from: Fixed, to: Fixed, config: TweenConfig) -> Self {
        Self::new(from, to, config.duration_ms, config.ease, PlayMode::Once)
    }

    /// Redirect a finite tween from its displayed value. Repeating the same target and configuration preserves progress; changed configurations use their full duration without preserving velocity.
    pub fn retarget(&mut self, target: Fixed, config: TweenConfig) {
        if self.mode == PlayMode::Once
            && self.to == target
            && self.duration_ms == config.duration_ms
            && self.ease == config.ease
        {
            return;
        }
        *self = Self::preset(self.value(), target, config);
    }

    #[native(no_panic = "is_finished() returns early when duration_ms is 0")]
    pub fn tick(&mut self, dt_ms: u16) {
        if self.is_finished() {
            return;
        }
        let elapsed = u32::from(self.elapsed_ms) + u32::from(dt_ms);
        let duration = u32::from(self.duration_ms);
        match self.mode {
            PlayMode::Once => self.elapsed_ms = elapsed.min(duration) as u16,
            PlayMode::Loop | PlayMode::PingPong => {
                self.elapsed_ms = (elapsed % duration) as u16;
                if self.mode == PlayMode::PingPong && (elapsed / duration) % 2 == 1 {
                    core::mem::swap(&mut self.from, &mut self.to);
                }
            }
        }
    }

    #[native(no_panic = "is_finished() returns early when duration_ms is 0")]
    pub fn value(&self) -> Fixed {
        if self.is_finished() {
            return self.to;
        }
        let t = Fixed::from_int(self.elapsed_ms as i32) / Fixed::from_int(self.duration_ms as i32);
        let eased = self.ease.sample(t);
        self.from + eased * (self.to - self.from)
    }

    pub fn is_finished(&self) -> bool {
        self.duration_ms == 0
            || (self.mode == PlayMode::Once && self.elapsed_ms >= self.duration_ms)
    }
}

/// Duration and easing for a finite tween, independent of its endpoints and progress.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TweenConfig {
    pub duration_ms: u16,
    pub ease: &'static Easing,
}

#[mirui::native]
impl TweenConfig {
    pub const fn new(duration_ms: u16, ease: &'static Easing) -> Self {
        Self { duration_ms, ease }
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpringConfig {
    pub duration_ms: u16,
    pub bounce: Fixed,
}

/// Configuration for motion between changing values.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Tween(TweenConfig),
    Spring(SpringConfig),
}

#[mirui::native]
impl Transition {
    pub const fn spring(duration_ms: u16, bounce: Fixed) -> Self {
        Self::Spring(SpringConfig {
            duration_ms,
            bounce,
        })
    }

    pub const fn tween(duration_ms: u16, ease: &'static Easing) -> Self {
        Self::Tween(TweenConfig::new(duration_ms, ease))
    }

    pub const fn immediate() -> Self {
        Self::tween(0, &ease::LINEAR)
    }

    /// Duration for a tween or perceptual duration for a spring.
    pub const fn duration_ms(self) -> u16 {
        match self {
            Self::Tween(config) => config.duration_ms,
            Self::Spring(config) => config.duration_ms,
        }
    }

    pub const fn as_spring(self) -> Option<SpringConfig> {
        match self {
            Self::Spring(config) => Some(config),
            Self::Tween(_) => None,
        }
    }

    /// Whether the destination should be applied without animation.
    pub const fn is_immediate(self) -> bool {
        match self {
            Self::Tween(config) => config.duration_ms == 0,
            Self::Spring(config) => config.duration_ms == 0,
        }
    }

    /// Create motion advanced by the existing animation system.
    pub fn motion(self, from: Fixed, to: Fixed) -> Motion {
        let from = if self.is_immediate() { to } else { from };
        match self {
            Self::Tween(config) => Tween::preset(from, to, config).into(),
            Self::Spring(config) => Spring::preset(from, to, config).into(),
        }
    }

    /// Redirect finite motion from its displayed value. Matching springs retain velocity; unchanged tween targets and configurations retain progress. Switching kinds starts new motion without inheriting velocity.
    pub fn retarget(self, motion: &mut Motion, target: Fixed) {
        if self.is_immediate() {
            *motion = self.motion(target, target);
            return;
        }
        match (self, motion) {
            (Self::Tween(config), Motion::Tween(tween)) => tween.retarget(target, config),
            (Self::Spring(config), Motion::Spring(spring)) => {
                spring.mode = SpringMode::Once;
                spring.retarget(target, Some(config));
            }
            (config, motion) => *motion = config.motion(motion.value(), target),
        }
    }
}

#[mirui::native]
impl From<TweenConfig> for Transition {
    fn from(config: TweenConfig) -> Self {
        Self::Tween(config)
    }
}

#[mirui::native]
impl From<SpringConfig> for Transition {
    fn from(config: SpringConfig) -> Self {
        Self::Spring(config)
    }
}

#[mirui::native]
pub const SMOOTH: Transition = Transition::spring(500, Fixed::ZERO);
#[mirui::native]
pub const SNAPPY: Transition = Transition::spring(300, Fixed::from_ratio(38, 256));
#[mirui::native]
pub const BOUNCY: Transition = Transition::spring(500, Fixed::from_ratio(77, 256));
#[mirui::native]
pub const INTERACTIVE: Transition = Transition::spring(200, Fixed::ZERO);

#[mirui::native]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpringMode {
    Once,
    Repeat,
}

/// A plain value: its private fields cross with it, under names typed code
/// cannot write.
#[mirui::native]
#[derive(Clone, Copy)]
pub struct Spring {
    stiffness: Fixed,
    damping: Fixed,
    pub position: Fixed,
    pub velocity: Fixed,
    pub target: Fixed,
    origin: Fixed,
    mode: SpringMode,
    duration_hint_ms: u16,
    integrated_position: Fixed64,
    integrated_velocity: Fixed64,
}

#[mirui::native]
impl Spring {
    pub fn new(from: Fixed, to: Fixed, duration_ms: u16, bounce: Fixed) -> Self {
        Self::preset(
            from,
            to,
            SpringConfig {
                duration_ms,
                bounce,
            },
        )
    }

    pub fn preset(from: Fixed, to: Fixed, config: SpringConfig) -> Self {
        let (stiffness, damping) = config_to_params(config);
        Self {
            stiffness,
            damping,
            position: from,
            velocity: Fixed::ZERO,
            target: to,
            origin: from,
            mode: SpringMode::Once,
            duration_hint_ms: config.duration_ms,
            integrated_position: Fixed64::from_fixed(from),
            integrated_velocity: Fixed64::ZERO,
        }
    }

    pub fn with_params(from: Fixed, to: Fixed, stiffness: Fixed, damping: Fixed) -> Self {
        Self {
            stiffness,
            damping,
            position: from,
            velocity: Fixed::ZERO,
            target: to,
            origin: from,
            mode: SpringMode::Once,
            duration_hint_ms: 500,
            integrated_position: Fixed64::from_fixed(from),
            integrated_velocity: Fixed64::ZERO,
        }
    }

    pub fn with_velocity(mut self, velocity: Fixed) -> Self {
        self.set_velocity(velocity);
        self
    }

    pub fn repeat(mut self) -> Self {
        self.mode = SpringMode::Repeat;
        self
    }

    pub fn set_velocity(&mut self, velocity: Fixed) {
        self.velocity = velocity;
        self.integrated_velocity = Fixed64::from_fixed(velocity);
    }

    /// Idempotent on `target` — same value is a no-op so per-frame
    /// callers (e.g. boundary rebound) don't collapse `is_settled`'s
    /// span by resetting `origin = position` every tick. Config still
    /// applies regardless.
    pub fn retarget(&mut self, target: Fixed, config: Option<SpringConfig>) {
        if self.target != target {
            self.origin = self.position;
            self.target = target;
        }
        if let Some(c) = config {
            let (s, d) = config_to_params(c);
            self.stiffness = s;
            self.damping = d;
            self.duration_hint_ms = c.duration_ms;
        }
    }

    #[native(no_panic = "divisors are the constant 1000 and a substep count clamped to 1..=32")]
    pub fn tick(&mut self, dt_ms: u16) {
        // Guard direct callers: an unbounded dt would diverge the
        // semi-implicit Euler step (ω₀·sub_dt < 2) and overflow Fixed64.
        let dt_ms = dt_ms.min(MAX_FRAME_DT_MS);

        // Stability bound for semi-implicit Euler: ω₀·dt < 2 (ω₀ = √stiffness).
        // Pick N substeps so each sub_dt × ω₀ stays well below 1.
        let omega = self.stiffness.sqrt();
        let substep_count = ((dt_ms as u32 * omega.to_int().max(1) as u32) / 80).clamp(1, 32);

        let dt_total = Fixed64::from_fixed(Fixed::from_int(dt_ms as i32))
            / Fixed64::from_fixed(Fixed::from_int(1000));
        let sub_dt = dt_total / Fixed64::from_fixed(Fixed::from_int(substep_count as i32));

        let stiff = Fixed64::from_fixed(self.stiffness);
        let damp = Fixed64::from_fixed(self.damping);
        let target = Fixed64::from_fixed(self.target);
        let mut pos = self.precise_position();
        let mut vel = self.precise_velocity();

        for _ in 0..substep_count {
            let accel = (target - pos) * stiff - vel * damp;
            vel += accel * sub_dt;
            pos += vel * sub_dt;
        }

        self.position = pos.to_fixed();
        self.velocity = vel.to_fixed();
        self.integrated_position = pos;
        self.integrated_velocity = vel;

        if self.is_settled() {
            self.position = self.target;
            self.velocity = Fixed::ZERO;
            self.integrated_position = target;
            self.integrated_velocity = Fixed64::ZERO;
            if self.mode == SpringMode::Repeat {
                core::mem::swap(&mut self.origin, &mut self.target);
            }
        }
    }

    pub fn value(&self) -> Fixed {
        if self.is_settled() {
            self.target
        } else {
            self.position
        }
    }

    #[native(no_panic = "the divisor is the constant 200")]
    pub fn is_settled(&self) -> bool {
        let span = (self.target - self.origin).abs().max(Fixed::ONE);
        let span = Fixed64::from_fixed(span);
        let dist_eps = span / Fixed64::from_int(200);
        let omega = Fixed64::from_fixed(self.stiffness.sqrt());
        let distance = (Fixed64::from_fixed(self.target) - self.precise_position()).abs();
        // Bound the remaining excursion, including kinetic energy at a target crossing.
        distance * omega + self.precise_velocity().abs() < dist_eps * omega
    }

    fn precise_position(&self) -> Fixed64 {
        if self.integrated_position.to_fixed() == self.position {
            self.integrated_position
        } else {
            Fixed64::from_fixed(self.position)
        }
    }

    fn precise_velocity(&self) -> Fixed64 {
        if self.integrated_velocity.to_fixed() == self.velocity {
            self.integrated_velocity
        } else {
            Fixed64::from_fixed(self.velocity)
        }
    }

    pub fn perceptual_duration(&self) -> u16 {
        self.duration_hint_ms
    }
}

/// WWDC23 formulas (mass = 1):
///   stiffness = (2π / duration_s)²
///   damping (bounce ≥ 0) = 4π · (1 - bounce) / duration_s
///   damping (bounce < 0) = 4π / (duration_s + 4π · |bounce|)
fn config_to_params(config: SpringConfig) -> (Fixed, Fixed) {
    let dur_s = Fixed64::from_fixed(Fixed::from_int(config.duration_ms.max(1) as i32))
        / Fixed64::from_fixed(Fixed::from_int(1000));
    let two_pi = Fixed64::from_fixed(Fixed::PI) * Fixed64::from_int(2);
    let four_pi = two_pi + two_pi;
    let bounce = Fixed64::from_fixed(config.bounce);

    let omega = two_pi / dur_s;
    let stiffness = omega * omega;

    let damping = if config.bounce >= Fixed::ZERO {
        four_pi * (Fixed64::ONE - bounce) / dur_s
    } else {
        let abs_bounce = Fixed64::ZERO - bounce;
        four_pi / (dur_s + four_pi * abs_bounce)
    };

    (stiffness.to_fixed(), damping.to_fixed())
}

/// A running tween or spring: a plain value advanced in place.
#[mirui::native]
#[derive(Clone, Copy)]
pub enum Motion {
    Tween(Tween),
    Spring(Spring),
}

#[mirui::native]
impl Motion {
    pub fn tick(&mut self, dt_ms: u16) {
        match self {
            Self::Tween(t) => t.tick(dt_ms),
            Self::Spring(s) => s.tick(dt_ms),
        }
    }

    pub fn value(&self) -> Fixed {
        match self {
            Self::Tween(t) => t.value(),
            Self::Spring(s) => s.value(),
        }
    }

    pub fn is_done(&self) -> bool {
        match self {
            Self::Tween(t) => t.is_finished(),
            Self::Spring(s) => s.is_settled() && s.mode == SpringMode::Once,
        }
    }
}

#[mirui::native]
impl From<Tween> for Motion {
    fn from(t: Tween) -> Self {
        Self::Tween(t)
    }
}

#[mirui::native]
impl From<Spring> for Motion {
    fn from(s: Spring) -> Self {
        Self::Spring(s)
    }
}

fn sync_delta_time_ms(world: &mut crate::ecs::World) -> Result<(), crate::ecs::CommandError> {
    let ms = match world.resource_mut::<MonoClock>() {
        Some(clock) => {
            let now = clock.now_ns();
            let dt_ns = now.saturating_sub(clock.last_ns);
            clock.last_ns = now;
            (dt_ns / 1_000_000).clamp(1, MAX_FRAME_DT_MS as u64) as u16
        }
        None => 16,
    };
    world.insert_resource(DeltaTimeMs(ms));
    Ok(())
}

crate::ecs::system::framework_system!(pub sync_delta_time_ms, DeltaTime);

/// Accesses the [`Motion`] stored by a generated or custom animation component.
pub trait MotionComponent: Component {
    /// Returns the motion state.
    fn motion(&self) -> &Motion;

    /// Returns the motion state for in-place advancement.
    fn motion_mut(&mut self) -> &mut Motion;
}

pub(crate) mod generated {
    use super::{Fixed, Motion};

    /// One typed animation step consumed by generated `#[animate]` systems.
    #[mirui::native(path = "__macro_support")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MotionFrame {
        pub value: Fixed,
        pub done: bool,
    }

    /// Advance one motion by `delta_ms`: the step a generated `#[animate]`
    /// system runs per entity and frame, without the ECS World.
    #[mirui::native(path = "__macro_support")]
    pub fn step_motion(motion: &mut Motion, delta_ms: u16) -> MotionFrame {
        motion.tick(delta_ms);
        MotionFrame {
            value: motion.value(),
            done: motion.is_done(),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/anim/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/anim/tween_zero_one_check.rs"]
mod tween_zero_one_check;

#[cfg(test)]
#[path = "../../tests/unit/anim/settle_threshold_check.rs"]
mod settle_threshold_check;
