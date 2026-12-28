//! Physics and painting use the same board units. The width and height
//! change with the screen, while a unit on either axis has the same length.
use super::physics::RAILS;
use super::types::{Vec2, WORLD_BOTTOM, WORLD_LEFT, WORLD_RIGHT, WORLD_TOP};
use crate::types::Fixed64;

pub(crate) const ORIGIN_Y: i32 = 52;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Field {
    pub width: i32,
    pub height: i32,
    // One nominal pad, marble or rail unit. The shorter dimension
    // constrains the whole instrument, including the touch targets.
    pub unit: Fixed64,
    rails: [(i16, i16, i16, i16); RAILS.len()],
}

impl Field {
    // Scene definitions and saved pad positions share this coordinate space.
    pub const REFERENCE: Self = Self {
        width: 480,
        height: 264,
        unit: Fixed64::from_int(2),
        rails: RAILS,
    };

    pub fn fit(width: i32, height: i32) -> Self {
        // Preserve circular collisions even on wide and portrait displays.
        let (w, h) = (width.max(1), height.max(1));
        let mut width = w.clamp(320, Self::REFERENCE.width);
        let mut height = (h * width + w / 2) / w;
        if height < 216 {
            height = 216;
            width = (w * height + h / 2) / h;
        }
        let unit = Fixed64::from_ratio(i64::from(width), 240)
            .min(Fixed64::from_ratio(i64::from(height), 132))
            .min(Self::REFERENCE.unit);
        // Both endpoints move with the centre. Scale the half-vector
        // uniformly so its normal still agrees with the printed rail.
        let rails = RAILS.map(|(ax, ay, bx, by)| {
            let axis = |a: i16, b: i16, origin: i32, old: i32, new: i32| {
                let center = (i32::from(a) + i32::from(b)) / 2 - origin;
                let center = ((center * new + old / 2) / old + origin) as i16;
                let half = (unit * Fixed64::from_ratio(i64::from(b - a).abs(), 4)
                    + Fixed64::from_ratio(1, 2))
                .to_int() as i16
                    * (b - a).signum();
                (center - half, center + half)
            };
            let (left, right) = axis(ax, bx, 0, Self::REFERENCE.width, width);
            let (top, bottom) = axis(ay, by, ORIGIN_Y, Self::REFERENCE.height, height);
            (left, top, right, bottom)
        });
        Self {
            width,
            height,
            unit,
            rails,
        }
    }

    pub fn ball_radius(&self) -> Fixed64 {
        self.unit * 4
    }

    pub fn right(self) -> i64 {
        WORLD_RIGHT + i64::from(self.width - Self::REFERENCE.width)
    }

    pub fn bottom(self) -> i64 {
        WORLD_BOTTOM + i64::from(self.height - Self::REFERENCE.height)
    }

    pub fn rail(&self, index: usize) -> (i64, i64, i64, i64) {
        let (ax, ay, bx, by) = self.rails[index];
        (ax.into(), ay.into(), bx.into(), by.into())
    }

    pub fn bounded(self, pos: Vec2, inset: Fixed64) -> Vec2 {
        let inset = inset * self.unit;
        Vec2::fixed(
            pos.x.clamp(
                Fixed64::from_int(WORLD_LEFT) + inset,
                Fixed64::from_int(self.right()) - inset,
            ),
            pos.y.clamp(
                Fixed64::from_int(WORLD_TOP) + inset,
                Fixed64::from_int(self.bottom()) - inset,
            ),
        )
    }

    /// Remap between the limits of travel. A pad placed against a wall
    /// stays against that wall when the screen is turned or the save moved.
    pub fn map_from(self, from: Self, pos: Vec2, inset: Fixed64) -> Vec2 {
        if self == from {
            return pos;
        }
        let axis = |value, low, old, new| {
            let span = |limit, unit| Fixed64::from_int(limit - low) - inset * unit * 2;
            let start = |unit| Fixed64::from_int(low) + inset * unit;
            // Avoid a fixed-point round trip for pads pinned to a wall.
            let distance = value - start(from.unit);
            let old_span = span(old, from.unit);
            let new_span = span(new, self.unit);
            if distance == old_span {
                return start(self.unit) + new_span;
            }
            start(self.unit) + distance * new_span / old_span
        };
        Vec2::fixed(
            axis(pos.x, WORLD_LEFT, from.right(), self.right()),
            axis(pos.y, WORLD_TOP, from.bottom(), self.bottom()),
        )
    }

    pub fn initial(self, x: i64, y: i64) -> Vec2 {
        self.map_from(Self::REFERENCE, Vec2::new(x, y), Fixed64::ZERO)
    }
}
