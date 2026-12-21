use super::bounds::ScrollBounds;
use super::motion::{ScrollAnimation, project_target};
use super::system::elastic_resist;
use super::velocity::VelocityTracker;
use crate::ecs::Entity;
use crate::types::Fixed;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Driver {
    Pointer,
    Stream,
}

struct InputSession {
    driver: Driver,
    velocity: VelocityTracker,
}

/// Retained input and animation state for scrolling.
#[derive(Default)]
pub struct ScrollMotion {
    pub(crate) target_entity: Option<Entity>,
    pub(crate) x: Option<ScrollAnimation>,
    pub(crate) y: Option<ScrollAnimation>,
    session: Option<InputSession>,
}

pub(super) fn displace(
    offset: (Fixed, Fixed),
    delta: (Fixed, Fixed),
    bounds: ScrollBounds,
    elastic: bool,
) -> (Fixed, Fixed) {
    let axis = |offset, delta, max, viewport| {
        if elastic && max > Fixed::ZERO {
            offset + elastic_resist(offset, delta, max, viewport)
        } else {
            (offset + delta).clamp(Fixed::ZERO, max)
        }
    };
    (
        axis(offset.0, delta.0, bounds.max_x, bounds.viewport_width),
        axis(offset.1, delta.1, bounds.max_y, bounds.viewport_height),
    )
}

impl ScrollMotion {
    pub(super) fn begin_pointer(&mut self, target: Entity, now: u32) {
        let mut velocity = VelocityTracker::default();
        velocity.record_delta(Fixed::ZERO, Fixed::ZERO, now);
        *self = Self {
            target_entity: Some(target),
            session: Some(InputSession {
                driver: Driver::Pointer,
                velocity,
            }),
            ..Self::default()
        };
    }

    pub(super) fn record(
        &mut self,
        target: Entity,
        delta: (Fixed, Fixed),
        driver: Driver,
        now: u32,
    ) {
        if self.target_entity != Some(target)
            || !self.session.as_ref().is_some_and(|session| {
                session.driver == driver
                    && (driver == Driver::Pointer || session.velocity.is_recent(now))
            })
        {
            self.session = Some(InputSession {
                driver,
                velocity: VelocityTracker::default(),
            });
        }
        self.target_entity = Some(target);
        self.x = None;
        self.y = None;
        if let Some(session) = self.session.as_mut() {
            session.velocity.record_delta(delta.0, delta.1, now);
        }
    }

    pub(super) fn has_stream(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.driver == Driver::Stream)
    }

    pub(super) fn release_pointer(
        &mut self,
        target: Entity,
        offset: (Fixed, Fixed),
        bounds: ScrollBounds,
        now: u32,
    ) {
        if self.target_entity == Some(target)
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.driver == Driver::Pointer)
        {
            self.release(offset, bounds, now);
        }
    }

    fn release(&mut self, offset: (Fixed, Fixed), bounds: ScrollBounds, now: u32) {
        let Some(session) = self.session.take() else {
            return;
        };
        let velocity = match session.driver {
            Driver::Pointer => session.velocity.velocity(now),
            Driver::Stream => session.velocity.last_velocity(),
        }
        .unwrap_or_default();
        let axis = |position: Fixed, velocity: Fixed, max: Fixed| {
            let edge = position.clamp(Fixed::ZERO, max);
            if position != edge {
                return Some(ScrollAnimation::new(position, edge, velocity));
            }
            if session.driver == Driver::Stream || velocity == Fixed::ZERO {
                return None;
            }
            let target = project_target(position, velocity, max);
            Some(ScrollAnimation::new(position, target, velocity))
        };
        self.x = axis(offset.0, velocity.0, bounds.max_x);
        self.y = axis(offset.1, velocity.1, bounds.max_y);
        if self.x.is_none() && self.y.is_none() {
            self.target_entity = None;
        }
    }

    pub(super) fn tick(
        &mut self,
        offset: (Fixed, Fixed),
        dt: u16,
        bounds: ScrollBounds,
        elastic: bool,
        now: u32,
    ) -> (Fixed, Fixed) {
        if let Some(session) = &self.session {
            if session.driver == Driver::Pointer || session.velocity.is_recent(now) {
                return displace(offset, (Fixed::ZERO, Fixed::ZERO), bounds, elastic);
            }
            self.release(offset, bounds, now);
        }
        let axis = |animation: &mut Option<ScrollAnimation>, position: Fixed, max: Fixed| {
            if max == Fixed::ZERO {
                *animation = None;
                return Fixed::ZERO;
            }
            let Some(motion) = animation else {
                return if elastic {
                    position
                } else {
                    position.clamp(Fixed::ZERO, max)
                };
            };
            let next = motion.tick(dt, max, elastic);
            if motion.is_settled() {
                *animation = None;
            }
            next
        };
        let next = (
            axis(&mut self.x, offset.0, bounds.max_x),
            axis(&mut self.y, offset.1, bounds.max_y),
        );
        if self.x.is_none() && self.y.is_none() {
            self.target_entity = None;
        }
        next
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/input/event/scroll/controller.rs"]
mod tests;
