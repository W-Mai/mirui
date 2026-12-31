//! Font resources, glyph identity and raster access.
//!
//! [`FontManager`] (a `ResourceManager<Font>`) is the World resource
//! that maps a [`FontToken`] cache key to a concrete [`Font`]. Built-in
//! widgets resolve a [`FontStack`] through the manager. The fallback provider
//! is an embedded MIRX face; external font formats plug in through
//! [`FontProvider`].

pub mod mirx;
mod pixel_grid;
#[cfg(feature = "runtime-ttf")]
pub mod runtime_ttf;
pub(crate) mod scalar;
pub(super) mod sdf;
mod stack;
pub mod static_bitmap;
#[cfg(feature = "tui")]
pub mod terminal;

#[cfg(feature = "runtime-ttf")]
pub use runtime_ttf::{
    DEFAULT_BUDGET_BYTES as RUNTIME_TTF_DEFAULT_BUDGET_BYTES, RuntimeTtfBytes, RuntimeTtfError,
    RuntimeTtfFontProvider,
};
pub use static_bitmap::{
    StaticBitmapFont, StaticBitmapFormat, StaticBitmapGlyph, StaticSparseGlyph,
};

use alloc::{borrow::Cow, boxed::Box, rc::Rc};

use crate::core::resource::{HasProbe, ResourceManager};
use crate::ecs::World;
use crate::types::{Fixed, Point, Rect, Transform, fixed::to_textflow};
pub(crate) use stack::{FontStackCapacityError, ResolvedFontStack, ResolvedFontStackCache};

pub use textflow::shaping::{FontId as FontFaceId, GlyphId};

#[mirui::native]
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FontSurfaceId(u64);

#[mirui::native]
impl FontSurfaceId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum GlyphSurfaceError {
    UnsupportedLayout,
    StrideTooSmall { minimum: u32, actual: u32 },
    SizeOverflow,
    DataTooSmall { needed: usize, available: usize },
}

#[derive(Clone, Copy, Debug)]
pub struct GlyphSurface<'a> {
    samples: &'a [u8],
    width: u32,
    height: u32,
    stride: u32,
    sample_layout: ::mirx::image::SampleLayout,
    alignment: ::mirx::types::ByteAlignment,
    id: FontSurfaceId,
    content_revision: u64,
}

impl<'a> GlyphSurface<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        samples: &'a [u8],
        width: u32,
        height: u32,
        stride: u32,
        sample_layout: ::mirx::image::SampleLayout,
        alignment: ::mirx::types::ByteAlignment,
        id: FontSurfaceId,
    ) -> Result<Self, GlyphSurfaceError> {
        let geometry = sample_layout
            .plane_geometry(width, height, 0)
            .filter(|_| sample_layout.is_alpha())
            .ok_or(GlyphSurfaceError::UnsupportedLayout)?;
        let minimum = geometry
            .minimum_stride()
            .ok_or(GlyphSurfaceError::SizeOverflow)?;
        if stride < minimum {
            return Err(GlyphSurfaceError::StrideTooSmall {
                minimum,
                actual: stride,
            });
        }
        let needed = usize::try_from(stride)
            .ok()
            .and_then(|value| value.checked_mul(height as usize))
            .ok_or(GlyphSurfaceError::SizeOverflow)?;
        if samples.len() < needed {
            return Err(GlyphSurfaceError::DataTooSmall {
                needed,
                available: samples.len(),
            });
        }
        Ok(Self {
            samples,
            width,
            height,
            stride,
            sample_layout,
            alignment,
            id,
            content_revision: 0,
        })
    }

    /// Tag this surface with a monotonically increasing content revision for
    /// dynamically populated atlas pages whose pixel storage grows in place
    /// under a stable [`FontSurfaceId`].
    #[inline]
    pub const fn with_content_revision(mut self, revision: u64) -> Self {
        self.content_revision = revision;
        self
    }

    #[inline]
    pub const fn content_revision(self) -> u64 {
        self.content_revision
    }

    pub const fn samples(self) -> &'a [u8] {
        self.samples
    }

    pub const fn width(self) -> u32 {
        self.width
    }

    pub const fn height(self) -> u32 {
        self.height
    }

    pub const fn stride(self) -> u32 {
        self.stride
    }

    pub const fn sample_layout(self) -> ::mirx::image::SampleLayout {
        self.sample_layout
    }

    pub const fn alignment(self) -> ::mirx::types::ByteAlignment {
        self.alignment
    }

    pub const fn id(self) -> FontSurfaceId {
        self.id
    }

    pub fn address_is_aligned(self) -> bool {
        self.samples.is_empty()
            || self.samples.as_ptr() as usize % self.alignment.get() as usize == 0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RasterGlyph<'a> {
    pub surface: GlyphSurface<'a>,
    pub region: Option<::mirx::image::Region>,
    pub offset_x: Fixed,
    pub offset_y: Fixed,
    pub representation: ::mirx::font::FontRepresentation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RasterQuad {
    pub rect: Rect,
    pub transform: Transform,
}

impl RasterGlyph<'_> {
    fn local_rect(self, requested_size: u16) -> Option<Rect> {
        let region = self
            .region
            .filter(|region| region.width() > 0 && region.height() > 0)?;
        let scale = Fixed::from_int(i32::from(requested_size))
            / Fixed::from_int(i32::from(self.representation.design_ppem().max(1)));
        Some(Rect {
            x: self.offset_x,
            y: Fixed::ZERO - self.offset_y,
            w: Fixed::from_int(i32::try_from(region.width()).ok()?) * scale,
            h: Fixed::from_int(i32::try_from(region.height()).ok()?) * scale,
        })
    }

    #[cfg(any(feature = "wgpu", test))]
    pub(crate) fn positioned_quad(
        self,
        pos: Point,
        first_origin: textflow::shaping::FlowPoint,
        glyph: &textflow::shaping::PositionedGlyph,
        requested_size: u16,
        ascender: Fixed,
        transform: Transform,
    ) -> Option<RasterQuad> {
        let dx = glyph
            .origin
            .x
            .checked_sub(first_origin.x)?
            .checked_add(glyph.offset.x)?;
        let dy = glyph
            .origin
            .y
            .checked_sub(first_origin.y)?
            .checked_add(glyph.offset.y)?;
        let mut rect = self.local_rect(requested_size)?;
        rect.x = pos.x + crate::types::fixed::from_textflow(dx) + self.offset_x;
        rect.y = pos.y + ascender + crate::types::fixed::from_textflow(dy) - self.offset_y;
        Some(RasterQuad { rect, transform })
    }

    pub(crate) fn posed_quad(
        self,
        pos: Point,
        frame: textflow::placement::GlyphFrame,
        requested_size: u16,
        transform: Transform,
    ) -> Option<RasterQuad> {
        let rect = self.local_rect(requested_size)?;
        let tangent = Point {
            x: crate::types::fixed::from_textflow(frame.unit_tangent.x),
            y: crate::types::fixed::from_textflow(frame.unit_tangent.y),
        };
        let origin = Point {
            x: pos.x + crate::types::fixed::from_textflow(frame.local_origin.x),
            y: pos.y + crate::types::fixed::from_textflow(frame.local_origin.y),
        };
        let pose = Transform {
            m00: tangent.x,
            m01: Fixed::ZERO - tangent.y,
            tx: origin.x,
            m10: tangent.y,
            m11: tangent.x,
            ty: origin.y,
        };
        Some(RasterQuad {
            rect,
            transform: transform.compose(&pose),
        })
    }
}

/// One glyph the renderer consumes: an `advance` for layout and a
/// [`GlyphKind`] payload that selects the rasterization scheme.
#[derive(Clone, Debug)]
pub struct Glyph<'a> {
    /// Horizontal advance in logical pixels at the requested size.
    pub advance: crate::types::Fixed,
    pub kind: GlyphKind<'a>,
}

#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct RasterRunKey {
    glyph_hash: u64,
    face_id: FontFaceId,
    revision: u64,
    ppem: u16,
    color_rgb: u32,
    scale: Fixed,
}

#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
impl RasterRunKey {
    fn new(
        font: &Font,
        glyphs: &[textflow::shaping::PositionedGlyph],
        color: &crate::types::Color,
        scale: Fixed,
    ) -> Self {
        let mut glyph_hash = 0xcbf2_9ce4_8422_2325;
        for glyph in glyphs {
            Self::extend(&mut glyph_hash, &glyph.glyph_id().value().to_le_bytes());
            Self::extend(&mut glyph_hash, &glyph.origin.x.to_le_bytes());
            Self::extend(&mut glyph_hash, &glyph.origin.y.to_le_bytes());
            Self::extend(&mut glyph_hash, &glyph.offset.x.to_le_bytes());
            Self::extend(&mut glyph_hash, &glyph.offset.y.to_le_bytes());
        }
        Self {
            glyph_hash,
            face_id: font.face_id(),
            revision: font.revision(),
            ppem: font.size,
            color_rgb: u32::from_be_bytes([color.r, color.g, color.b, 0]),
            scale,
        }
    }

    fn extend(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
}

#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RasterRunBounds {
    pub offset: Point,
    pub size: Point,
    pub width: u16,
    pub height: u16,
}

#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
impl RasterRunBounds {
    fn from_logical(bounds: crate::types::Rect, scale: Fixed) -> Option<Self> {
        if scale <= Fixed::ZERO {
            return None;
        }
        let physical = crate::types::Rect {
            x: bounds.x * scale,
            y: bounds.y * scale,
            w: bounds.w * scale,
            h: bounds.h * scale,
        };
        let (x0, y0, x1, y1) = physical.pixel_bounds();
        let width = u16::try_from(x1.checked_sub(x0)?)
            .ok()
            .filter(|value| *value > 0)?;
        let height = u16::try_from(y1.checked_sub(y0)?)
            .ok()
            .filter(|value| *value > 0)?;
        Some(Self {
            offset: Point {
                x: Fixed::from_int(x0) / scale,
                y: Fixed::from_int(y0) / scale,
            },
            size: Point {
                x: Fixed::from_int(i32::from(width)) / scale,
                y: Fixed::from_int(i32::from(height)) / scale,
            },
            width,
            height,
        })
    }

    fn new(
        font: &Font,
        glyphs: &[textflow::shaping::PositionedGlyph],
        output_ppem: u16,
        scale: Fixed,
    ) -> Option<Self> {
        if scale <= Fixed::ZERO {
            return None;
        }
        Self::from_logical(font.glyph_run_local_bounds(glyphs, output_ppem)?, scale)
    }
}

pub(crate) fn scaled_glyph_raster_extent(extent: u16, scale: Fixed) -> Option<u16> {
    let pixels = (Fixed::from(extent) * scale).ceil().to_int();
    u16::try_from(pixels).ok().filter(|value| *value > 0)
}

#[inline]
pub(crate) fn output_ppem(ppem: u16, scale: Fixed) -> u16 {
    scaled_glyph_raster_extent(ppem.max(1), scale).unwrap_or(u16::MAX)
}

/// Rasterization scheme tag — renderers match on this to pick how to
/// draw the glyph. `non_exhaustive` so new variants stay non-breaking.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum GlyphKind<'a> {
    /// Borrowed scalar samples in their declared physical plane.
    Raster {
        samples: &'a [u8],
        stride: u32,
        region: ::mirx::image::Region,
        representation: ::mirx::font::FontRepresentation,
        /// Horizontal offset in logical pixels at the requested size.
        bearing_x: crate::types::Fixed,
        /// Baseline offset in logical pixels at the requested size.
        bearing_y: crate::types::Fixed,
    },
}

/// Cheap font metadata that layout reads without touching glyph data.
///
/// All values in pixels. `line_height` is the recommended vertical
/// advance between baselines.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontMetrics {
    pub ascender: crate::types::Fixed,
    pub descender: crate::types::Fixed,
    pub line_height: crate::types::Fixed,
}

/// Physical placement for one glyph in an axis-aligned run. The source
/// region is nonempty and borrows its samples from the selected strike.
pub(super) struct PositionedRaster<'a> {
    pub(super) surface_id: FontSurfaceId,
    pub(super) samples: &'a [u8],
    pub(super) stride: u32,
    pub(super) region: ::mirx::image::Region,
    pub(super) kind: ::mirx::font::FontRepresentationKind,
    pub(super) origin: Point,
    pub(super) texel: Fixed,
}

/// The two coverage filters sample a transparent border half a texel beyond
/// the strike. Drawing and paint measurement must agree on this support.
pub(super) fn magnified_bitmap(bits: u8, texel: Fixed) -> bool {
    matches!(bits, 1 | 8) && texel > Fixed::ONE && texel <= Fixed::from_int(128)
}

impl PositionedRaster<'_> {
    fn pixel_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let step = self.texel.to_bits();
        if step <= 0 {
            return None;
        }
        let border = match self.kind {
            ::mirx::font::FontRepresentationKind::Coverage { bits }
                if magnified_bitmap(bits, self.texel) =>
            {
                (step + 1) / 2
            }
            _ => 0,
        };
        // Round outwards in Q8 before narrowing. A valid atlas may be
        // larger than the range of a physical Fixed coordinate.
        let span = |start: Fixed, length: u32| {
            let start = i64::from(start.to_bits());
            let end = start + i64::from(length) * i64::from(step);
            let lo = (start - i64::from(border)) >> 8;
            let hi = (end + i64::from(border) + 255) >> 8;
            Some((i32::try_from(lo).ok()?, i32::try_from(hi).ok()?))
        };
        let (left, right) = span(self.origin.x, self.region.width())?;
        let (top, bottom) = span(self.origin.y, self.region.height())?;
        Some((left, top, right, bottom))
    }
}

struct PositionedRasterCursor {
    first: textflow::shaping::FlowPoint,
    size: u16,
    scale: Fixed,
    base_x: Fixed,
    base_y: Fixed,
    unit_scale: bool,
    cached_texel: Option<(u16, Fixed)>,
}

impl PositionedRasterCursor {
    #[inline]
    fn new(
        first: textflow::shaping::FlowPoint,
        pos: Point,
        ascender: Fixed,
        scale: Fixed,
        size: u16,
    ) -> Self {
        Self {
            first,
            size,
            scale,
            base_x: pos.x.floor(),
            base_y: pos.y.floor() + (ascender * scale).floor(),
            unit_scale: scale == Fixed::ONE,
            cached_texel: None,
        }
    }

    #[inline(always)]
    fn resolve<'a>(
        &mut self,
        glyph: &textflow::shaping::PositionedGlyph,
        raster: RasterGlyph<'a>,
    ) -> Option<PositionedRaster<'a>> {
        let region = raster
            .region
            .filter(|r| r.width() != 0 && r.height() != 0)?;
        let dx = glyph
            .origin
            .x
            .checked_sub(self.first.x)?
            .checked_add(glyph.offset.x)?;
        let dy = glyph
            .origin
            .y
            .checked_sub(self.first.y)?
            .checked_add(glyph.offset.y)?;
        let (pen_x, pen_y) = if self.unit_scale {
            (
                self.base_x + crate::types::fixed::from_textflow(dx),
                self.base_y + crate::types::fixed::from_textflow(dy).floor(),
            )
        } else {
            (
                self.base_x + crate::types::fixed::from_textflow(dx) * self.scale,
                self.base_y + (crate::types::fixed::from_textflow(dy) * self.scale).floor(),
            )
        };
        let design_ppem = raster.representation.design_ppem().max(1);
        let texel = match self.cached_texel {
            Some((cached_design, texel)) if cached_design == design_ppem => texel,
            _ => {
                let texel = Fixed::from_int(i32::from(self.size))
                    / Fixed::from_int(i32::from(design_ppem))
                    * self.scale;
                self.cached_texel = Some((design_ppem, texel));
                texel
            }
        };
        let (offset_x, offset_y) = if self.unit_scale {
            (raster.offset_x, raster.offset_y)
        } else {
            (raster.offset_x * self.scale, raster.offset_y * self.scale)
        };
        let origin = if texel == Fixed::ONE {
            Point::new(pen_x.floor() + offset_x.floor(), pen_y - offset_y.floor())
        } else {
            Point::new(pen_x + offset_x, pen_y - offset_y)
        };
        Some(PositionedRaster {
            surface_id: raster.surface.id(),
            samples: raster.surface.samples(),
            stride: raster.surface.stride(),
            region,
            kind: raster.representation.kind(),
            origin,
            texel,
        })
    }
}

impl Font {
    pub(super) fn visit_positioned_rasters(
        &self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        scale: Fixed,
        size: u16,
        mut visit: impl FnMut(PositionedRaster<'_>) -> bool,
    ) {
        let Some(first) = glyphs.first().map(|g| g.origin) else {
            return;
        };
        let size = size.max(1);
        let output = output_ppem(size, scale);
        let mut cursor =
            PositionedRasterCursor::new(first, pos, self.metrics(size).ascender, scale, size);
        self.provider()
            .visit_rasters(glyphs, size, output, &mut |index, raster| match cursor
                .resolve(&glyphs[index], raster)
            {
                Some(positioned) => visit(positioned),
                None => true,
            });
    }

    pub(super) fn for_each_positioned_raster(
        &self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        scale: Fixed,
        size: u16,
        mut visit: impl FnMut(PositionedRaster<'_>),
    ) {
        self.visit_positioned_rasters(pos, glyphs, scale, size, |positioned| {
            visit(positioned);
            true
        });
    }
}

/// The baseline snaps to the pixel grid. Keep subpixel x until the selected
/// strike determines whether the run can blit at its native size.
#[cfg(any(feature = "sdl-gpu", test))]
pub(super) fn raster_glyph_origin(
    physical_pos: Point,
    first: textflow::shaping::FlowPoint,
    glyph: &textflow::shaping::PositionedGlyph,
    ascender: Fixed,
    scale: Fixed,
) -> Option<Point> {
    let dx = glyph
        .origin
        .x
        .checked_sub(first.x)?
        .checked_add(glyph.offset.x)?;
    let dy = glyph
        .origin
        .y
        .checked_sub(first.y)?
        .checked_add(glyph.offset.y)?;
    Some(Point {
        x: physical_pos.x.floor() + crate::types::fixed::from_textflow(dx) * scale,
        y: physical_pos.y.floor()
            + (ascender * scale).floor()
            + (crate::types::fixed::from_textflow(dy) * scale).floor(),
    })
}

#[cfg(any(feature = "sdl-gpu", test))]
pub(super) fn raster_glyph_rect(
    origin: Point,
    bearing: Point,
    region: ::mirx::image::Region,
    requested_size: u16,
    design_ppem: u16,
    scale: Fixed,
) -> (i32, i32, u16, u16) {
    let glyph_scale = Fixed::from_int(i32::from(requested_size))
        / Fixed::from_int(i32::from(design_ppem.max(1)))
        * scale;
    let extent = |value: u32| {
        let raw_scale =
            u64::try_from(crate::types::fixed::storage::to_i32(glyph_scale)).unwrap_or(0);
        (u64::from(value) * raw_scale)
            .div_ceil(256)
            .clamp(1, u64::from(u16::MAX)) as u16
    };
    (
        origin.x.to_int() + (bearing.x * scale).to_int(),
        origin.y.to_int() - (bearing.y * scale).to_int(),
        extent(region.width()),
        extent(region.height()),
    )
}

/// Format adapter used by both paragraph layout and render backends.
pub trait FontProvider: 'static {
    fn face_id(&self) -> FontFaceId;
    /// Revision of coverage, metrics, shaping and glyph data. Mutable providers advance this value when those inputs change; immutable providers can keep the default.
    fn revision(&self) -> u64 {
        0
    }
    fn map_char(&self, ch: char) -> Option<GlyphId>;
    fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed>;
    /// Returns raster storage selected for `output_ppem`, with placement
    /// expressed in logical pixels at `layout_ppem`.
    fn raster(&self, glyph: GlyphId, layout_ppem: u16, output_ppem: u16)
    -> Option<RasterGlyph<'_>>;
    /// Scoped raster access for providers whose raster storage is backed by an
    /// interior-mutable cache (such as a dynamically paged atlas). Static
    /// providers inherit the default implementation delegating to [`Self::raster`].
    fn with_raster(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
        visit: &mut dyn FnMut(RasterGlyph<'_>),
    ) -> bool {
        if let Some(raster) = self.raster(glyph, layout_ppem, output_ppem) {
            visit(raster);
            true
        } else {
            false
        }
    }
    /// Visit rasters for a positioned glyph slice, allowing strike-backed
    /// providers to bind the active representation and atlas surface once per run.
    /// Returning `false` from `visit` stops iteration early.
    fn visit_rasters(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        layout_ppem: u16,
        output_ppem: u16,
        visit: &mut dyn FnMut(usize, RasterGlyph<'_>) -> bool,
    ) {
        for (index, glyph) in glyphs.iter().enumerate() {
            let mut keep_going = true;
            self.with_raster(glyph.glyph_id(), layout_ppem, output_ppem, &mut |raster| {
                keep_going = visit(index, raster);
            });
            if !keep_going {
                break;
            }
        }
    }
    fn metrics(&self, ppem: u16) -> FontMetrics;

    /// The size this face lays out and draws a text that asks for `ppem`.
    /// Faces that draw at any size keep it.
    fn snap_ppem(&self, ppem: u16) -> u16 {
        ppem
    }

    fn notdef_glyph(&self) -> Option<GlyphId> {
        Some(GlyphId::new(0))
    }

    fn pair_kerning(&self, _left: GlyphId, _right: GlyphId, _ppem: u16) -> Fixed {
        Fixed::ZERO
    }

    fn shaping_data(&self) -> Option<&[u8]> {
        None
    }

    /// Returns `true` when shaping may depend on `ShapeRequest::line_edges`,
    /// OpenType substitutions/positioning, or complex script rules.
    ///
    /// Returning `false` promises that shaping output is independent of
    /// `ShapeRequest::line_edges`, allowing `textflow` to reuse Pass 1 runs.
    fn supports_complex_shaping(&self) -> bool {
        self.shaping_data().is_some()
    }

    /// Returns `false` when `pair_kerning` (and non-complex shaping) is
    /// guaranteed to produce zero cross-glyph kerning adjustments.
    ///
    /// Only consulted when `supports_complex_shaping()` returns `false`.
    fn has_kerning(&self) -> bool {
        true
    }

    /// Heap bytes owned by this provider for cache accounting. Flash-backed
    /// `'static` providers keep the default `0`.
    fn memory_bytes(&self) -> usize {
        0
    }

    fn covers(&self, cluster: &str) -> bool {
        !cluster.is_empty() && cluster.chars().all(|ch| self.map_char(ch).is_some())
    }

    /// Invoke `visit` with the UTF-8 grapheme text backing `glyph` for symbolic
    /// providers (such as terminal cell fonts). Returns `true` if `visit` ran.
    fn with_glyph_text(&self, _glyph: GlyphId, _visit: &mut dyn FnMut(&str)) -> bool {
        false
    }

    /// Local ink bounds of `glyph` at `ppem` relative to the line top-left,
    /// used when `raster()` returns `None` (e.g. symbolic terminal fonts).
    fn glyph_ink_bounds(&self, _glyph: GlyphId, _ppem: u16) -> Option<Rect> {
        None
    }

    /// Frame-boundary hook invoked before layout and shaping (used by dynamic
    /// symbolic providers to recycle stale interned clusters cleanly between frames).
    fn on_frame_start(&self) {}

    /// Optional custom or complex shaping hook for providers with OpenType or
    /// script-specific shaping tables.
    ///
    /// Returning `None` delegates to scalar shaping when the full text engine
    /// is active without anchoring complex-shaping code in the provider vtable.
    fn custom_shape_into(
        &self,
        _ppem: u16,
        _request: &textflow::shaping::ShapeRequest<'_>,
        _output: &mut [textflow::shaping::ShapedGlyph],
    ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
        None
    }
}

#[derive(Clone)]
pub(super) enum FontProviderStorage {
    Static(&'static dyn FontProvider),
    Shared(Rc<dyn FontProvider>),
}

impl FontProviderStorage {
    #[inline]
    pub(super) fn provider(&self) -> &dyn FontProvider {
        match self {
            Self::Static(provider) => *provider,
            Self::Shared(provider) => provider.as_ref(),
        }
    }

    #[inline]
    pub(super) fn storage_identity(&self) -> usize {
        match self {
            Self::Static(provider) => (*provider as *const dyn FontProvider as *const ()) as usize,
            Self::Shared(provider) => Rc::as_ptr(provider) as *const () as usize,
        }
    }
}

/// A font resource with shared or static provider storage and logical pixel size.
#[mirui::native(opaque(fields))]
#[derive(Clone)]
pub struct Font {
    pub family: Cow<'static, str>,
    pub size: u16,
    #[native(skip)]
    provider: FontProviderStorage,
}

impl core::fmt::Debug for Font {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Font")
            .field("family", &self.family)
            .field("size", &self.size)
            .field("face_id", &self.face_id())
            .finish_non_exhaustive()
    }
}

#[mirui::native]
impl Default for Font {
    /// Opens the embedded ASCII MIRX font at 8 px; clones share its provider.
    #[native(no_panic = "embedded font is validated during asset generation")]
    fn default() -> Self {
        let provider = mirx::MirxFontProvider::from_mirx(
            include_bytes!("assets/default.mirx"),
            &::mirx::reader::PayloadLimits::EMBEDDED,
        )
        .expect("embedded font is validated during asset generation");
        Self {
            family: Cow::Borrowed("default"),
            size: 8,
            provider: FontProviderStorage::Shared(Rc::new(provider)),
        }
    }
}

#[mirui::native]
impl Font {
    /// Builds a font backed by a shared runtime [`FontProvider`].
    #[native(skip)]
    pub fn from_provider(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        provider: Rc<dyn FontProvider>,
    ) -> Self {
        Self {
            family: family.into(),
            size: size.max(1),
            provider: FontProviderStorage::Shared(provider),
        }
    }

    /// Builds a zero-allocation font backed by a `'static` [`FontProvider`].
    #[native(skip)]
    pub const fn from_static_provider(
        family: &'static str,
        size: u16,
        provider: &'static dyn FontProvider,
    ) -> Self {
        Self {
            family: Cow::Borrowed(family),
            size: if size == 0 { 1 } else { size },
            provider: FontProviderStorage::Static(provider),
        }
    }

    /// Builds a zero-allocation font backed by a Flash-resident [`StaticBitmapFont`].
    #[native(skip)]
    pub const fn from_static_bitmap(font: &'static StaticBitmapFont) -> Self {
        Self {
            family: Cow::Borrowed(font.family()),
            size: font.design_ppem(),
            provider: FontProviderStorage::Static(font),
        }
    }

    /// Returns the underlying [`FontProvider`] backing this font handle.
    #[native(skip)]
    pub fn provider(&self) -> &dyn FontProvider {
        self.provider.provider()
    }

    /// Stable storage pointer identity for cache keys and invalidation checks.
    pub(crate) fn storage_identity(&self) -> usize {
        self.provider.storage_identity()
    }

    /// Derives a handle to the same underlying font face at a new logical pixel
    /// size in `O(1)` without re-parsing or duplicating glyph storage.
    ///
    /// Returns `None` if `size == 0`.
    pub fn with_size(&self, size: u16) -> Option<Self> {
        if size == 0 {
            return None;
        }
        Some(Self {
            family: self.family.clone(),
            size,
            provider: self.provider.clone(),
        })
    }

    pub fn face_id(&self) -> FontFaceId {
        self.provider().face_id()
    }

    pub fn revision(&self) -> u64 {
        self.provider().revision()
    }

    #[cfg(any(
        feature = "sdl-gpu",
        all(feature = "web-canvas", target_arch = "wasm32")
    ))]
    pub(crate) fn raster_run_key(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        color: &crate::types::Color,
        scale: Fixed,
    ) -> RasterRunKey {
        RasterRunKey::new(self, glyphs, color, scale)
    }

    #[cfg(any(
        feature = "sdl-gpu",
        all(feature = "web-canvas", target_arch = "wasm32")
    ))]
    pub(crate) fn raster_run_bounds(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        output_ppem: u16,
        scale: Fixed,
    ) -> Option<RasterRunBounds> {
        RasterRunBounds::new(self, glyphs, output_ppem, scale)
    }

    pub fn map_char(&self, ch: char) -> Option<GlyphId> {
        self.provider().map_char(ch)
    }

    pub fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed> {
        self.provider().glyph_advance(glyph, ppem)
    }

    #[native(skip)]
    pub fn raster(&self, glyph: GlyphId, ppem: u16) -> Option<RasterGlyph<'_>> {
        self.provider().raster(glyph, ppem, ppem)
    }

    /// Scoped raster access that works uniformly across both static and
    /// dynamically cached [`FontProvider`] implementations.
    #[native(skip)]
    pub fn with_raster<R>(
        &self,
        glyph: GlyphId,
        ppem: u16,
        visit: impl FnOnce(RasterGlyph<'_>) -> R,
    ) -> Option<R> {
        self.with_raster_for_output(glyph, ppem, ppem, visit)
    }

    pub(crate) fn with_raster_for_output<R>(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
        visit: impl FnOnce(RasterGlyph<'_>) -> R,
    ) -> Option<R> {
        let mut visit = Some(visit);
        let mut out = None;
        let called = self
            .provider()
            .with_raster(glyph, layout_ppem, output_ppem, &mut |raster| {
                if let Some(f) = visit.take() {
                    out = Some(f(raster));
                }
            });
        if called { out } else { None }
    }

    #[native(skip)]
    pub fn glyph(&self, ch: char, requested_size: u16) -> Option<Glyph<'_>> {
        let glyph = self
            .provider()
            .map_char(ch)
            .or_else(|| self.provider().notdef_glyph())?;
        self.glyph_by_id(glyph, requested_size)
    }

    #[native(skip)]
    pub fn glyph_by_id(&self, glyph: GlyphId, requested_size: u16) -> Option<Glyph<'_>> {
        let advance = self.provider().glyph_advance(glyph, requested_size)?;
        let raster = self
            .provider()
            .raster(glyph, requested_size, requested_size)?;
        let region = raster
            .region
            .unwrap_or_else(|| ::mirx::image::Region::new(0, 0, 0, 0).expect("empty glyph region"));
        Some(Glyph {
            advance,
            kind: GlyphKind::Raster {
                samples: raster.surface.samples,
                stride: raster.surface.stride,
                region,
                representation: raster.representation,
                bearing_x: raster.offset_x,
                bearing_y: raster.offset_y,
            },
        })
    }

    pub(crate) fn with_glyph_by_id_for_output<R>(
        &self,
        glyph: GlyphId,
        requested_size: u16,
        output_ppem: u16,
        visit: impl FnOnce(Glyph<'_>) -> R,
    ) -> Option<R> {
        let advance = self.provider().glyph_advance(glyph, requested_size)?;
        self.with_raster_for_output(glyph, requested_size, output_ppem, |raster| {
            let region = raster.region.unwrap_or_else(|| {
                ::mirx::image::Region::new(0, 0, 0, 0).expect("empty glyph region")
            });
            visit(Glyph {
                advance,
                kind: GlyphKind::Raster {
                    samples: raster.surface.samples,
                    stride: raster.surface.stride,
                    region,
                    representation: raster.representation,
                    bearing_x: raster.offset_x,
                    bearing_y: raster.offset_y,
                },
            })
        })
    }

    pub(crate) fn glyph_run_ink_bounds(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        pos: Point,
        transform: Transform,
        output_ppem: u16,
    ) -> Option<Rect> {
        let mut bounds = self.glyph_run_local_bounds(glyphs, output_ppem)?;
        bounds.x += pos.x;
        bounds.y += pos.y;
        Some(transform.apply_rect_bbox(bounds))
    }

    fn glyph_run_local_bounds(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        output_ppem: u16,
    ) -> Option<Rect> {
        let first = glyphs.first()?;
        let requested_size = self.size.max(1);
        let metrics = self.metrics(requested_size);
        let mut bounds: Option<Rect> = None;
        for positioned in glyphs {
            let dx = positioned
                .origin
                .x
                .checked_sub(first.origin.x)?
                .checked_add(positioned.offset.x)?;
            let dy = positioned
                .origin
                .y
                .checked_sub(first.origin.y)?
                .checked_add(positioned.offset.y)?;
            let dx = crate::types::fixed::from_textflow(dx);
            let dy = crate::types::fixed::from_textflow(dy);
            let raster_rect = self.with_glyph_by_id_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |glyph| match glyph.kind {
                    GlyphKind::Raster {
                        region,
                        representation,
                        bearing_x,
                        bearing_y,
                        ..
                    } => {
                        if region.width() == 0 || region.height() == 0 {
                            return None;
                        }
                        let glyph_scale = Fixed::from_int(i32::from(requested_size))
                            / Fixed::from_int(i32::from(representation.design_ppem().max(1)));
                        Some(Rect {
                            x: dx + bearing_x,
                            y: metrics.ascender + dy - bearing_y,
                            w: Fixed::from_int(i32::try_from(region.width()).ok()?) * glyph_scale,
                            h: Fixed::from_int(i32::try_from(region.height()).ok()?) * glyph_scale,
                        })
                    }
                },
            );
            let rect = if let Some(maybe_rect) = raster_rect {
                let Some(rect) = maybe_rect else {
                    continue;
                };
                rect
            } else if let Some(local) = self
                .provider()
                .glyph_ink_bounds(positioned.glyph_id(), requested_size)
                .filter(|r| r.w > Fixed::ZERO && r.h > Fixed::ZERO)
            {
                Rect {
                    x: dx + local.x,
                    y: dy + local.y,
                    w: local.w,
                    h: local.h,
                }
            } else {
                continue;
            };
            bounds = Some(match bounds {
                Some(current) => current.union(&rect),
                None => rect,
            });
        }
        bounds
    }

    /// Cheap metrics — no glyph touch.
    pub fn metrics(&self, requested_size: u16) -> FontMetrics {
        self.provider().metrics(requested_size)
    }

    pub(crate) fn line_origin_for_baseline(&self, baseline: Point) -> Point {
        self.line_origin_at(baseline, self.size)
    }

    fn line_origin_at(&self, baseline: Point, ppem: u16) -> Point {
        Point {
            x: baseline.x,
            y: baseline.y - self.metrics(ppem).ascender,
        }
    }

    pub fn covers(&self, cluster: &str) -> bool {
        self.provider().covers(cluster)
    }

    /// Borrow the UTF-8 grapheme text backing `glyph` when the provider is symbolic.
    #[native(skip)]
    pub fn with_glyph_text<R>(&self, glyph: GlyphId, visit: impl FnOnce(&str) -> R) -> Option<R> {
        let mut visit = Some(visit);
        let mut out = None;
        let called = self.provider().with_glyph_text(glyph, &mut |text| {
            if let Some(f) = visit.take() {
                out = Some(f(text));
            }
        });
        if called { out } else { None }
    }

    /// Local ink bounds of `glyph` at `ppem` for providers without pixel rasters.
    #[native(skip)]
    pub fn glyph_ink_bounds(&self, glyph: GlyphId, ppem: u16) -> Option<Rect> {
        self.provider().glyph_ink_bounds(glyph, ppem)
    }

    /// Notify the backing [`FontProvider`] of a new frame boundary.
    #[native(skip)]
    pub(crate) fn on_frame_start(&self) {
        self.provider().on_frame_start();
    }

    #[native(skip)]
    pub fn shape_into(
        &self,
        ppem: u16,
        request: &textflow::shaping::ShapeRequest<'_>,
        output: &mut [textflow::shaping::ShapedGlyph],
    ) -> Result<usize, textflow::shaping::ShapeError> {
        if let Some(result) = self.provider().custom_shape_into(ppem, request, output) {
            return result;
        }
        let source = FontGlyphSource::new(self, ppem, crate::ui::widgets::ShapingPolicy::Auto);
        textflow::shaping::Typeface::shape_into(
            &textflow::shaping::SimpleTypeface::new(&source),
            request,
            output,
        )
    }

    pub fn supports_complex_shaping(&self) -> bool {
        self.provider().supports_complex_shaping()
    }
}

pub(crate) struct FontGlyphSource<'a> {
    font: &'a Font,
    ppem: u16,
    allow_kerning: bool,
}

impl<'a> FontGlyphSource<'a> {
    pub(crate) const fn new(
        font: &'a Font,
        ppem: u16,
        shaping: crate::ui::widgets::ShapingPolicy,
    ) -> Self {
        Self {
            font,
            ppem,
            allow_kerning: !matches!(shaping, crate::ui::widgets::ShapingPolicy::Simple),
        }
    }
}

impl textflow::shaping::GlyphSource for FontGlyphSource<'_> {
    fn id(&self) -> FontFaceId {
        self.font.face_id()
    }

    fn metrics(
        &self,
    ) -> Result<textflow::shaping::FontMetrics, textflow::shaping::FontAccessError> {
        let metrics = self.font.metrics(self.ppem);
        Ok(textflow::shaping::FontMetrics {
            units_per_em: self.ppem.max(1),
            ascender: to_textflow(metrics.ascender),
            descender: to_textflow(metrics.descender),
            line_gap: to_textflow(metrics.line_height - metrics.ascender + metrics.descender),
        })
    }

    fn glyph_for(
        &self,
        character: char,
    ) -> Result<Option<GlyphId>, textflow::shaping::FontAccessError> {
        Ok(self.font.map_char(character))
    }

    fn glyph_advance(
        &self,
        glyph: GlyphId,
    ) -> Result<textflow::shaping::FlowPoint, textflow::shaping::FontAccessError> {
        let advance = self
            .font
            .glyph_advance(glyph, self.ppem)
            .ok_or(textflow::shaping::FontAccessError::Malformed)?;
        Ok(textflow::shaping::FlowPoint {
            x: to_textflow(advance),
            y: 0,
        })
    }

    fn notdef_glyph(&self) -> Result<Option<GlyphId>, textflow::shaping::FontAccessError> {
        Ok(self.font.provider().notdef_glyph())
    }

    fn has_kerning(&self) -> bool {
        self.allow_kerning && self.font.provider().has_kerning()
    }

    fn kerning(
        &self,
        left: GlyphId,
        right: GlyphId,
    ) -> Result<i32, textflow::shaping::FontAccessError> {
        if !self.has_kerning() {
            return Ok(0);
        }
        Ok(to_textflow(
            self.font.provider().pair_kerning(left, right, self.ppem),
        ))
    }
}

pub struct FontTypeface<'a> {
    font: &'a Font,
    ppem: u16,
    language: Option<&'a str>,
    shaping: crate::ui::widgets::ShapingPolicy,
}

impl<'a> FontTypeface<'a> {
    pub const fn new(font: &'a Font, ppem: u16) -> Self {
        Self {
            font,
            ppem,
            language: None,
            shaping: crate::ui::widgets::ShapingPolicy::Auto,
        }
    }

    pub const fn with_language(mut self, language: Option<&'a str>) -> Self {
        self.language = language;
        self
    }

    pub const fn with_shaping(mut self, shaping: crate::ui::widgets::ShapingPolicy) -> Self {
        self.shaping = shaping;
        self
    }
}

impl textflow::shaping::Typeface for FontTypeface<'_> {
    fn id(&self) -> FontFaceId {
        self.font.face_id()
    }

    fn metrics(
        &self,
    ) -> Result<textflow::shaping::FontMetrics, textflow::shaping::FontAccessError> {
        textflow::shaping::GlyphSource::metrics(&FontGlyphSource::new(
            self.font,
            self.ppem,
            self.shaping,
        ))
    }

    fn covers(&self, cluster: &str) -> Result<bool, textflow::shaping::FontAccessError> {
        if self.shaping == crate::ui::widgets::ShapingPolicy::Required
            && !self.font.supports_complex_shaping()
        {
            return Ok(false);
        }
        Ok(self.font.covers(cluster))
    }

    fn supports_complex_shaping(&self) -> bool {
        self.shaping != crate::ui::widgets::ShapingPolicy::Simple
            && self.font.supports_complex_shaping()
    }

    fn has_kerning(&self) -> bool {
        match self.shaping {
            crate::ui::widgets::ShapingPolicy::Simple => false,
            _ if self.supports_complex_shaping() => true,
            _ => self.font.provider().has_kerning(),
        }
    }

    fn shape_into(
        &self,
        request: &textflow::shaping::ShapeRequest<'_>,
        output: &mut [textflow::shaping::ShapedGlyph],
    ) -> Result<usize, textflow::shaping::ShapeError> {
        let mut adjusted = textflow::shaping::ShapeRequest::new(
            request.text,
            request.range.clone(),
            request.direction,
            request.script,
        )
        .with_features(request.features)
        .with_line_edges(request.line_edges);
        if let Some(language) = self.language.or(request.language) {
            adjusted = adjusted.with_language(language);
        }
        match self.shaping {
            crate::ui::widgets::ShapingPolicy::Auto => {
                self.font.shape_into(self.ppem, &adjusted, output)
            }
            crate::ui::widgets::ShapingPolicy::Required => {
                if !self.font.supports_complex_shaping() {
                    return Err(textflow::shaping::ShapeError::ShapingUnavailable);
                }
                self.font.shape_into(self.ppem, &adjusted, output)
            }
            crate::ui::widgets::ShapingPolicy::Simple => textflow::shaping::Typeface::shape_into(
                &textflow::shaping::SimpleTypeface::new(&FontGlyphSource::new(
                    self.font,
                    self.ppem,
                    crate::ui::widgets::ShapingPolicy::Simple,
                )),
                &adjusted,
                output,
            ),
        }
    }
}

impl crate::core::cache::HasSize for FontMetrics {
    fn cache_size(&self) -> usize {
        core::mem::size_of::<Self>()
    }
}

impl HasProbe for Font {
    type Meta = FontMetrics;

    fn extract_meta(&self) -> Self::Meta {
        self.metrics(self.size)
    }
}

impl crate::core::cache::HasSize for Font {
    // Static flash-backed providers report 0 heap bytes; owned runtime
    // providers report their owned byte storage so byte-budgeted caches
    // account for dynamic fonts accurately.
    fn cache_size(&self) -> usize {
        core::mem::size_of::<Self>() + self.provider().memory_bytes()
    }
}

/// Identifier for a font slot, parallel to `ColorToken`. Widget styles
/// reference a token rather than a concrete `Font` so the theme can
/// swap fonts without touching widgets.
#[mirui::native]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FontToken {
    Default,
    Heading,
    Mono,
    Custom(Cow<'static, str>),
}

#[mirui::native(opaque)]
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FontStack {
    primary: FontToken,
    fallbacks: Option<Box<Cow<'static, [FontToken]>>>,
}

#[mirui::native]
impl FontStack {
    pub const fn new(primary: FontToken) -> Self {
        Self {
            primary,
            fallbacks: None,
        }
    }

    pub fn with_fallbacks(mut self, fallbacks: impl Into<Cow<'static, [FontToken]>>) -> Self {
        let fallbacks = fallbacks.into();
        self.fallbacks = if fallbacks.is_empty() {
            None
        } else {
            Some(Box::new(fallbacks))
        };
        self
    }

    pub const fn primary(&self) -> &FontToken {
        &self.primary
    }

    #[native(skip)]
    pub fn fallbacks(&self) -> &[FontToken] {
        self.fallbacks
            .as_deref()
            .map_or(&[], |fallbacks| fallbacks.as_ref())
    }

    #[native(skip)]
    pub fn iter(&self) -> impl Iterator<Item = &FontToken> {
        core::iter::once(&self.primary).chain(self.fallbacks().iter())
    }
}

#[mirui::native]
impl Default for FontStack {
    fn default() -> Self {
        Self::new(FontToken::Default)
    }
}

impl From<mirui_schema::font::BuiltinFontToken> for FontToken {
    fn from(token: mirui_schema::font::BuiltinFontToken) -> Self {
        use mirui_schema::font::BuiltinFontToken as Wire;
        match token {
            Wire::Default => Self::Default,
            Wire::Heading => Self::Heading,
            Wire::Mono => Self::Mono,
        }
    }
}

/// Fails with `()` for [`FontToken::Custom`].
impl TryFrom<&FontToken> for mirui_schema::font::BuiltinFontToken {
    type Error = ();

    fn try_from(token: &FontToken) -> Result<Self, ()> {
        match token {
            FontToken::Default => Ok(Self::Default),
            FontToken::Heading => Ok(Self::Heading),
            FontToken::Mono => Ok(Self::Mono),
            FontToken::Custom(_) => Err(()),
        }
    }
}

#[mirui::native]
impl FontToken {
    /// Build a custom font token from a static key without allocating.
    pub const fn custom(name: &'static str) -> Self {
        Self::Custom(Cow::Borrowed(name))
    }
}

#[mirui::native(name = "From_FontToken_for_FontStack")]
impl From<FontToken> for FontStack {
    fn from(primary: FontToken) -> Self {
        Self::new(primary)
    }
}

#[mirui::native(name = "FontToken_extra")]
impl FontToken {
    /// The face that backs every text stack: when a [`FontManager`] has a
    /// font registered under this token, each resolved stack draws glyphs
    /// its own faces lack from it. A Latin UI face can lean on a CJK face
    /// this way without every style listing the fallback.
    pub const FALLBACK: FontToken = FontToken::Custom(Cow::Borrowed("\0mirui-font-fallback"));

    /// Build a custom font token from a runtime string or static key.
    pub fn dynamic(name: impl Into<Cow<'static, str>>) -> Self {
        Self::Custom(name.into())
    }

    pub fn cache_key(&self) -> &str {
        match self {
            FontToken::Default => "\0mirui-font-default",
            FontToken::Heading => "\0mirui-font-heading",
            FontToken::Mono => "\0mirui-font-mono",
            FontToken::Custom(value) => value.as_ref(),
        }
    }
}

impl From<FontToken> for Cow<'static, str> {
    fn from(token: FontToken) -> Self {
        match token {
            FontToken::Default => Cow::Borrowed("\0mirui-font-default"),
            FontToken::Heading => Cow::Borrowed("\0mirui-font-heading"),
            FontToken::Mono => Cow::Borrowed("\0mirui-font-mono"),
            FontToken::Custom(value) => value,
        }
    }
}

impl From<&FontToken> for Cow<'static, str> {
    fn from(token: &FontToken) -> Self {
        match token {
            FontToken::Default => Cow::Borrowed("\0mirui-font-default"),
            FontToken::Heading => Cow::Borrowed("\0mirui-font-heading"),
            FontToken::Mono => Cow::Borrowed("\0mirui-font-mono"),
            FontToken::Custom(value) => value.clone(),
        }
    }
}

/// World resource mapping a [`FontToken`] cache key to a [`Font`].
///
/// The manager's fallback is [`Font::default`], so any unregistered
/// token resolves to the embedded MIRX font — widgets never see a missing
/// font.
pub type FontManager = ResourceManager<Font>;

/// Native API description for [`FontManager`] (`ResourceManager<Font>`) as a
/// read-only borrowed World resource.
#[doc(hidden)]
#[mirui::native(opaque(ty_only), name = "FontManager", path = "render::font")]
pub struct FontManagerMirror(());

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_resource_FontManagerMirror(());

impl __native_resource_FontManagerMirror {
    fn get<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 0, out => 1);
        crate::api::__private::get_borrowed_resource::<A, FontManager>(cx, out)
    }

    fn try_get<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 0, out => 2);
        crate::api::__private::try_get_borrowed_resource::<A, FontManager>(cx, out)
    }
}

impl crate::api::NativeFragment for __native_resource_FontManagerMirror {
    type Desc = crate::api::ResourceDesc;
    const DESC: crate::api::ResourceDesc = crate::api::ResourceDesc {
        ty: <FontManagerMirror as crate::api::ApiType>::TY,
        writable: false,
        notify: false,
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_resource_FontManagerMirror
{
    const THUNKS: &'static [crate::api::Thunk<A>] =
        &[Self::get::<A> as crate::api::Thunk<A>, Self::try_get::<A>];
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_FontManagerMirror(());

impl __native_impl_FontManagerMirror {
    fn resolve<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(
            A,
            args => 2,
            out => <crate::core::cache::Handle<Font> as ApiType>::SLOTS,
        );
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.resolve(&token),
        );
        A::recycle_str(cx, token);
        res?.write::<A>(cx, out)
    }

    fn resident<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(
            A,
            args => 2,
            out => <Option<crate::core::cache::Handle<Font>> as ApiType>::SLOTS,
        );
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.resident(&token),
        );
        A::recycle_str(cx, token);
        res?.write::<A>(cx, out)
    }

    fn prefetch<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 2, out => 0);
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.prefetch(&token),
        );
        A::recycle_str(cx, token);
        res
    }

    fn is_failed<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::ApiValue;
        crate::api::__check_slots!(A, args => 2, out => 1);
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.is_failed(&token),
        );
        A::recycle_str(cx, token);
        res?.write::<A>(cx, out)
    }

    fn clear_failed<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 2, out => 0);
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.clear_failed(&token),
        );
        A::recycle_str(cx, token);
        res
    }

    fn clear_all_failed<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 1, out => 0);
        crate::api::__private::with_borrowed_resource::<A, FontManager, _>(cx, args[0], |manager| {
            manager.clear_all_failed();
        })
    }

    fn add_static<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(A, args => 2 + <Font as ApiType>::SLOTS, out => 0);
        let token = <Cow<'static, str> as ApiValue>::read::<A>(cx, &args[1..2], 1)?;
        let font = <Font as ApiValue>::read::<A>(cx, &args[2..2 + <Font as ApiType>::SLOTS], 2)?;
        crate::api::__private::with_borrowed_resource::<A, FontManager, _>(cx, args[0], |manager| {
            manager.add_static(token, font);
        })
    }

    fn add_resident<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(A, args => 2 + <Font as ApiType>::SLOTS, out => 0);
        let token = <Cow<'static, str> as ApiValue>::read::<A>(cx, &args[1..2], 1)?;
        let font = <Font as ApiValue>::read::<A>(cx, &args[2..2 + <Font as ApiType>::SLOTS], 2)?;
        crate::api::__private::with_borrowed_resource::<A, FontManager, _>(cx, args[0], |manager| {
            manager.add_resident(token, font);
        })
    }

    fn set_fallback<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(A, args => 1 + <Font as ApiType>::SLOTS, out => 0);
        let font = <Font as ApiValue>::read::<A>(cx, &args[1..1 + <Font as ApiType>::SLOTS], 1)?;
        crate::api::__private::with_borrowed_resource::<A, FontManager, _>(cx, args[0], |manager| {
            manager.set_fallback(font);
        })
    }

    fn remove_token<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 2, out => 0);
        let token = A::lend_str(cx, args[1])?;
        let res = crate::api::__private::with_borrowed_resource::<A, FontManager, _>(
            cx,
            args[0],
            |manager| manager.remove_token(&token),
        );
        A::recycle_str(cx, token);
        res
    }
}

impl crate::api::NativeFragment for __native_impl_FontManagerMirror {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <FontManagerMirror as crate::api::ApiType>::TY,
        trait_name: None,
        consts: &[],
        fns: &[
            crate::api::FnDesc {
                name: "resolve",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: <crate::core::cache::Handle<Font> as crate::api::ApiType>::TY,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "resident",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: <Option<crate::core::cache::Handle<Font>> as crate::api::ApiType>::TY,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "prefetch",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "is_failed",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: crate::api::TyRef::Bool,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "clear_failed",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "clear_all_failed",
                receiver: crate::api::Receiver::Ref,
                params: &[],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "add_static",
                receiver: crate::api::Receiver::Ref,
                params: &[
                    crate::api::ParamDesc {
                        name: "token",
                        ty: crate::api::TyRef::Into(&crate::api::TyRef::String),
                    },
                    crate::api::ParamDesc {
                        name: "value",
                        ty: <Font as crate::api::ApiType>::TY,
                    },
                ],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "add_resident",
                receiver: crate::api::Receiver::Ref,
                params: &[
                    crate::api::ParamDesc {
                        name: "token",
                        ty: crate::api::TyRef::Into(&crate::api::TyRef::String),
                    },
                    crate::api::ParamDesc {
                        name: "value",
                        ty: <Font as crate::api::ApiType>::TY,
                    },
                ],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "set_fallback",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "value",
                    ty: <Font as crate::api::ApiType>::TY,
                }],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
            crate::api::FnDesc {
                name: "remove_token",
                receiver: crate::api::Receiver::Ref,
                params: &[crate::api::ParamDesc {
                    name: "token",
                    ty: crate::api::TyRef::Str,
                }],
                ret: crate::api::TyRef::Unit,
                caps: crate::api::Caps::READ_WORLD,
                is_const: false,
                erased: &[],
            },
        ],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_impl_FontManagerMirror
{
    const THUNKS: &'static [crate::api::Thunk<A>] = &[
        Self::resolve::<A> as crate::api::Thunk<A>,
        Self::resident::<A>,
        Self::prefetch::<A>,
        Self::is_failed::<A>,
        Self::clear_failed::<A>,
        Self::clear_all_failed::<A>,
        Self::add_static::<A>,
        Self::add_resident::<A>,
        Self::set_fallback::<A>,
        Self::remove_token::<A>,
    ];
}

/// Native description for `Handle<Font>::get` and `AsRef<Font>::as_ref`.
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_Handle_Font_get(());

impl __native_impl_Handle_Font_get {
    fn get<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};
        crate::api::__check_slots!(A, args => 1, out => <Font as ApiType>::SLOTS);
        let font = A::with_receiver::<crate::core::cache::Handle<Font>, _>(cx, args[0], |h| {
            h.get().clone()
        })?;
        font.write::<A>(cx, out)
    }
}

impl crate::api::NativeFragment for __native_impl_Handle_Font_get {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <crate::core::cache::Handle<Font> as crate::api::ApiType>::TY,
        trait_name: None,
        consts: &[],
        fns: &[crate::api::FnDesc {
            name: "get",
            receiver: crate::api::Receiver::Ref,
            params: &[],
            ret: <Font as crate::api::ApiType>::TY,
            caps: crate::api::Caps::PURE,
            is_const: false,
            erased: &[],
        }],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_impl_Handle_Font_get
{
    const THUNKS: &'static [crate::api::Thunk<A>] = &[Self::get::<A> as crate::api::Thunk<A>];
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_AsRef_for_Handle_Font(());

impl crate::api::NativeFragment for __native_impl_AsRef_for_Handle_Font {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <crate::core::cache::Handle<Font> as crate::api::ApiType>::TY,
        trait_name: Some("AsRef"),
        consts: &[],
        fns: &[crate::api::FnDesc {
            name: "as_ref",
            receiver: crate::api::Receiver::Ref,
            params: &[],
            ret: <Font as crate::api::ApiType>::TY,
            caps: crate::api::Caps::PURE,
            is_const: false,
            erased: &[],
        }],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_impl_AsRef_for_Handle_Font
{
    const THUNKS: &'static [crate::api::Thunk<A>] =
        &[__native_impl_Handle_Font_get::get::<A> as crate::api::Thunk<A>];
}

/// Build the default font manager: an unbounded-budget
/// [`ResourceManager`] whose fallback is the embedded 8 px MIRX font.
pub(crate) fn default_font_manager() -> FontManager {
    ResourceManager::new(crate::core::cache::MaxSize::Unbound, Font::default())
}

/// Resolve `token` against the World's [`FontManager`], returning `None` when no manager is installed. The value handle retains the font without borrowing the manager during rendering.
pub(crate) fn resolve_or_default(
    world: &World,
    token: &FontToken,
) -> Option<crate::core::cache::Handle<Font>> {
    world
        .resource::<FontManager>()
        .map(|m| m.resolve(token.cache_key()))
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/mod.rs"]
mod tests;
