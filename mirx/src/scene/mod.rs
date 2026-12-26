mod codec;
mod header;
mod math;
mod op;
mod paint;
mod view;

pub use crate::error::VectorLoadError;
pub use crate::path::{Path, PathCmd};
pub use codec::{CodecError, VectorEncodeError, VectorReadError};
pub(crate) use header::VectorChunkHeader;
pub use op::{
    CompositeMode, FillRule, GlyphPlacement, GlyphPose, GlyphStyle, GlyphUnderline, LineCap,
    LineJoin, OverlayKind, ResourceRef, Scene, SceneOp, UnderlineStyle,
};
pub use paint::{GradientStop, GradientUnits, LinearGradient, Paint, RadialGradient, SpreadMode};
pub use view::VectorView;
