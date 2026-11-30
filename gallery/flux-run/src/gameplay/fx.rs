use mirui::types::Fixed;

const MAX_SPARKS: usize = 24;
const MAX_RINGS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FxTone {
    Cyan,
    Gold,
    Crimson,
    Magenta,
    Foam,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Spark {
    pub active: bool,
    pub pos: [Fixed; 3],
    pub vel: [Fixed; 3],
    pub age: u8,
    pub life: u8,
    pub tone: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ShockRing {
    pub active: bool,
    pub pos: [Fixed; 3],
    pub radius: Fixed,
    pub max_radius: Fixed,
    pub age: u8,
    pub life: u8,
    pub tone: u8,
}

/// Fixed-capacity 3D spark, shockwave ring, and camera-shake buffer (zero heap allocations).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FxPool {
    pub sparks: [Spark; MAX_SPARKS],
    pub rings: [ShockRing; MAX_RINGS],
    pub shake: u8,
    pub flash: u8,
    spark_cursor: usize,
    ring_cursor: usize,
}

impl Default for FxPool {
    fn default() -> Self {
        Self {
            sparks: [Spark::default(); MAX_SPARKS],
            rings: [ShockRing::default(); MAX_RINGS],
            shake: 0,
            flash: 0,
            spark_cursor: 0,
            ring_cursor: 0,
        }
    }
}

impl FxPool {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn spawn_spark(&mut self, pos: [Fixed; 3], vel: [Fixed; 3], life: u8, tone: FxTone) {
        let slot = self.spark_cursor % MAX_SPARKS;
        self.spark_cursor = self.spark_cursor.wrapping_add(1);
        self.sparks[slot] = Spark {
            active: true,
            pos,
            vel,
            age: 0,
            life,
            tone: tone as u8,
        };
    }

    pub(crate) fn burst(
        &mut self,
        pos: [Fixed; 3],
        count: usize,
        speed: Fixed,
        tone: FxTone,
        seed: u32,
    ) {
        for i in 0..count {
            let angle = Fixed::from_int(((seed.wrapping_mul(37) + i as u32 * 71) % 360) as i32);
            let vx = Fixed::cos_deg(angle) * speed;
            let vz = Fixed::sin_deg(angle) * speed;
            let vy = Fixed::from_ratio(3 + ((i as i32 + seed as i32) & 3), 12);
            self.spawn_spark(pos, [vx, vy, vz], 14 + (i as u8 % 8), tone);
        }
    }

    pub(crate) fn spawn_ring(
        &mut self,
        pos: [Fixed; 3],
        max_radius: Fixed,
        life: u8,
        tone: FxTone,
    ) {
        let slot = self.ring_cursor % MAX_RINGS;
        self.ring_cursor = self.ring_cursor.wrapping_add(1);
        self.rings[slot] = ShockRing {
            active: true,
            pos,
            radius: Fixed::ONE,
            max_radius,
            age: 0,
            life,
            tone: tone as u8,
        };
    }

    pub(crate) fn tick(&mut self) {
        self.shake = self.shake.saturating_sub(1);
        self.flash = self.flash.saturating_sub(1);
        for s in &mut self.sparks {
            if !s.active {
                continue;
            }
            s.age += 1;
            if s.age >= s.life {
                s.active = false;
                continue;
            }
            s.pos[0] += s.vel[0];
            s.pos[1] = (s.pos[1] + s.vel[1]).max(Fixed::ZERO);
            s.pos[2] += s.vel[2];
            s.vel[0] = s.vel[0] * Fixed::from_ratio(9, 10);
            s.vel[1] -= Fixed::from_ratio(1, 20);
            s.vel[2] = s.vel[2] * Fixed::from_ratio(9, 10);
        }
        for r in &mut self.rings {
            if !r.active {
                continue;
            }
            r.age += 1;
            if r.age >= r.life {
                r.active = false;
                continue;
            }
            r.radius = r.max_radius * Fixed::from_ratio(i32::from(r.age), i32::from(r.life));
        }
    }
}
