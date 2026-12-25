//! Bounded Unicode layout and shaping shared by widget measurement and render backends.

pub(crate) mod baseline;
pub(crate) mod geometry;
pub(crate) mod layout;
pub mod mirx;
#[cfg(feature = "complex-scripts")]
mod opentype;
pub(crate) mod path;

pub use crate::ui::widgets::text::{
    PathCaretGeometry, PathCaretHit, PathSelectionRibbon, PathTextGeometryError,
};
pub use geometry::{TextGeometry, TextGeometryRead};
pub(crate) use layout::TextLayoutHandle;
pub use layout::{
    TextEngine, TextLayout, TextLayoutBuffer, TextLayoutCapacity, TextLayoutError,
    TextLayoutLimits, TextMeasure,
};
pub use path::{PathAccess, PathAccessError, PathDirection, TextPath};
pub use textflow::TextFlow;
pub use textflow::shaping::{
    FlowPoint, FontAccessError, FontFeature, FontId, FontMetrics, GlyphId, GlyphSource,
    PositionedGlyph, ShapeError, ShapeRequest, ShapedGlyph, SimpleTypeface, Typeface,
};
pub use textflow::workspace::WorkspaceCapacity;
