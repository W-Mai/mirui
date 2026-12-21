use super::Fixed64;

/// Row-major 3×3 homography using Q48.16 components.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Transform3D {
    pub m00: Fixed64,
    pub m01: Fixed64,
    pub m02: Fixed64,
    pub m10: Fixed64,
    pub m11: Fixed64,
    pub m12: Fixed64,
    pub m20: Fixed64,
    pub m21: Fixed64,
    pub m22: Fixed64,
}

impl Transform3D {
    pub const WIRE_SIZE: usize = 9 * core::mem::size_of::<i64>();

    pub const IDENTITY: Self = Self {
        m00: Fixed64::ONE,
        m01: Fixed64::ZERO,
        m02: Fixed64::ZERO,
        m10: Fixed64::ZERO,
        m11: Fixed64::ONE,
        m12: Fixed64::ZERO,
        m20: Fixed64::ZERO,
        m21: Fixed64::ZERO,
        m22: Fixed64::ONE,
    };

    pub fn is_identity(self) -> bool {
        self.m00 == Fixed64::ONE
            && self.m01.is_zero()
            && self.m02.is_zero()
            && self.m10.is_zero()
            && self.m11 == Fixed64::ONE
            && self.m12.is_zero()
            && self.m20.is_zero()
            && self.m21.is_zero()
            && self.m22 == Fixed64::ONE
    }
}

impl Default for Transform3D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/transform_3d.rs"]
mod tests;
