use crate::render::font::Font;
use crate::render::glyph_run::PosedGlyphs;
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::render::texture::Texture;
use crate::types::{Color, Fixed, Opa, Point, Rect, Transform};

pub use super::paint::Paint;
pub use super::raster::{LineCap, LineJoin};
pub use super::text_style::{GlyphStyle, GlyphUnderline, UnderlineStyle};

#[path = "command_api.rs"]
mod api;
pub(crate) use api::with_command;
pub use api::{__native_derived_DrawCommand, __native_type_DrawCommand, DASH_INLINE, UNDESCRIBED};

/// Straight-alpha blending. Opaque targets fold each mode into the destination
/// with the source alpha; transparent targets also account for destination
/// alpha. A zero-alpha source leaves the destination unchanged.
///
/// | mode | SwRenderer | wgpu | sdl_gpu | web_canvas |
/// |---|---|---|---|---|
/// | SourceOver / Add | full | full | full (native) | full |
/// | Screen / Multiply | full | full | full | full |
/// | Darken / Lighten / Difference | full | exact bounded fallback | exact bounded fallback | full |
///
/// Unsupported native image semantics are resolved by the backend before draw
/// submission. Backends with target readback use a clipped exact fallback when
/// caller-provided workspace is available and otherwise return a typed error.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompositeMode {
    /// `out = src*src.a + dst*(1 - src.a)`. Default; matches v0.36.0.
    #[default]
    SourceOver,
    /// `out = saturate(src*src.a + dst)`. LED glow / fire / additive sprites.
    Add,
    /// `out = 1 - (1 - src*src.a)*(1 - dst)`. Soft glow / DropGlow halo.
    Screen,
    /// `out = (src*src.a)*dst/255 + dst*(1 - src.a)`. Tint / shading.
    Multiply,
    /// `out = min(src*src.a, dst) + dst*(1 - src.a)`. Photoshop Darken.
    Darken,
    /// `out = max(src*src.a, dst) + dst*(1 - src.a)`. Photoshop Lighten.
    Lighten,
    /// `out = |src*src.a - dst| + dst*(1 - src.a)`. Inversion / creative.
    Difference,
}

impl CompositeMode {
    /// Per-channel formula at `src.a == 255`. The caller folds `src.a`
    /// back via the standard non-premul `out = m * src.a + dst *
    /// (255 - src.a)` weight, so `src.a == 0` always preserves `dst`
    /// and `src.a == 255` yields exactly the value returned here.
    ///
    /// Internal arithmetic is u32 to keep the 255 × 255 path from
    /// overflowing; division by 255 uses the `(x + 127) / 255`
    /// round-to-nearest approximation, exact within ±1 over u8.
    #[inline]
    pub fn blend_channel(self, src: u8, dst: u8) -> u8 {
        match self {
            Self::SourceOver => src,
            Self::Add => crate::render::math::composite_add(src, dst),
            Self::Screen => crate::render::math::composite_screen(src, dst),
            Self::Multiply => crate::render::math::composite_multiply(src, dst),
            Self::Darken => src.min(dst),
            Self::Lighten => src.max(dst),
            Self::Difference => src.abs_diff(dst),
        }
    }
}

/// Inset borders (in source texels) that remain unstretched when drawing a
/// 9-slice sprite or UI frame.
///
/// Fields follow CSS top / right / bottom / left order, matching
/// [`crate::ui::layout::Padding`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NineSlice {
    pub top: Fixed,
    pub right: Fixed,
    pub bottom: Fixed,
    pub left: Fixed,
}

#[mirui::native]
impl NineSlice {
    /// Zero inset on every edge.
    pub const ZERO: Self = Self {
        top: Fixed::ZERO,
        right: Fixed::ZERO,
        bottom: Fixed::ZERO,
        left: Fixed::ZERO,
    };

    /// Construct a `const`-evaluable 9-slice inset specification in CSS
    /// top / right / bottom / left order.
    #[inline]
    pub const fn from_fixed(top: Fixed, right: Fixed, bottom: Fixed, left: Fixed) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Construct equal integer-texel insets on all four sides (`const`-evaluable).
    #[inline]
    pub const fn px(v: i32) -> Self {
        let v = Fixed::from_int(v);
        Self::from_fixed(v, v, v, v)
    }

    /// Construct symmetric horizontal (`left`/`right`) and vertical (`top`/`bottom`)
    /// integer-texel insets (`const`-evaluable).
    #[inline]
    pub const fn hv_px(horizontal: i32, vertical: i32) -> Self {
        let h = Fixed::from_int(horizontal);
        let v = Fixed::from_int(vertical);
        Self::from_fixed(v, h, v, h)
    }

    /// Construct integer-texel insets in CSS top / right / bottom / left order (`const`-evaluable).
    #[inline]
    pub const fn new_px(top: i32, right: i32, bottom: i32, left: i32) -> Self {
        Self::from_fixed(
            Fixed::from_int(top),
            Fixed::from_int(right),
            Fixed::from_int(bottom),
            Fixed::from_int(left),
        )
    }

    /// Construct a 9-slice inset specification in CSS top / right / bottom / left order.
    #[inline]
    pub fn new(
        top: impl Into<Fixed>,
        right: impl Into<Fixed>,
        bottom: impl Into<Fixed>,
        left: impl Into<Fixed>,
    ) -> Self {
        Self::from_fixed(top.into(), right.into(), bottom.into(), left.into())
    }

    /// Construct equal insets on all four sides.
    #[inline]
    pub fn all(v: impl Into<Fixed>) -> Self {
        let v = v.into();
        Self::from_fixed(v, v, v, v)
    }

    /// Construct symmetric horizontal (`left`/`right`) and vertical (`top`/`bottom`) insets.
    #[inline]
    pub fn hv(horizontal: impl Into<Fixed>, vertical: impl Into<Fixed>) -> Self {
        let h = horizontal.into();
        let v = vertical.into();
        Self::from_fixed(v, h, v, h)
    }
}

/// How a raster texture fills its destination rectangle.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageMode {
    /// Stretch the source region directly to the destination bounds.
    #[default]
    Stretch,
    /// Repeat the source region across the destination bounds, clipped cleanly
    /// at the destination edges.
    ///
    /// When `tile_size` is `None`, each tile uses the source region's texel dimensions.
    Repeat { tile_size: Option<Point> },
    /// Preserve source corner borders while stretching edges and center.
    NineSlice(NineSlice),
}

#[mirui::native]
impl ImageMode {
    /// Repeat using the source region's natural texel dimensions as the tile size.
    #[inline]
    pub const fn repeat() -> Self {
        Self::Repeat { tile_size: None }
    }

    /// Repeat using an explicit logical tile size.
    #[inline]
    pub const fn repeat_sized(tile_size: Point) -> Self {
        Self::Repeat {
            tile_size: Some(tile_size),
        }
    }
}

/// Draw operation submitted to a renderer through a checked draw request.
///
/// All coordinate fields (`area`, `pos`, path points, `radius`, `width`) are
/// in **logical pixels**. Each drawable variant carries its local [`Transform`].
/// An optional `quad` is explicit leaf geometry, not inherited projective
/// state. Widget and scene homographies are supplied through
/// [`crate::render::renderer::Renderer::submit`].
#[derive(Clone, Copy)]
pub enum DrawCommand<'a> {
    Fill {
        area: Rect,
        transform: Transform,
        quad: Option<[Point; 4]>,
        color: Color,
        radius: Fixed,
        opa: Opa,
    },
    Border {
        area: Rect,
        transform: Transform,
        quad: Option<[Point; 4]>,
        color: Color,
        width: Fixed,
        radius: Fixed,
        opa: Opa,
    },
    GlyphRun {
        pos: Point,
        transform: Transform,
        glyphs: &'a [textflow::shaping::PositionedGlyph],
        font: &'a Font,
        color: Color,
        style: GlyphStyle,
        opa: Opa,
    },
    PosedGlyphRun {
        pos: Point,
        transform: Transform,
        glyphs: PosedGlyphs<'a>,
        font: &'a Font,
        color: Color,
        style: GlyphStyle,
        opa: Opa,
    },
    Line {
        p1: Point,
        p2: Point,
        transform: Transform,
        color: Color,
        width: Fixed,
        opa: Opa,
    },
    /// Stroked arc on a circle (center, radius). Angles in degrees, CCW.
    Arc {
        center: Point,
        transform: Transform,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        color: Color,
        width: Fixed,
        opa: Opa,
    },
    /// Blit `texture` (or `src_rect` texel sub-region when `Some`) at `pos`,
    /// scaling (nearest) to `size` logical pixels. `radius > 0` clips to a
    /// rounded rectangle via SDF coverage. `composite` selects the blend
    /// formula — see [`CompositeMode`] for per-mode backend support.
    Blit {
        pos: Point,
        size: Point,
        transform: Transform,
        quad: Option<[Point; 4]>,
        texture: &'a Texture<'a>,
        src_rect: Option<Rect>,
        opa: Opa,
        radius: Fixed,
        composite: CompositeMode,
    },
    /// Fill the closed region described by `path`. Path vertices are in
    /// logical pixels. Unsupported native paint combinations may use a bounded
    /// exact fallback and otherwise return a typed route error.
    FillPath {
        path: &'a Path,
        transform: Transform,
        paint: &'a Paint,
        opa: Opa,
        fill_rule: FillRule,
    },
    /// Stroke `path` with `width` logical pixels. Cap/join follow SVG
    /// semantics; `miter_limit` defaults to 4.0 when omitted by the
    /// caller. Unsupported paint combinations return a typed route error.
    StrokePath {
        path: &'a Path,
        transform: Transform,
        paint: &'a Paint,
        width: Fixed,
        opa: Opa,
        line_cap: LineCap,
        line_join: LineJoin,
        miter_limit: Fixed,
        dash: &'a [Fixed],
    },
    PushClip {
        path: &'a Path,
        transform: Transform,
        fill_rule: FillRule,
    },
    PopClip,
    ApplyBlur {
        alpha: Fixed,
        region: Rect,
    },
}

impl DrawCommand<'_> {
    #[inline]
    pub fn transform(&self) -> Transform {
        match *self {
            Self::Fill { transform, .. }
            | Self::Border { transform, .. }
            | Self::GlyphRun { transform, .. }
            | Self::PosedGlyphRun { transform, .. }
            | Self::Line { transform, .. }
            | Self::Arc { transform, .. }
            | Self::Blit { transform, .. }
            | Self::FillPath { transform, .. }
            | Self::StrokePath { transform, .. }
            | Self::PushClip { transform, .. } => transform,
            Self::PopClip | Self::ApplyBlur { .. } => Transform::IDENTITY,
        }
    }
}

crate::types::wire_mirror!(
    CompositeMode = mirui_schema::render::CompositeMode {
        SourceOver,
        Add,
        Screen,
        Multiply,
        Darken,
        Lighten,
        Difference
    }
);

#[cfg(test)]
#[path = "../../tests/unit/render/command/blit_slice_tests.rs"]
mod blit_slice_tests;
#[cfg(test)]
#[path = "../../tests/unit/render/command/composite_mode_tests.rs"]
mod composite_mode_tests;
