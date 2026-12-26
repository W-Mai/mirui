//! Presentation tracks for authored widget properties.

mod pool;
pub(crate) mod presence;
mod projection;
pub(crate) mod slots;

use super::{AnimSlot, Transition};
use crate::core::reactive::TransitionOverrideGuard;
use crate::types::{Color, Dimension, Fixed};
use crate::ui::FontSize;

pub use pool::PropertyAnimationPool;
pub use presence::{EntityPresence, Presence, PresencePhase, is_exiting};
pub(crate) use presence::{
    ExitCompletion, Exiting, begin_enter, begin_exit, finalize_exit, is_exiting_for,
    is_exiting_in_tree,
};
pub use projection::AnimatedValue;
pub(crate) use projection::mount as mount_infallible_projection;
#[doc(hidden)]
pub use projection::mount_projection;
pub use slots::{AnimValue, EntityTransitions, TransformState};

/// A copyable value with a well-defined interpolation domain.
pub trait Animatable: Copy + PartialEq + 'static {
    /// Interpolate using Q24.8 progress. Springs can overshoot either endpoint.
    fn lerp(from: Self, to: Self, t: Fixed) -> Self;

    fn can_interpolate(_from: Self, _to: Self) -> bool {
        true
    }
}

fn interpolate_int(from: i32, to: i32, t: Fixed) -> i64 {
    let one = i64::from(Fixed::ONE.to_bits());
    let delta = (i64::from(to) - i64::from(from)) * i64::from(t.to_bits());
    i64::from(from) + (delta + one / 2).div_euclid(one)
}

#[mirui::native]
impl Animatable for Fixed {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        Fixed::from_bits(i32::lerp(from.to_bits(), to.to_bits(), t))
    }
}

impl Animatable for u8 {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        interpolate_int(i32::from(from), i32::from(to), t).clamp(0, 255) as u8
    }
}

impl Animatable for i32 {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        interpolate_int(from, to, t).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

#[mirui::native]
impl Animatable for Color {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        Color::lerp(from, to, t)
    }
}

impl Animatable for Dimension {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        match (from, to) {
            (Self::Px(a), Self::Px(b)) => Self::Px(Fixed::lerp(a, b, t)),
            (Self::Percent(a), Self::Percent(b)) => Self::Percent(Fixed::lerp(a, b, t)),
            (Self::Em(a), Self::Em(b)) => Self::Em(Fixed::lerp(a, b, t)),
            _ => to,
        }
    }

    fn can_interpolate(from: Self, to: Self) -> bool {
        matches!(
            (from, to),
            (Self::Px(_), Self::Px(_))
                | (Self::Percent(_), Self::Percent(_))
                | (Self::Em(_), Self::Em(_))
        )
    }
}

impl Animatable for FontSize {
    fn lerp(from: Self, to: Self, t: Fixed) -> Self {
        match (from, to) {
            (Self::Pixels(a), Self::Pixels(b)) => Self::Pixels(
                interpolate_int(i32::from(a), i32::from(b), t).clamp(1, i64::from(u16::MAX)) as u16,
            ),
            _ => to,
        }
    }

    fn can_interpolate(from: Self, to: Self) -> bool {
        matches!((from, to), (Self::Pixels(_), Self::Pixels(_)))
    }
}

#[mirui::native(resource)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionPolicy {
    #[default]
    Normal,
    /// Snap animated properties to their authored targets.
    Reduced,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum TransitionOverride {
    #[default]
    Inherit,
    Suppress,
    Override(Transition, &'static pool::StyleAnimDriver),
}

impl PartialEq for TransitionOverride {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Inherit, Self::Inherit) | (Self::Suppress, Self::Suppress) => true,
            (Self::Override(left, _), Self::Override(right, _)) => left == right,
            _ => false,
        }
    }
}

impl Eq for TransitionOverride {}

impl core::fmt::Debug for TransitionOverride {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Inherit => f.write_str("Inherit"),
            Self::Suppress => f.write_str("Suppress"),
            Self::Override(transition, _) => f.debug_tuple("Override").field(transition).finish(),
        }
    }
}

impl TransitionOverride {
    pub(crate) const fn override_with(transition: Transition) -> Self {
        Self::Override(transition, pool::style_driver())
    }

    pub(crate) const fn style_driver(self) -> Option<&'static pool::StyleAnimDriver> {
        match self {
            Self::Override(_, driver) => Some(driver),
            Self::Inherit | Self::Suppress => None,
        }
    }
}

/// Snap property edits from this transaction, including deferred effects.
#[mirui::native(path = "anim")]
pub fn without_animation<R>(f: impl FnOnce() -> R) -> R {
    let _scope = TransitionOverrideGuard::enter(TransitionOverride::Suppress);
    f()
}

/// Supply a transition for property edits from this transaction, including deferred effects.
#[mirui::native(path = "anim")]
pub fn with_transition<R>(transition: Transition, f: impl FnOnce() -> R) -> R {
    let _scope = TransitionOverrideGuard::enter(TransitionOverride::override_with(transition));
    f()
}

crate::types::wire_mirror!(MotionPolicy = mirui_schema::state::MotionPolicy { Normal, Reduced });

#[cfg(test)]
#[path = "../../tests/unit/anim/property/transaction_tests.rs"]
mod transaction_tests;

pub(crate) use pool::write_field;
