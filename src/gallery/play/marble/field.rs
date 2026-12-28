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
    shifts: [(i16, i16); RAILS.len()],
}

impl Field {
    // Scene definitions and saved pad positions share this coordinate space.
    pub const REFERENCE: Self = Self {
        width: 480,
        height: 264,
        shifts: [(0, 0); RAILS.len()],
    };

    pub fn fit(width: i32, height: i32) -> Self {
        // Keep enough space between pads for an 8-unit ball. Choose the
        // shorter constraint, rounding only once at the edge of the field.
        let (w, h) = (width.max(1), height.max(1));
        let mut width = w.clamp(320, Self::REFERENCE.width);
        let mut height = (h * width + w / 2) / w;
        if height < 216 {
            height = 216;
            width = (w * height + h / 2) / h;
        }
        // Translate each whole rail. Its slope and length, and therefore
        // its reflection normal and packed artwork, remain identical.
        let shifts = RAILS.map(|(ax, ay, bx, by)| {
            let x = (ax + bx) as i32 / 2;
            let y = (ay + by) as i32 / 2 - ORIGIN_Y;
            (
                ((x * width + Self::REFERENCE.width / 2) / Self::REFERENCE.width - x) as i16,
                ((y * height + Self::REFERENCE.height / 2) / Self::REFERENCE.height - y) as i16,
            )
        });
        Self {
            width,
            height,
            shifts,
        }
    }

    pub fn right(self) -> i64 {
        WORLD_RIGHT + i64::from(self.width - Self::REFERENCE.width)
    }

    pub fn bottom(self) -> i64 {
        WORLD_BOTTOM + i64::from(self.height - Self::REFERENCE.height)
    }

    pub fn rail(&self, index: usize) -> (i64, i64, i64, i64) {
        let (ax, ay, bx, by) = RAILS[index];
        let (dx, dy) = self.shifts[index];
        (
            ax + i64::from(dx),
            ay + i64::from(dy),
            bx + i64::from(dx),
            by + i64::from(dy),
        )
    }

    pub fn bounded(self, pos: Vec2, inset: Fixed64) -> Vec2 {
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
            let start = Fixed64::from_int(low) + inset;
            let span = |limit| Fixed64::from_int(limit) - inset - start;
            start + (value - start) * span(new) / span(old)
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
