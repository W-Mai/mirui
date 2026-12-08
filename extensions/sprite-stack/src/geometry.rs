use crate::{GeneratedStackAsset, HeightField, HeightFieldHandle, SpriteStackAsset};
use mirui::{
    core::{cache::Handle, model::ModelHandle},
    types::Fixed,
};

/// Y points up. Yaw is measured around Y, pitch around X and roll around Z, in degrees.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pose {
    pub position: [Fixed; 3],
    pub yaw: Fixed,
    pub pitch: Fixed,
    pub roll: Fixed,
}

#[mirui::native]
impl Pose {
    pub fn at(x: impl Into<Fixed>, y: impl Into<Fixed>, z: impl Into<Fixed>) -> Self {
        Self {
            position: [x.into(), y.into(), z.into()],
            ..Self::default()
        }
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
