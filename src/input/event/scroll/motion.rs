use crate::anim::{MAX_FRAME_DT_MS, SMOOTH};
use crate::types::{Fixed, Fixed64};

const PROJECTION_TIME: Fixed64 = Fixed64::from_ratio(120, 1000);

pub(crate) fn project_target(position: Fixed, velocity: Fixed, max: Fixed) -> Fixed {
    project(
        Fixed64::from_fixed(position),
        Fixed64::from_fixed(velocity),
        Fixed64::from_fixed(max.max(Fixed::ZERO)),
    )
    .to_fixed()
}

fn project(position: Fixed64, velocity: Fixed64, max: Fixed64) -> Fixed64 {
    (position + velocity * PROJECTION_TIME).clamp(Fixed64::ZERO, max)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Content,
    Start,
    End,
}

impl Region {
    fn at(position: Fixed64, max: Fixed64) -> Self {
        if position < Fixed64::ZERO {
            Self::Start
        } else if position > max {
            Self::End
        } else {
            Self::Content
        }
    }

    fn moving_inward(self, velocity: Fixed64) -> bool {
        match self {
            Self::Start => velocity > Fixed64::ZERO,
            Self::End => velocity < Fixed64::ZERO,
            Self::Content => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScrollAnimation {
    position: Fixed64,
    velocity: Fixed64,
    target: Fixed64,
}

impl ScrollAnimation {
    pub fn new(position: Fixed, target: Fixed, velocity: Fixed) -> Self {
        Self {
            position: Fixed64::from_fixed(position),
            velocity: Fixed64::from_fixed(velocity),
            target: Fixed64::from_fixed(target),
        }
    }

    pub fn value(&self) -> Fixed {
        self.position.to_fixed()
    }

    #[cfg(test)]
    pub fn velocity(&self) -> Fixed {
        self.velocity.to_fixed()
    }

    pub fn is_settled(&self) -> bool {
        self.position == self.target && self.velocity == Fixed64::ZERO
    }

    pub fn tick(&mut self, dt_ms: u16, max: Fixed, elastic: bool) -> Fixed {
        let max = Fixed64::from_fixed(max.max(Fixed::ZERO));
        self.target = self.target.clamp(Fixed64::ZERO, max);
        self.constrain(max, elastic);
        let dt_ms = dt_ms.min(MAX_FRAME_DT_MS);
        let steps = dt_ms.div_ceil(16).max(1);
        let dt = Fixed64::from_ratio(i64::from(dt_ms), 1000 * i64::from(steps));
        let omega = Fixed64::from_fixed(Fixed::PI) * Fixed64::from_int(2000)
            / Fixed64::from_int(i64::from(SMOOTH.duration_ms()));
        let decay = Self::decay(omega, dt);
        for _ in 0..steps {
            let region = Region::at(self.position, max);
            let offset = self.position - self.target;
            let slope = self.velocity + omega * offset;
            // Boundary entry occurs where offset + slope * t == 0.
            let entry = region
                .moving_inward(slope)
                .then(|| -offset / slope)
                .filter(|entry| *entry <= dt);
            if let Some(entry) = entry {
                self.advance(entry, omega, Self::decay(omega, entry));
                self.position = self.target;
                self.target = project(self.position, self.velocity, max);
                let remainder = dt - entry;
                self.advance(remainder, omega, Self::decay(omega, remainder));
            } else {
                self.advance(dt, omega, decay);
            }
            self.constrain(max, elastic);
        }
        if (self.position - self.target).abs() < Fixed64::from_ratio(1, 256)
            && self.velocity.abs() < Fixed64::from_ratio(1, 64)
        {
            self.position = self.target;
            self.velocity = Fixed64::ZERO;
        }
        self.value()
    }

    fn decay(omega: Fixed64, dt: Fixed64) -> Fixed64 {
        let z = omega * dt;
        let half_z = z / Fixed64::from_int(2);
        let z_squared_over_twelve = z * z / Fixed64::from_int(12);
        // [2/2] Pade approximation of exp(-z), with z <= 0.202 per step.
        (Fixed64::ONE - half_z + z_squared_over_twelve)
            / (Fixed64::ONE + half_z + z_squared_over_twelve)
    }

    fn advance(&mut self, dt: Fixed64, omega: Fixed64, decay: Fixed64) {
        let offset = self.position - self.target;
        let drift = (self.velocity + omega * offset) * dt;
        self.position = self.target + (offset + drift) * decay;
        self.velocity = (self.velocity - omega * drift) * decay;
    }

    fn constrain(&mut self, max: Fixed64, elastic: bool) {
        let region = Region::at(self.position, max);
        match region {
            Region::Start => self.target = Fixed64::ZERO,
            Region::End => self.target = max,
            Region::Content => {}
        }
        if !elastic {
            self.position = self.position.clamp(Fixed64::ZERO, max);
            if region.moving_inward(self.velocity) {
                self.target = project(self.position, self.velocity, max);
            }
            if (self.position == Fixed64::ZERO && self.velocity < Fixed64::ZERO)
                || (self.position == max && self.velocity > Fixed64::ZERO)
            {
                self.velocity = Fixed64::ZERO;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/input/event/scroll/motion.rs"]
mod tests;
