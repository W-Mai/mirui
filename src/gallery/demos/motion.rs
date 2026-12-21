use crate::types::Fixed;

#[derive(Clone, Copy, Debug)]
pub(super) struct BrakedPhase {
    phase: Fixed,
    rate: Fixed,
}

impl Default for BrakedPhase {
    fn default() -> Self {
        Self {
            phase: Fixed::ZERO,
            rate: Fixed::ONE,
        }
    }
}

impl BrakedPhase {
    pub(super) const fn phase(self) -> Fixed {
        self.phase
    }

    #[cfg(test)]
    pub(super) const fn rate(self) -> Fixed {
        self.rate
    }

    pub(super) fn advance(
        &mut self,
        dt_ms: u16,
        ramp_ms: u16,
        speed: Fixed,
        direction: Fixed,
        paused: bool,
        period: Fixed,
    ) -> Fixed {
        let previous_rate = self.rate;
        let rate_step = Fixed::from_ratio(i32::from(dt_ms), i32::from(ramp_ms.max(1)));
        self.rate = if paused {
            (self.rate - rate_step).max(Fixed::ZERO)
        } else {
            (self.rate + rate_step).min(Fixed::ONE)
        };
        let average_rate = (previous_rate + self.rate) / 2;
        self.phase += speed * average_rate * direction * Fixed::from(i32::from(dt_ms))
            / Fixed::from_int(1_000);
        while self.phase >= period {
            self.phase -= period;
        }
        while self.phase < Fixed::ZERO {
            self.phase += period;
        }
        self.phase
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/motion.rs"]
mod tests;
