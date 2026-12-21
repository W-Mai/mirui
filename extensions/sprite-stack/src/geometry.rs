use crate::{GeneratedStackAsset, HeightField, HeightFieldHandle, SpriteStackAsset};
use mirui::{
    core::{cache::Handle, model::ModelHandle},
    types::{Fixed, Fixed64},
};

pub(crate) fn trig(angle: Fixed) -> (Fixed, Fixed) {
    let a = Fixed::from_int(angle.to_int().rem_euclid(360)) + angle.fract();
    match a.to_int() {
        0 if a.fract().is_zero() => (Fixed::ZERO, Fixed::ONE),
        90 if a.fract().is_zero() => (Fixed::ONE, Fixed::ZERO),
        180 if a.fract().is_zero() => (Fixed::ZERO, -Fixed::ONE),
        270 if a.fract().is_zero() => (-Fixed::ONE, Fixed::ZERO),
        _ => (Fixed::sin_deg(a), Fixed::cos_deg(a)),
    }
}

/// Y points up. Yaw is measured around Y, pitch around X and roll around Z, in degrees.
/// `scale` applies `[sx, sy, sz]` in local space before rotation.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pose {
    pub position: [Fixed; 3],
    pub yaw: Fixed,
    pub pitch: Fixed,
    pub roll: Fixed,
    pub scale: [Fixed; 3],
}

#[mirui::native]
impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [Fixed::ZERO; 3],
            yaw: Fixed::ZERO,
            pitch: Fixed::ZERO,
            roll: Fixed::ZERO,
            scale: [Fixed::ONE; 3],
        }
    }
}

#[mirui::native]
impl Pose {
    pub fn at(x: impl Into<Fixed>, y: impl Into<Fixed>, z: impl Into<Fixed>) -> Self {
        Self {
            position: [x.into(), y.into(), z.into()],
            ..Self::default()
        }
    }

    pub fn scaled(mut self, uniform: impl Into<Fixed>) -> Self {
        let s = uniform.into();
        self.scale = [s, s, s];
        self
    }

    pub fn scaled_xyz(
        mut self,
        sx: impl Into<Fixed>,
        sy: impl Into<Fixed>,
        sz: impl Into<Fixed>,
    ) -> Self {
        self.scale = [sx.into(), sy.into(), sz.into()];
        self
    }

    pub fn rotated(
        mut self,
        yaw: impl Into<Fixed>,
        pitch: impl Into<Fixed>,
        roll: impl Into<Fixed>,
    ) -> Self {
        self.yaw = yaw.into();
        self.pitch = pitch.into();
        self.roll = roll.into();
        self
    }

    /// Compose a child pose in this pose's local Y-up frame (`+Z` forward).
    ///
    /// Rotations compose as 3×3 matrices matching `pitch(X) -> roll(Z) -> yaw(Y)`
    /// and extract canonical Euler angles without allocating. Child position is
    /// scaled and rotated by the parent; scale multiplies component-wise
    /// (shear-free approximation under non-uniform parent scale).
    pub fn compose(&self, child: Pose) -> Pose {
        compose_poses(*self, child)
    }
}

fn rotation_matrix(pose: Pose) -> [[Fixed64; 3]; 3] {
    let (sy, cy) = trig(pose.yaw);
    let (sp, cp) = trig(pose.pitch);
    let (sr, cr) = trig(pose.roll);
    let (sy, cy) = (Fixed64::from(sy), Fixed64::from(cy));
    let (sp, cp) = (Fixed64::from(sp), Fixed64::from(cp));
    let (sr, cr) = (Fixed64::from(sr), Fixed64::from(cr));
    let c0 = [cy * cr, sr, -sy * cr];
    let c1 = [-(cy * sr) * cp - sy * sp, cr * cp, (sy * sr) * cp - cy * sp];
    let c2 = [-(cy * sr) * sp + sy * cp, cr * sp, (sy * sr) * sp + cy * cp];
    [
        [c0[0], c1[0], c2[0]],
        [c0[1], c1[1], c2[1]],
        [c0[2], c1[2], c2[2]],
    ]
}

fn atan2_deg(y: Fixed64, x: Fixed64) -> Fixed {
    if y.is_zero() {
        return if x.is_negative() {
            Fixed::from_int(180)
        } else {
            Fixed::ZERO
        };
    }
    if x.is_zero() {
        return if y.is_positive() {
            Fixed::from_int(90)
        } else {
            Fixed::from_int(-90)
        };
    }
    let ys = (y * 64).to_fixed();
    let xs = (x * 64).to_fixed();
    if ys.is_zero() && xs.is_zero() {
        return Fixed::ZERO;
    }
    let rad = Fixed::atan2(ys, xs);
    (Fixed64::from(rad) * 180 / Fixed64::from(Fixed::PI)).to_fixed()
}

fn compose_poses(parent: Pose, child: Pose) -> Pose {
    let a = rotation_matrix(parent);
    let b = rotation_matrix(child);
    let mut m = [[Fixed64::ZERO; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            m[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    let cr = (m[1][1] * m[1][1] + m[1][2] * m[1][2]).sqrt();
    let (yaw, pitch, roll) = if cr > Fixed64::from_ratio(1, 256) {
        (
            atan2_deg(-m[2][0], m[0][0]),
            atan2_deg(m[1][2], m[1][1]),
            atan2_deg(m[1][0], cr),
        )
    } else {
        let roll = if m[1][0] >= Fixed64::ZERO {
            Fixed::from_int(90)
        } else {
            Fixed::from_int(-90)
        };
        (atan2_deg(m[0][2], m[2][2]), Fixed::ZERO, roll)
    };
    let scaled_child = [
        Fixed64::from(child.position[0]).mul_wide(Fixed64::from(parent.scale[0])),
        Fixed64::from(child.position[1]).mul_wide(Fixed64::from(parent.scale[1])),
        Fixed64::from(child.position[2]).mul_wide(Fixed64::from(parent.scale[2])),
    ];
    let position = core::array::from_fn(|r| {
        let offset = a[r][0].mul_wide(scaled_child[0])
            + a[r][1].mul_wide(scaled_child[1])
            + a[r][2].mul_wide(scaled_child[2]);
        parent.position[r] + offset.to_fixed()
    });
    let scale = core::array::from_fn(|i| parent.scale[i] * child.scale[i]);
    Pose {
        position,
        yaw,
        pitch,
        roll,
        scale,
    }
}

/// Geometry shared by the game and every view of an instance.
#[mirui::native(opaque(owned))]
pub enum Geometry {
    Sprite(Handle<SpriteStackAsset>),
    Prepared(&'static crate::PreparedSpriteStack<'static>),
    /// Samples projected cells of a sparse model and depth-tests them against other scene objects.
    Sampled(&'static crate::PreparedSpriteStack<'static>),
    Generated(GeneratedStackAsset),
    /// Renders the exposed faces of opaque cells with the scene depth buffer.
    Solid(Handle<crate::SolidStack<'static>>),
    Field(Handle<HeightField>),
    LiveField(HeightFieldHandle),
}

impl From<&'static crate::PreparedSpriteStack<'static>> for Geometry {
    fn from(s: &'static crate::PreparedSpriteStack<'static>) -> Self {
        Self::Prepared(s)
    }
}

#[mirui::native(name = "From_Handle_SpriteStackAsset_for_Geometry")]
impl From<Handle<SpriteStackAsset>> for Geometry {
    fn from(s: Handle<SpriteStackAsset>) -> Self {
        Self::Sprite(s)
    }
}

impl From<Handle<crate::SolidStack<'static>>> for Geometry {
    fn from(stack: Handle<crate::SolidStack<'static>>) -> Self {
        Self::Solid(stack)
    }
}

#[mirui::native(name = "From_GeneratedStackAsset_for_Geometry")]
impl From<GeneratedStackAsset> for Geometry {
    fn from(asset: GeneratedStackAsset) -> Self {
        Self::Generated(asset)
    }
}
impl From<Handle<HeightField>> for Geometry {
    fn from(f: Handle<HeightField>) -> Self {
        Self::Field(f)
    }
}
impl From<HeightField> for Geometry {
    fn from(f: HeightField) -> Self {
        Self::Field(Handle::new(f))
    }
}
#[mirui::native(name = "From_HeightFieldHandle_for_Geometry")]
impl From<HeightFieldHandle> for Geometry {
    fn from(f: HeightFieldHandle) -> Self {
        Self::LiveField(f)
    }
}

impl Geometry {
    pub fn with_field<R>(&self, read: impl FnOnce(&HeightField) -> R) -> Option<R> {
        match self {
            Self::Field(field) => Some(read(field.get())),
            Self::LiveField(field) => Some(field.read(read)),
            Self::Sprite(_)
            | Self::Prepared(_)
            | Self::Sampled(_)
            | Self::Generated(_)
            | Self::Solid(_) => None,
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/geometry.rs"]
mod tests;
