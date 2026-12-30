//! One-face MIRX font provider with shared placement and representation-specific geometry.

use crate::core::resource::SharedBytes;
use crate::render::texture::AlignedBytes;
use alloc::{borrow::Cow, rc::Rc, vec::Vec};
use core::cell::Cell;

use super::{
    Font, FontFaceId, FontMetrics, FontProvider, FontSurfaceId, GlyphId, GlyphSurface, RasterGlyph,
};
use mirx::{
    font::{
        FontError, FontGlyphs, FontRepresentationFallback, FontRepresentationRequest, FontView,
    },
    image::{CoverageBudget, SurfaceRequirements, SurfaceView, UnitGroup},
    reader::{PayloadLimits, ReadError, SingleChunkError},
};

fn scale(value: mirx::types::Fixed, numerator: u16, denominator: u16) -> crate::types::Fixed {
    crate::types::fixed::checked_scale_mirx(value, numerator, denominator).unwrap_or(
        if value.is_negative() {
            crate::types::Fixed::MIN
        } else {
            crate::types::Fixed::MAX
        },
    )
}

#[mirui::native(opaque)]
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MirxFontError {
    Container(ReadError),
    MissingFace,
    MultipleFaces,
    InvalidSize,
    InvalidFace(FontError),
    EncodedStorage,
    SurfaceSlotsTooSmall {
        needed: usize,
        available: usize,
    },
    SurfaceOutputTooSmall {
        surface: usize,
        needed: usize,
        available: usize,
    },
    SurfaceSizeOverflow {
        surface: usize,
    },
    SurfaceWorkspace {
        surface: usize,
        error: mirx::image::BufferRequirementError,
    },
    EncodedSurface {
        surface: usize,
        error: mirx::font::EncodedGlyphError,
    },
}

impl core::fmt::Display for MirxFontError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Container(err) => write!(f, "mirx font container error: {err}"),
            Self::MissingFace => f.write_str("mirx file has no FONT chunk"),
            Self::MultipleFaces => f.write_str("mirx file contains multiple FONT chunks"),
            Self::InvalidSize => f.write_str("font size must be nonzero"),
            Self::InvalidFace(err) => write!(f, "invalid MIRX font face: {err}"),
            Self::EncodedStorage => {
                f.write_str("encoded MIRX font glyphs require caller storage or owned decoding")
            }
            Self::SurfaceSlotsTooSmall { needed, available } => write!(
                f,
                "font surface slot slice too small: needed {needed}, available {available}"
            ),
            Self::SurfaceOutputTooSmall {
                surface,
                needed,
                available,
            } => write!(
                f,
                "font surface {surface} output buffer too small: needed {needed} bytes, available {available}"
            ),
            Self::SurfaceSizeOverflow { surface } => {
                write!(f, "font surface {surface} buffer allocation overflowed")
            }
            Self::SurfaceWorkspace { surface, error } => {
                write!(f, "font surface {surface} workspace invalid: {error}")
            }
            Self::EncodedSurface { surface, error } => {
                write!(f, "font surface {surface} decode failed: {error}")
            }
        }
    }
}

impl core::error::Error for MirxFontError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Container(err) => Some(err),
            Self::InvalidFace(err) => Some(err),
            Self::SurfaceWorkspace { error, .. } => Some(error),
            Self::EncodedSurface { error, .. } => Some(error),
            Self::MissingFace
            | Self::MultipleFaces
            | Self::InvalidSize
            | Self::EncodedStorage
            | Self::SurfaceSlotsTooSmall { .. }
            | Self::SurfaceOutputTooSmall { .. }
            | Self::SurfaceSizeOverflow { .. } => None,
        }
    }
}

fn open_font_chunk<'a>(
    bytes: &'a [u8],
    limits: &PayloadLimits,
) -> Result<(mirx::ChunkRef<'a>, FontView<'a>), MirxFontError> {
    let options = mirx::reader::ReadOptions::new().with_payload_limits(limits);
    let reader = mirx::Reader::open_for::<FontView<'_>>(bytes, &options)
        .map_err(MirxFontError::Container)?;
    let chunk = reader
        .single_chunk(mirx::ChunkType::FONT)
        .map_err(|err| match err {
            SingleChunkError::Missing { .. } => MirxFontError::MissingFace,
            SingleChunkError::Duplicate { .. } => MirxFontError::MultipleFaces,
        })?;
    let face = chunk
        .font(limits)
        .map_err(MirxFontError::InvalidFace)?
        .ok_or(MirxFontError::MissingFace)?;
    if !chunk.flags().is_critical() {
        face.preflight(limits).map_err(MirxFontError::InvalidFace)?;
    }
    Ok((chunk, face))
}

/// Caller-owned persistent and temporary storage for encoded FONT surfaces.
///
/// `surfaces` and `output` remain borrowed by the resulting provider. `groups`
/// and `workspace` are temporary construction scratch and may be reused after
/// the constructor returns.
pub struct MirxFontStorage<'scratch> {
    surfaces: &'static mut [Option<SurfaceView<'static>>],
    output: &'static mut [u8],
    groups: &'scratch mut [Option<UnitGroup<'static>>],
    workspace: &'scratch mut [u8],
    requirements: SurfaceRequirements,
}

impl<'scratch> MirxFontStorage<'scratch> {
    pub fn new(
        surfaces: &'static mut [Option<SurfaceView<'static>>],
        output: &'static mut [u8],
        groups: &'scratch mut [Option<UnitGroup<'static>>],
        workspace: &'scratch mut [u8],
    ) -> Self {
        Self {
            surfaces,
            output,
            groups,
            workspace,
            requirements: SurfaceRequirements::new(),
        }
    }

    pub const fn with_requirements(mut self, requirements: SurfaceRequirements) -> Self {
        self.requirements = requirements;
        self
    }
}

#[mirui::native(opaque)]
#[derive(Clone, Debug)]
pub struct MirxFontProvider {
    id: FontFaceId,
    face: FontView<'static>,
    decoded: &'static [Option<SurfaceView<'static>>],
    selected: Cell<Option<(u16, RasterStrike<'static>)>>,
    has_kern: bool,
}

#[mirui::native]
impl MirxFontProvider {
    /// Opens exactly one raw FONT face from a complete static MIRX file.
    pub fn from_mirx(bytes: &'static [u8], limits: &PayloadLimits) -> Result<Self, MirxFontError> {
        let (_, face) = open_font_chunk(bytes, limits)?;
        Self::from_raw_view(face, face_id(bytes))
    }

    /// Opens one standalone raw FONT payload whose backing storage is static.
    pub fn from_payload(
        payload: &'static [u8],
        limits: &PayloadLimits,
    ) -> Result<Self, MirxFontError> {
        let face = FontView::open(payload, limits).map_err(MirxFontError::InvalidFace)?;
        face.preflight(limits).map_err(MirxFontError::InvalidFace)?;
        Self::from_raw_view(face, face_id(payload))
    }

    /// Opens exactly one FONT face and reconstructs encoded surfaces into
    /// caller-owned persistent storage before returning the provider.
    #[native(skip)]
    pub fn from_mirx_with_storage(
        bytes: &'static [u8],
        limits: &PayloadLimits,
        storage: MirxFontStorage<'_>,
    ) -> Result<Self, MirxFontError> {
        let (_, face) = open_font_chunk(bytes, limits)?;
        Self::from_view_with_storage(face, face_id(bytes), limits, storage)
    }

    /// Opens one standalone FONT payload and reconstructs encoded surfaces into
    /// caller-owned persistent storage before returning the provider.
    #[native(skip)]
    pub fn from_payload_with_storage(
        payload: &'static [u8],
        limits: &PayloadLimits,
        storage: MirxFontStorage<'_>,
    ) -> Result<Self, MirxFontError> {
        let face = FontView::open(payload, limits).map_err(MirxFontError::InvalidFace)?;
        face.preflight(limits).map_err(MirxFontError::InvalidFace)?;
        Self::from_view_with_storage(face, face_id(payload), limits, storage)
    }

    fn from_raw_view(face: FontView<'static>, id: FontFaceId) -> Result<Self, MirxFontError> {
        ensure_raw_glyphs(face)?;
        Ok(Self::from_view(face, id, &[]))
    }

    fn from_view_with_storage(
        face: FontView<'static>,
        id: FontFaceId,
        limits: &PayloadLimits,
        storage: MirxFontStorage<'_>,
    ) -> Result<Self, MirxFontError> {
        let MirxFontStorage {
            surfaces,
            output,
            groups,
            workspace,
            requirements,
        } = storage;
        if surfaces.len() < face.surface_count() {
            return Err(MirxFontError::SurfaceSlotsTooSmall {
                needed: face.surface_count(),
                available: surfaces.len(),
            });
        }

        // Admission and exact arena placement complete before any persistent
        // byte or view slot changes. The second pass replays immutable plans.
        let mut output_cursor = 0usize;
        let mut budget = CoverageBudget::new(limits.max_raster_work());
        for surface in 0..face.surface_count() {
            let Some(FontGlyphs::Encoded(encoded)) = Self::surface_storage(face, surface) else {
                continue;
            };
            let prepared = encoded
                .groups_into(groups, &mut budget)
                .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
            let plan = prepared
                .decode_surface_plan(requirements, limits)
                .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
            let needed = plan.memory_plan().buffer_requirements();
            let address = (output.as_ptr() as usize)
                .checked_add(output_cursor)
                .ok_or(MirxFontError::SurfaceSizeOverflow { surface })?;
            let alignment = needed.base_alignment();
            let alignment = usize::try_from(alignment.get()).expect("u32 fits usize");
            let padding = (alignment - address % alignment) % alignment;
            let span = padding
                .checked_add(needed.byte_len())
                .ok_or(MirxFontError::SurfaceSizeOverflow { surface })?;
            let available = output.len().saturating_sub(output_cursor);
            if span > available {
                return Err(MirxFontError::SurfaceOutputTooSmall {
                    surface,
                    needed: span,
                    available,
                });
            }
            needed
                .validate(&output[output_cursor + padding..])
                .expect("checked aligned surface range");
            plan.workspace_requirements()
                .validate(workspace)
                .map_err(|error| MirxFontError::SurfaceWorkspace { surface, error })?;
            output_cursor += span;
        }

        surfaces[..face.surface_count()].fill(None);
        let mut remaining = output;
        let mut budget = CoverageBudget::new(limits.max_raster_work());
        for (surface, slot) in surfaces.iter_mut().enumerate().take(face.surface_count()) {
            let Some(FontGlyphs::Encoded(encoded)) = Self::surface_storage(face, surface) else {
                continue;
            };
            let prepared = encoded
                .groups_into(groups, &mut budget)
                .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
            let plan = prepared
                .decode_surface_plan(requirements, limits)
                .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
            let needed = plan.memory_plan().buffer_requirements();
            let address = remaining.as_ptr() as usize;
            let alignment = needed.base_alignment();
            let alignment = usize::try_from(alignment.get()).expect("u32 fits usize");
            let padding = (alignment - address % alignment) % alignment;
            let span = padding
                .checked_add(needed.byte_len())
                .expect("surface span admitted in the first pass");
            let current = core::mem::take(&mut remaining);
            let (allocation, rest) = current.split_at_mut(span);
            remaining = rest;
            let decoded = plan
                .decode_into(&mut allocation[padding..], workspace)
                .expect("immutable font surface admitted in the first pass");
            *slot = Some(decoded);
        }
        Ok(Self::from_view(face, id, &surfaces[..face.surface_count()]))
    }

    fn surface_storage(face: FontView<'static>, surface: usize) -> Option<FontGlyphs<'static>> {
        let representation = (0..face.representations().len()).find(|index| {
            face.representation(*index)
                .is_some_and(|value| usize::from(value.record().surface_index()) == surface)
        })?;
        face.glyphs(representation)
    }

    fn from_view(
        face: FontView<'static>,
        id: FontFaceId,
        decoded: &'static [Option<SurfaceView<'static>>],
    ) -> Self {
        let has_kern = face
            .shaping_data()
            .is_some_and(|shaping| shaping.table(*b"kern").is_some());
        Self {
            id,
            face,
            decoded,
            selected: Cell::new(None),
            has_kern,
        }
    }

    #[native(skip)]
    pub const fn view(&self) -> FontView<'static> {
        self.face
    }

    fn selected(&self, size: u16) -> Option<RasterStrike<'static>> {
        if let Some((cached_size, selected)) = self.selected.get()
            && (cached_size == size || self.face.representations().len() == 1)
        {
            return Some(selected);
        }
        let selected = self
            .face
            .select(
                FontRepresentationRequest::new(size)
                    .with_fallback(FontRepresentationFallback::Nearest),
            )
            .ok()?;
        let selected =
            RasterStrike::bind(self.id, selected, DecodedSurfaces::Static(self.decoded))?;
        self.selected.set(Some((size, selected)));
        Some(selected)
    }
}

impl FontProvider for MirxFontProvider {
    fn face_id(&self) -> FontFaceId {
        self.id
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        face_map_char(self.face, ch)
    }

    fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<crate::types::Fixed> {
        face_glyph_advance(self.id, self.face, glyph, ppem)
    }

    fn pair_kerning(&self, left: GlyphId, right: GlyphId, ppem: u16) -> crate::types::Fixed {
        face_pair_kerning(self.id, self.face, left, right, ppem)
    }

    fn raster(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        self.selected(output_ppem)?
            .raster(self.face, glyph, layout_ppem)
    }

    fn visit_rasters(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        layout_ppem: u16,
        output_ppem: u16,
        visit: &mut dyn FnMut(usize, RasterGlyph<'_>) -> bool,
    ) {
        let Some(strike) = self.selected(output_ppem) else {
            return;
        };
        for (index, glyph) in glyphs.iter().enumerate() {
            if let Some(raster) = strike.raster(self.face, glyph.glyph_id(), layout_ppem)
                && !visit(index, raster)
            {
                break;
            }
        }
    }

    fn metrics(&self, requested_size: u16) -> FontMetrics {
        face_metrics(self.face, requested_size)
    }

    fn notdef_glyph(&self) -> Option<GlyphId> {
        Some(GlyphId::new(self.face.face().default_glyph().get()))
    }

    fn shaping_data(&self) -> Option<&[u8]> {
        self.face.shaping_data().map(|data| data.as_bytes())
    }

    fn supports_complex_shaping(&self) -> bool {
        cfg!(feature = "complex-scripts") && self.face.shaping_data().is_some()
    }

    fn has_kerning(&self) -> bool {
        self.has_kern
    }

    fn custom_shape_into(
        &self,
        ppem: u16,
        request: &textflow::shaping::ShapeRequest<'_>,
        output: &mut [textflow::shaping::ShapedGlyph],
    ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
        face_custom_shape_into(self.id, self.face, ppem, request, output)
    }
}

#[derive(Clone, Debug)]
struct DecodedFontSurface {
    bytes: Rc<AlignedBytes>,
    offset: usize,
    len: usize,
    width: u32,
    height: u32,
    stride: u32,
    sample_layout: mirx::image::SampleLayout,
    alignment: mirx::types::ByteAlignment,
}

impl DecodedFontSurface {
    fn glyph_surface(&self, id: FontSurfaceId) -> Option<GlyphSurface<'_>> {
        let slice = self
            .bytes
            .as_slice()
            .get(self.offset..self.offset + self.len)?;
        GlyphSurface::new(
            slice,
            self.width,
            self.height,
            self.stride,
            self.sample_layout,
            self.alignment,
            id,
        )
        .ok()
    }

    fn memory_bytes(&self) -> usize {
        self.bytes.capacity()
    }
}

fn surface_storage<'a>(face: FontView<'a>, surface: usize) -> Option<FontGlyphs<'a>> {
    let representation = (0..face.representations().len()).find(|index| {
        face.representation(*index)
            .is_some_and(|value| usize::from(value.record().surface_index()) == surface)
    })?;
    face.glyphs(representation)
}

fn decode_encoded_surfaces(
    face: FontView<'_>,
    limits: &PayloadLimits,
) -> Result<Vec<Option<DecodedFontSurface>>, MirxFontError> {
    let surface_count = face.surface_count();
    let mut max_groups = 0usize;
    let mut any_encoded = false;
    for surface in 0..surface_count {
        if let Some(FontGlyphs::Encoded(encoded)) = surface_storage(face, surface) {
            any_encoded = true;
            max_groups = max_groups.max(encoded.group_count());
        }
    }
    if !any_encoded {
        return Ok(Vec::new());
    }

    let mut groups: Vec<Option<UnitGroup<'_>>> = Vec::new();
    groups
        .try_reserve_exact(max_groups)
        .map_err(|_| MirxFontError::SurfaceSizeOverflow { surface: 0 })?;
    groups.resize(max_groups, None);

    // First pass: validate every encoded surface and compute peak workspace.
    let mut max_ws_len = 0usize;
    let mut max_ws_align = 1usize;
    let mut budget = CoverageBudget::new(limits.max_raster_work());
    for surface in 0..surface_count {
        let Some(FontGlyphs::Encoded(encoded)) = surface_storage(face, surface) else {
            continue;
        };
        let prepared = encoded
            .groups_into(&mut groups, &mut budget)
            .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
        let plan = prepared
            .decode_surface_plan(SurfaceRequirements::new(), limits)
            .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
        let ws = plan.workspace_requirements();
        max_ws_len = max_ws_len.max(ws.byte_len());
        max_ws_align = max_ws_align.max(ws.base_alignment().get() as usize);
    }

    let mut workspace = AlignedBytes::zeroed(max_ws_len, max_ws_align)
        .ok_or(MirxFontError::SurfaceSizeOverflow { surface: 0 })?;

    let mut decoded_surfaces: Vec<Option<DecodedFontSurface>> = Vec::new();
    decoded_surfaces
        .try_reserve_exact(surface_count)
        .map_err(|_| MirxFontError::SurfaceSizeOverflow { surface: 0 })?;
    decoded_surfaces.resize_with(surface_count, || None);

    let mut budget = CoverageBudget::new(limits.max_raster_work());
    for (surface, slot) in decoded_surfaces.iter_mut().enumerate() {
        let Some(FontGlyphs::Encoded(encoded)) = surface_storage(face, surface) else {
            continue;
        };
        let prepared = encoded
            .groups_into(&mut groups, &mut budget)
            .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
        let plan = prepared
            .decode_surface_plan(SurfaceRequirements::new(), limits)
            .map_err(|error| MirxFontError::EncodedSurface { surface, error })?;
        let needed = plan.memory_plan().buffer_requirements();
        let mut output =
            AlignedBytes::zeroed(needed.byte_len(), needed.base_alignment().get() as usize)
                .ok_or(MirxFontError::SurfaceSizeOverflow { surface })?;
        let (offset, len, width, height, stride, sample_layout, alignment) = {
            let decoded = plan
                .decode_into(output.as_mut_slice(), workspace.as_mut_slice())
                .map_err(|error| MirxFontError::EncodedSurface {
                    surface,
                    error: mirx::font::EncodedGlyphError::Decode(error),
                })?;
            let plane = decoded
                .plane(0)
                .ok_or(MirxFontError::SurfaceSizeOverflow { surface })?;
            let plane_mem = plane.memory();
            let geometry = plane.geometry();
            (
                plane_mem.data_offset() as usize,
                plane.bytes().len(),
                geometry.width(),
                geometry.height(),
                plane_mem.stride(),
                decoded.surface().sample_layout(),
                plane_mem.required_alignment(),
            )
        };
        *slot = Some(DecodedFontSurface {
            bytes: Rc::new(output),
            offset,
            len,
            width,
            height,
            stride,
            sample_layout,
            alignment,
        });
    }
    Ok(decoded_surfaces)
}

/// Owned MIRX font provider backed by reference-counted runtime bytes.
///
/// Validates the FONT payload once on construction and retains a pre-validated
/// [`mirx::font::FontViewIndex`], reopening borrowed [`FontView`] slices in
/// `O(1)` with zero re-scans, zero per-glyph allocations, and zero `unsafe`.
///
/// Supports both raw and encoded (e.g. RLE/LZ4) MIRX FONT glyph surfaces; encoded
/// surfaces are decoded once into aligned buffers on construction and accounted
/// for in [`FontProvider::memory_bytes`].
#[mirui::native(opaque)]
#[derive(Clone, Debug)]
pub struct OwnedMirxFontProvider {
    id: FontFaceId,
    bytes: SharedBytes,
    index: mirx::font::FontViewIndex,
    decoded: Vec<Option<DecodedFontSurface>>,
    selected: Cell<Option<(u16, usize)>>,
    has_kern: bool,
}

#[mirui::native]
impl OwnedMirxFontProvider {
    /// Opens exactly one FONT face from owned or static MIRX container bytes.
    pub fn from_mirx(
        bytes: impl Into<SharedBytes>,
        limits: &PayloadLimits,
    ) -> Result<Self, MirxFontError> {
        let bytes: SharedBytes = bytes.into();
        let (payload, index, decoded, has_kern) = {
            let (chunk, face) = open_font_chunk(&bytes, limits)?;
            let decoded = decode_encoded_surfaces(face, limits)?;
            let has_kern = face
                .shaping_data()
                .is_some_and(|shaping| shaping.table(*b"kern").is_some());
            let payload = bytes
                .slice(chunk.payload_range())
                .ok_or(MirxFontError::MissingFace)?;
            (payload, face.index(), decoded, has_kern)
        };
        let id = face_id(&bytes);
        Ok(Self {
            id,
            bytes: payload,
            index,
            decoded,
            selected: Cell::new(None),
            has_kern,
        })
    }

    /// Opens one standalone FONT payload from owned or static bytes.
    pub fn from_payload(
        payload: impl Into<SharedBytes>,
        limits: &PayloadLimits,
    ) -> Result<Self, MirxFontError> {
        let bytes: SharedBytes = payload.into();
        let (index, decoded, has_kern) = {
            let face = FontView::open(&bytes, limits).map_err(MirxFontError::InvalidFace)?;
            face.preflight(limits).map_err(MirxFontError::InvalidFace)?;
            let decoded = decode_encoded_surfaces(face, limits)?;
            let has_kern = face
                .shaping_data()
                .is_some_and(|shaping| shaping.table(*b"kern").is_some());
            (face.index(), decoded, has_kern)
        };
        let id = face_id(&bytes);
        Ok(Self {
            id,
            bytes,
            index,
            decoded,
            selected: Cell::new(None),
            has_kern,
        })
    }

    #[native(skip)]
    pub fn view(&self) -> FontView<'_> {
        self.index
            .reopen(&self.bytes)
            .expect("owned MIRX font payload is validated on construction")
    }

    fn selected_representation<'a>(
        &self,
        face: FontView<'a>,
        output_ppem: u16,
    ) -> Option<mirx::font::FontRepresentationView<'a>> {
        if let Some((cached_ppem, rep_index)) = self.selected.get()
            && (cached_ppem == output_ppem || face.representations().len() == 1)
        {
            return face.representation(rep_index);
        }
        let selected = face
            .select(
                FontRepresentationRequest::new(output_ppem)
                    .with_fallback(FontRepresentationFallback::Nearest),
            )
            .ok()?;
        self.selected.set(Some((output_ppem, selected.index())));
        Some(selected)
    }
}

impl FontProvider for OwnedMirxFontProvider {
    fn face_id(&self) -> FontFaceId {
        self.id
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        self.index
            .cmap(&self.bytes)?
            .lookup(ch)
            .map(|glyph| GlyphId::new(glyph.get()))
    }

    fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<crate::types::Fixed> {
        face_glyph_advance(self.id, self.view(), glyph, ppem)
    }

    fn pair_kerning(&self, left: GlyphId, right: GlyphId, ppem: u16) -> crate::types::Fixed {
        face_pair_kerning(self.id, self.view(), left, right, ppem)
    }

    fn raster(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        let face = self.view();
        let selected = self.selected_representation(face, output_ppem)?;
        RasterStrike::bind(self.id, selected, DecodedSurfaces::Owned(&self.decoded))?.raster(
            face,
            glyph,
            layout_ppem,
        )
    }

    fn visit_rasters(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        layout_ppem: u16,
        output_ppem: u16,
        visit: &mut dyn FnMut(usize, RasterGlyph<'_>) -> bool,
    ) {
        let face = self.view();
        let Some(selected) = self.selected_representation(face, output_ppem) else {
            return;
        };
        let Some(strike) =
            RasterStrike::bind(self.id, selected, DecodedSurfaces::Owned(&self.decoded))
        else {
            return;
        };
        for (index, glyph) in glyphs.iter().enumerate() {
            if let Some(raster) = strike.raster(face, glyph.glyph_id(), layout_ppem)
                && !visit(index, raster)
            {
                break;
            }
        }
    }

    fn metrics(&self, requested_size: u16) -> FontMetrics {
        face_metrics(self.view(), requested_size)
    }

    fn notdef_glyph(&self) -> Option<GlyphId> {
        Some(GlyphId::new(self.view().face().default_glyph().get()))
    }

    fn shaping_data(&self) -> Option<&[u8]> {
        self.view().shaping_data().map(|data| data.as_bytes())
    }

    fn supports_complex_shaping(&self) -> bool {
        cfg!(feature = "complex-scripts") && self.index.has_shaping()
    }

    fn has_kerning(&self) -> bool {
        self.has_kern
    }

    fn custom_shape_into(
        &self,
        ppem: u16,
        request: &textflow::shaping::ShapeRequest<'_>,
        output: &mut [textflow::shaping::ShapedGlyph],
    ) -> Option<Result<usize, textflow::shaping::ShapeError>> {
        face_custom_shape_into(self.id, self.view(), ppem, request, output)
    }

    fn memory_bytes(&self) -> usize {
        self.bytes.buffer_bytes().saturating_add(
            self.decoded
                .iter()
                .flatten()
                .map(DecodedFontSurface::memory_bytes)
                .sum::<usize>(),
        )
    }
}

fn ensure_raw_glyphs(face: FontView<'_>) -> Result<(), MirxFontError> {
    for index in 0..face.representations().len() {
        if matches!(face.glyphs(index), Some(FontGlyphs::Encoded(_))) {
            return Err(MirxFontError::EncodedStorage);
        }
    }
    Ok(())
}

fn face_map_char(face: FontView<'_>, ch: char) -> Option<GlyphId> {
    face.map_char(ch).map(|glyph| GlyphId::new(glyph.get()))
}

fn face_glyph_advance(
    id: FontFaceId,
    face: FontView<'_>,
    glyph: GlyphId,
    ppem: u16,
) -> Option<crate::types::Fixed> {
    use textflow::shaping::GlyphSource;

    let source = crate::text::mirx::MirxGlyphSource::new(id, face);
    let advance = source.glyph_advance(glyph).ok()?.x;
    crate::types::fixed::checked_scale_mirx(
        mirx::types::Fixed::from_ratio(advance, 256),
        ppem,
        face.face().units_per_em(),
    )
}

fn face_pair_kerning(
    id: FontFaceId,
    face: FontView<'_>,
    left: GlyphId,
    right: GlyphId,
    ppem: u16,
) -> crate::types::Fixed {
    use textflow::shaping::GlyphSource;

    let source = crate::text::mirx::MirxGlyphSource::new(id, face);
    let Some(value) = source.kerning(left, right).ok().and_then(|value| {
        crate::types::fixed::checked_scale_mirx(
            mirx::types::Fixed::from_ratio(value, 256),
            ppem,
            face.face().units_per_em(),
        )
    }) else {
        return crate::types::Fixed::ZERO;
    };
    value
}

/// Static faces can retain the admitted storage for the last selected strike.
/// Owned faces bind it for the duration of the borrow only.
#[derive(Clone, Copy, Debug)]
struct RasterStrike<'a> {
    index: usize,
    representation: mirx::font::FontRepresentation,
    samples: StrikeSamples<'a>,
}

#[derive(Clone, Copy, Debug)]
enum StrikeSamples<'a> {
    Shared {
        map: mirx::font::GlyphMap<'a>,
        surface: GlyphSurface<'a>,
    },
    Cells {
        raw: mirx::font::RawGlyphs<'a, 'a>,
        id: FontSurfaceId,
    },
}

enum DecodedSurfaces<'a> {
    Static(&'a [Option<SurfaceView<'a>>]),
    Owned(&'a [Option<DecodedFontSurface>]),
}

impl<'a> DecodedSurfaces<'a> {
    fn surface(self, id: FontSurfaceId, index: u16) -> Option<GlyphSurface<'a>> {
        let index = usize::from(index);
        match self {
            Self::Static(surfaces) => glyph_surface(id, surfaces.get(index).copied().flatten()?),
            Self::Owned(surfaces) => surfaces.get(index)?.as_ref()?.glyph_surface(id),
        }
    }
}

impl<'a> RasterStrike<'a> {
    fn bind(
        id: FontFaceId,
        selected: mirx::font::FontRepresentationView<'a>,
        decoded: DecodedSurfaces<'a>,
    ) -> Option<Self> {
        let record = selected.record();
        let surface_index = record.surface_index();
        let id = surface_id(id, surface_index);
        let map = selected.map();
        let samples = match selected.glyphs() {
            FontGlyphs::Raw(raw) if map.packing() == mirx::font::GlyphPacking::GlyphMajor => {
                StrikeSamples::Cells { raw, id }
            }
            // Atlas coordinates share one plane. Its byte range includes row
            // padding and starts at the declared data offset, independently of
            // whether any particular glyph has a nonempty region.
            FontGlyphs::Raw(raw) => {
                let memory = raw.memory_layout();
                let surface = GlyphSurface::new(
                    memory.bytes(raw.as_bytes())?,
                    map.width(),
                    map.height(),
                    memory.stride(),
                    raw.sample_layout(),
                    memory.required_alignment(),
                    id,
                )
                .ok()?;
                StrikeSamples::Shared { map, surface }
            }
            FontGlyphs::Encoded(_) => StrikeSamples::Shared {
                map,
                surface: decoded.surface(id, surface_index)?,
            },
        };
        Some(Self {
            index: selected.index(),
            representation: record.representation(),
            samples,
        })
    }

    fn raster(
        &self,
        face: FontView<'_>,
        glyph: GlyphId,
        layout_ppem: u16,
    ) -> Option<RasterGlyph<'a>> {
        let glyph = mirx::font::GlyphId::new(glyph.value());
        let ordinal = face.raster_ordinal(glyph)?;
        let metric = face.raster_metrics_by_ordinal(self.index, ordinal)?;
        let (surface, region) = match self.samples {
            StrikeSamples::Shared { map, surface } => (surface, map.get(ordinal)?),
            StrikeSamples::Cells { raw, id } => {
                let cell = raw.get(ordinal)?;
                (glyph_surface(id, cell.storage())?, cell.region())
            }
        };
        let design = self.representation.design_ppem();
        Some(RasterGlyph {
            surface,
            region: (region.width() != 0 && region.height() != 0).then_some(region),
            representation: self.representation,
            offset_x: scale(metric.offset_x(), layout_ppem, design),
            offset_y: scale(metric.offset_y(), layout_ppem, design),
        })
    }
}

fn glyph_surface(id: FontSurfaceId, storage: SurfaceView<'_>) -> Option<GlyphSurface<'_>> {
    let plane = storage.plane(0)?;
    let geometry = plane.geometry();
    GlyphSurface::new(
        plane.bytes(),
        geometry.width(),
        geometry.height(),
        plane.memory().stride(),
        storage.surface().sample_layout(),
        plane.memory().required_alignment(),
        id,
    )
    .ok()
}

fn face_metrics(face: FontView<'_>, requested_size: u16) -> FontMetrics {
    let face = face.face();
    FontMetrics {
        ascender: scale(face.ascender(), requested_size, face.units_per_em()),
        descender: scale(face.descender(), requested_size, face.units_per_em()),
        line_height: scale(face.ascender(), requested_size, face.units_per_em())
            - scale(face.descender(), requested_size, face.units_per_em())
            + scale(face.line_gap(), requested_size, face.units_per_em()),
    }
}

#[cfg(feature = "complex-scripts")]
fn face_custom_shape_into(
    id: FontFaceId,
    face: FontView<'_>,
    ppem: u16,
    request: &textflow::shaping::ShapeRequest<'_>,
    output: &mut [textflow::shaping::ShapedGlyph],
) -> Option<Result<usize, textflow::shaping::ShapeError>> {
    crate::text::mirx::MirxGlyphSource::new(id, face)
        .typeface(ppem)
        .shape_complex_into(request, output)
}

#[cfg(not(feature = "complex-scripts"))]
fn face_custom_shape_into(
    _id: FontFaceId,
    _face: FontView<'_>,
    _ppem: u16,
    _request: &textflow::shaping::ShapeRequest<'_>,
    _output: &mut [textflow::shaping::ShapedGlyph],
) -> Option<Result<usize, textflow::shaping::ShapeError>> {
    None
}

fn face_id(bytes: &[u8]) -> FontFaceId {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    FontFaceId::new(hash | 1 << 63)
}

fn surface_id(face: FontFaceId, surface: u16) -> FontSurfaceId {
    FontSurfaceId::new(face.value().rotate_left(17) ^ u64::from(surface))
}

#[mirui::native(name = "Font_mirx")]
impl Font {
    /// Opens a MIRX font at an explicit logical layout size using target-default
    /// payload limits (`HOST` with `std`, `EMBEDDED` on `no_std`).
    ///
    /// Static `&'static [u8]` RAW fonts are borrowed directly with zero copies;
    /// owned buffers and compressed (encoded) glyph surfaces are handled
    /// transparently.
    pub fn from_mirx(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        bytes: impl Into<SharedBytes>,
    ) -> Result<Self, MirxFontError> {
        Self::from_mirx_with(
            family,
            size,
            bytes,
            &crate::render::mirx::default_payload_limits(),
        )
    }

    /// Opens a MIRX font at an explicit logical layout size with explicit
    /// container and glyph decoding limits.
    pub fn from_mirx_with(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        bytes: impl Into<SharedBytes>,
        limits: &PayloadLimits,
    ) -> Result<Self, MirxFontError> {
        if size == 0 {
            return Err(MirxFontError::InvalidSize);
        }
        let bytes: SharedBytes = bytes.into();
        let provider: Rc<dyn FontProvider> = if let Some(static_bytes) = bytes.as_static() {
            match MirxFontProvider::from_mirx(static_bytes, limits) {
                Ok(provider) => Rc::new(provider),
                Err(MirxFontError::EncodedStorage) => {
                    Rc::new(OwnedMirxFontProvider::from_mirx(bytes, limits)?)
                }
                Err(err) => return Err(err),
            }
        } else {
            Rc::new(OwnedMirxFontProvider::from_mirx(bytes, limits)?)
        };
        Ok(Self::from_provider(family, size, provider))
    }

    /// Opens one standalone MIRX font payload using target-default payload limits.
    pub fn from_mirx_payload(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        payload: impl Into<SharedBytes>,
    ) -> Result<Self, MirxFontError> {
        Self::from_mirx_payload_with(
            family,
            size,
            payload,
            &crate::render::mirx::default_payload_limits(),
        )
    }

    /// Opens one standalone MIRX font payload with explicit payload limits.
    pub fn from_mirx_payload_with(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        payload: impl Into<SharedBytes>,
        limits: &PayloadLimits,
    ) -> Result<Self, MirxFontError> {
        if size == 0 {
            return Err(MirxFontError::InvalidSize);
        }
        let payload: SharedBytes = payload.into();
        let provider: Rc<dyn FontProvider> = if let Some(static_payload) = payload.as_static() {
            match MirxFontProvider::from_payload(static_payload, limits) {
                Ok(provider) => Rc::new(provider),
                Err(MirxFontError::EncodedStorage) => {
                    Rc::new(OwnedMirxFontProvider::from_payload(payload, limits)?)
                }
                Err(err) => return Err(err),
            }
        } else {
            Rc::new(OwnedMirxFontProvider::from_payload(payload, limits)?)
        };
        Ok(Self::from_provider(family, size, provider))
    }

    /// Reconstructs encoded MIRX surfaces into caller-owned storage.
    #[native(skip)]
    pub fn from_mirx_with_storage(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        bytes: &'static [u8],
        limits: &PayloadLimits,
        storage: MirxFontStorage<'_>,
    ) -> Result<Self, MirxFontError> {
        if size == 0 {
            return Err(MirxFontError::InvalidSize);
        }
        let provider = MirxFontProvider::from_mirx_with_storage(bytes, limits, storage)?;
        Ok(Self::from_provider(family, size, Rc::new(provider)))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/mirx.rs"]
mod tests;
