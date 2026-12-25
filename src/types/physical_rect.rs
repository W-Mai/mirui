#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// A target-clipped rectangle in integer physical pixels.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PhysicalRect {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
}

impl PhysicalRect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl PhysicalRect {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match ret {
                    Some(r) => verus_proofs::spec_valid(r)
                        && verus_proofs::spec_x(r) == x
                        && verus_proofs::spec_y(r) == y
                        && verus_proofs::spec_w(r) == width
                        && verus_proofs::spec_h(r) == height,
                    None => (x as int) + (width as int) > u16::MAX as int
                        || (y as int) + (height as int) > u16::MAX as int,
                },
    ))]
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Option<Self> {
        if x.checked_add(width).is_none() || y.checked_add(height).is_none() {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                verus_proofs::spec_valid(ret)
                    && verus_proofs::spec_x(ret) == 0
                    && verus_proofs::spec_y(ret) == 0
                    && verus_proofs::spec_w(ret) == width
                    && verus_proofs::spec_h(ret) == height,
    ))]
    pub const fn from_size(width: u16, height: u16) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ret => ensures ret == verus_proofs::spec_x(self)))]
    pub const fn x(self) -> u16 {
        self.x
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ret => ensures ret == verus_proofs::spec_y(self)))]
    pub const fn y(self) -> u16 {
        self.y
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ret => ensures ret == verus_proofs::spec_w(self)))]
    pub const fn width(self) -> u16 {
        self.width
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ret => ensures ret == verus_proofs::spec_h(self)))]
    pub const fn height(self) -> u16 {
        self.height
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::spec_valid(self),
            ensures
                ret as int == (verus_proofs::spec_x(self) as int) + (verus_proofs::spec_w(self) as int),
    ))]
    pub const fn right(self) -> u16 {
        self.x + self.width
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::spec_valid(self),
            ensures
                ret as int == (verus_proofs::spec_y(self) as int) + (verus_proofs::spec_h(self) as int),
    ))]
    pub const fn bottom(self) -> u16 {
        self.y + self.height
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ret => ensures ret == verus_proofs::spec_empty(self)))]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::spec_valid(self),
                verus_proofs::spec_valid(other),
            ensures
                match ret {
                    Some(r) => verus_proofs::spec_valid(r)
                        && !verus_proofs::spec_empty(r)
                        && forall|px: int, py: int|
                            verus_proofs::spec_contains(r, px, py)
                                == (verus_proofs::spec_contains(self, px, py)
                                    && verus_proofs::spec_contains(other, px, py)),
                    None => forall|px: int, py: int|
                        !(verus_proofs::spec_contains(self, px, py)
                            && verus_proofs::spec_contains(other, px, py)),
                },
    ))]
    pub fn intersection(self, other: Self) -> Option<Self> {
        let left = if self.x >= other.x { self.x } else { other.x };
        let top = if self.y >= other.y { self.y } else { other.y };
        let r_self = self.right();
        let r_other = other.right();
        let right = if r_self <= r_other { r_self } else { r_other };
        let b_self = self.bottom();
        let b_other = other.bottom();
        let bottom = if b_self <= b_other { b_self } else { b_other };
        if left >= right || top >= bottom {
            return None;
        }
        Self::new(left, top, right - left, bottom - top)
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::spec_valid(self),
                verus_proofs::spec_valid(other),
            ensures
                verus_proofs::spec_valid(ret),
                forall|px: int, py: int|
                    (verus_proofs::spec_contains(self, px, py)
                        || verus_proofs::spec_contains(other, px, py))
                        ==> verus_proofs::spec_contains(ret, px, py),
    ))]
    pub const fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let left = if self.x < other.x { self.x } else { other.x };
        let top = if self.y < other.y { self.y } else { other.y };
        let r_self = self.right();
        let r_other = other.right();
        let right = if r_self > r_other { r_self } else { r_other };
        let b_self = self.bottom();
        let b_other = other.bottom();
        let bottom = if b_self > b_other { b_self } else { b_other };
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/physical_rect.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/types/physical_rect.rs"]
mod kani_proofs;

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/types/physical_rect.rs"]
pub(crate) mod verus_proofs;
