use crate::types::Fixed;

const WINDOW_MS: u32 = 80;

#[derive(Clone, Copy, Default)]
struct Sample {
    x: Fixed,
    y: Fixed,
    time: u32,
}

#[derive(Default)]
pub(crate) struct VelocityTracker {
    samples: [Sample; 4],
    len: usize,
}

impl VelocityTracker {
    pub fn last_velocity(&self) -> Option<(Fixed, Fixed)> {
        self.velocity(self.samples[..self.len].last()?.time)
    }

    pub fn is_recent(&self, now: u32) -> bool {
        self.samples[..self.len]
            .last()
            .is_some_and(|last| now.wrapping_sub(last.time) < WINDOW_MS)
    }

    pub fn record_delta(&mut self, dx: Fixed, dy: Fixed, time: u32) {
        if let Some(origin) = self.samples[..self.len].last().copied() {
            for sample in &mut self.samples[..self.len] {
                sample.x -= origin.x;
                sample.y -= origin.y;
            }
        }
        self.record(-dx, -dy, time);
    }

    pub fn record(&mut self, x: Fixed, y: Fixed, time: u32) {
        let sample = Sample { x, y, time };
        if self.len > 0 && self.samples[self.len - 1].time == time {
            self.samples[self.len - 1] = sample;
        } else {
            if self.len == self.samples.len() {
                self.samples.rotate_left(1);
                self.len -= 1;
            }
            self.samples[self.len] = sample;
            self.len += 1;
        }
    }

    pub fn velocity(&self, now: u32) -> Option<(Fixed, Fixed)> {
        let last = self.samples[..self.len].last()?;
        if !self.is_recent(now) {
            return None;
        }
        let first = self.samples[..self.len]
            .iter()
            .find(|sample| now.wrapping_sub(sample.time) <= WINDOW_MS)
            .unwrap_or(last);
        let elapsed = last.time.wrapping_sub(first.time);
        if elapsed == 0 {
            return None;
        }
        let speed = |distance: Fixed| {
            let limit = Fixed::from_int(4000);
            let max_distance = limit * elapsed as i32 / 1000;
            distance.clamp(-max_distance, max_distance) * 1000 / elapsed as i32
        };
        Some((speed(first.x - last.x), speed(first.y - last.y)))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/input/event/scroll/velocity.rs"]
mod tests;
