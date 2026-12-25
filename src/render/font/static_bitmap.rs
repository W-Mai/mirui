//! Zero-heap, Flash-resident bitmap font provider (`A1` and `A4` coverage).

use super::{
    FontFaceId, FontMetrics, FontProvider, FontSurfaceId, GlyphId, GlyphSurface, RasterGlyph,
};
use crate::types::Fixed;

/// Coverage bit depth for a [`StaticBitmapFont`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StaticBitmapFormat {
    /// 1 bit per pixel, MSB-first within each byte.
    A1,
    /// 4 bits per pixel, high nibble first within each byte.
    A4,
}

impl StaticBitmapFormat {
    #[inline]
    pub const fn bits(self) -> u8 {
        match self {
            Self::A1 => 1,
            Self::A4 => 4,
        }
    }

    #[inline]
    pub const fn sample_layout(self) -> ::mirx::image::SampleLayout {
        match self {
            Self::A1 => ::mirx::image::SampleLayout::A1,
            Self::A4 => ::mirx::image::SampleLayout::A4,
        }
    }

    /// Packed minimum row stride in bytes for a glyph of `width` pixels.
    #[inline]
    pub const fn row_stride(self, width: u16) -> u32 {
        let w = width as u32;
        match self {
            Self::A1 => (w + 7) >> 3,
            Self::A4 => (w + 1) >> 1,
        }
    }
}

/// Metrics and byte slice offset for one glyph inside a [`StaticBitmapFont`].
///
/// Pixel rows are tightly packed using [`StaticBitmapFormat::row_stride`] and
/// start at `offset` within the font's shared static bitmap slice.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StaticBitmapGlyph {
    pub offset: u32,
    pub width: u16,
    pub height: u16,
    pub bearing_x: i16,
    pub bearing_y: i16,
    pub advance: u16,
    present: bool,
}

impl StaticBitmapGlyph {
    /// Sentinel marking an unmapped slot in an ASCII lookup table.
    pub const MISSING: Self = Self {
        offset: 0,
        width: 0,
        height: 0,
        bearing_x: 0,
        bearing_y: 0,
        advance: 0,
        present: false,
    };

    /// Creates a present glyph whose packed coverage rows live at `offset`.
    pub const fn new(
        offset: u32,
        width: u16,
        height: u16,
        bearing_x: i16,
        bearing_y: i16,
        advance: u16,
    ) -> Self {
        Self {
            offset,
            width,
            height,
            bearing_x,
            bearing_y,
            advance,
            present: true,
        }
    }

    /// Creates a present whitespace/blank glyph with zero raster ink.
    pub const fn blank(advance: u16) -> Self {
        Self {
            offset: 0,
            width: 0,
            height: 0,
            bearing_x: 0,
            bearing_y: 0,
            advance,
            present: true,
        }
    }

    /// Whether this table slot describes a mapped glyph.
    #[inline]
    pub const fn is_present(self) -> bool {
        self.present
    }
}

/// One entry in a sorted sparse codepoint table for [`StaticBitmapFont`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StaticSparseGlyph {
    pub codepoint: char,
    pub glyph: StaticBitmapGlyph,
}

impl StaticSparseGlyph {
    /// Associates `codepoint` with a static bitmap glyph descriptor.
    pub const fn new(codepoint: char, glyph: StaticBitmapGlyph) -> Self {
        Self { codepoint, glyph }
    }
}

/// Zero-heap, Flash-resident bitmap font provider supporting `A1` and `A4`
/// coverage glyphs.
///
/// Printable ASCII (`0x20..=0x7E`) resolves in `O(1)` through `ascii`;
/// optional non-ASCII or sparse codepoints resolve via binary search over a
/// sorted `sparse` slice. Wrap a `&'static StaticBitmapFont` with
/// [`super::Font::from_static_bitmap`] for zero heap allocation.
#[non_exhaustive]
#[derive(Clone, Copy, Debug)]
pub struct StaticBitmapFont {
    family: &'static str,
    face_id: FontFaceId,
    design_ppem: u16,
    ascender: i16,
    descender: i16,
    line_height: u16,
    format: StaticBitmapFormat,
    bitmap: &'static [u8],
    ascii: &'static [StaticBitmapGlyph],
    sparse: &'static [StaticSparseGlyph],
    notdef: Option<StaticBitmapGlyph>,
}

const ASCII_GLYPH_ID_BASE: u16 = 1;
const SPARSE_GLYPH_ID_BASE: u16 = 1 + StaticBitmapFont::ASCII_COUNT as u16;

impl StaticBitmapFont {
    /// First printable ASCII codepoint covered by the direct lookup table (`' '`).
    pub const ASCII_FIRST: u8 = 0x20;
    /// Last printable ASCII codepoint covered by the direct lookup table (`'~'`).
    pub const ASCII_LAST: u8 = 0x7E;
    /// Number of printable ASCII slots (`0x20..=0x7E`).
    pub const ASCII_COUNT: usize = (Self::ASCII_LAST - Self::ASCII_FIRST + 1) as usize;

    /// Constructs a static bitmap font at compile time.
    ///
    /// `ascii` indexes codepoints starting at `' '` (`0x20`, up to
    /// [`Self::ASCII_COUNT`] entries). Use [`StaticBitmapGlyph::MISSING`] for
    /// unmapped slots, or pass `&[]` when using only a sparse table.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        family: &'static str,
        design_ppem: u16,
        ascender: i16,
        descender: i16,
        line_height: u16,
        format: StaticBitmapFormat,
        bitmap: &'static [u8],
        ascii: &'static [StaticBitmapGlyph],
    ) -> Self {
        let design_ppem = if design_ppem == 0 { 1 } else { design_ppem };
        let face_id = derive_face_id(
            family,
            design_ppem,
            ascender,
            descender,
            line_height,
            format,
            bitmap,
            ascii.len(),
            0,
        );
        Self {
            family,
            face_id,
            design_ppem,
            ascender,
            descender,
            line_height,
            format,
            bitmap,
            ascii,
            sparse: &[],
            notdef: None,
        }
    }

    /// Attaches a sorted-by-codepoint sparse glyph table (for non-ASCII
    /// characters or subsets outside `ascii`).
    pub const fn with_sparse(mut self, sparse: &'static [StaticSparseGlyph]) -> Self {
        self.sparse = sparse;
        self.face_id = derive_face_id(
            self.family,
            self.design_ppem,
            self.ascender,
            self.descender,
            self.line_height,
            self.format,
            self.bitmap,
            self.ascii.len(),
            sparse.len(),
        );
        self
    }

    /// Sets the fallback glyph returned for missing characters (`GlyphId(0)`).
    pub const fn with_notdef(mut self, notdef: StaticBitmapGlyph) -> Self {
        self.notdef = if notdef.present { Some(notdef) } else { None };
        self
    }

    /// Overrides the automatically derived [`FontFaceId`].
    pub const fn with_face_id(mut self, face_id: FontFaceId) -> Self {
        self.face_id = face_id;
        self
    }

    #[inline]
    pub const fn family(&self) -> &'static str {
        self.family
    }

    #[inline]
    pub const fn design_ppem(&self) -> u16 {
        if self.design_ppem == 0 {
            1
        } else {
            self.design_ppem
        }
    }

    #[inline]
    pub const fn format(&self) -> StaticBitmapFormat {
        self.format
    }

    #[inline]
    fn resolve_glyph(&self, glyph: GlyphId) -> Option<&StaticBitmapGlyph> {
        let id = glyph.value();
        if id == 0 {
            return self.notdef.as_ref().filter(|entry| entry.present);
        }
        if id < SPARSE_GLYPH_ID_BASE {
            let idx = usize::from(id - ASCII_GLYPH_ID_BASE);
            return self.ascii.get(idx).filter(|entry| entry.present);
        }
        let idx = usize::from(id - SPARSE_GLYPH_ID_BASE);
        self.sparse
            .get(idx)
            .map(|entry| &entry.glyph)
            .filter(|entry| entry.present)
    }
}

impl FontProvider for StaticBitmapFont {
    fn face_id(&self) -> FontFaceId {
        self.face_id
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        let cp = ch as u32;
        if cp >= u32::from(Self::ASCII_FIRST) && cp <= u32::from(Self::ASCII_LAST) {
            let idx = (cp - u32::from(Self::ASCII_FIRST)) as usize;
            if let Some(entry) = self.ascii.get(idx)
                && entry.present
            {
                return Some(GlyphId::new(ASCII_GLYPH_ID_BASE + idx as u16));
            }
        }
        if !self.sparse.is_empty()
            && let Ok(idx) = self
                .sparse
                .binary_search_by_key(&ch, |entry| entry.codepoint)
            && self.sparse[idx].glyph.present
            && let Ok(offset) = u16::try_from(idx)
            && let Some(id) = SPARSE_GLYPH_ID_BASE.checked_add(offset)
        {
            return Some(GlyphId::new(id));
        }
        None
    }

    fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed> {
        let entry = self.resolve_glyph(glyph)?;
        Some(scale_px(i32::from(entry.advance), ppem, self.design_ppem()))
    }

    fn raster(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        let entry = self.resolve_glyph(glyph)?;
        let design = self.design_ppem();
        let representation =
            ::mirx::font::FontRepresentation::coverage(self.format.bits(), design, 0).ok()?;
        let surface_id =
            FontSurfaceId::new(self.face_id.value().rotate_left(17) ^ u64::from(glyph.value()));
        let offset_x = scale_px(i32::from(entry.bearing_x), layout_ppem, design);
        let offset_y = scale_px(i32::from(entry.bearing_y), layout_ppem, design);

        if entry.width == 0 || entry.height == 0 {
            let surface = GlyphSurface::new(
                &[],
                0,
                0,
                0,
                self.format.sample_layout(),
                ::mirx::types::ByteAlignment::ONE,
                surface_id,
            )
            .ok()?;
            return Some(RasterGlyph {
                surface,
                region: None,
                offset_x,
                offset_y,
                representation,
            });
        }

        let stride = self.format.row_stride(entry.width);
        let byte_len = usize::try_from(stride)
            .ok()?
            .checked_mul(usize::from(entry.height))?;
        let start = usize::try_from(entry.offset).ok()?;
        let end = start.checked_add(byte_len)?;
        let samples = self.bitmap.get(start..end)?;
        let width = u32::from(entry.width);
        let height = u32::from(entry.height);
        let surface = GlyphSurface::new(
            samples,
            width,
            height,
            stride,
            self.format.sample_layout(),
            ::mirx::types::ByteAlignment::ONE,
            surface_id,
        )
        .ok()?;
        let region = ::mirx::image::Region::new(0, 0, width, height).ok()?;
        Some(RasterGlyph {
            surface,
            region: Some(region),
            offset_x,
            offset_y,
            representation,
        })
    }

    fn metrics(&self, ppem: u16) -> FontMetrics {
        let design = self.design_ppem();
        FontMetrics {
            ascender: scale_px(i32::from(self.ascender), ppem, design),
            descender: scale_px(i32::from(self.descender), ppem, design),
            line_height: scale_px(i32::from(self.line_height), ppem, design),
        }
    }

    fn notdef_glyph(&self) -> Option<GlyphId> {
        self.notdef
            .filter(|entry| entry.present)
            .map(|_| GlyphId::new(0))
    }

    fn supports_complex_shaping(&self) -> bool {
        false
    }

    fn has_kerning(&self) -> bool {
        false
    }

    fn memory_bytes(&self) -> usize {
        0
    }
}

#[inline]
fn scale_px(value: i32, requested_ppem: u16, design_ppem: u16) -> Fixed {
    let raw = Fixed::from_int(value).to_bits();
    match crate::types::fixed::checked_scale_q24_8(raw, requested_ppem, design_ppem) {
        Some(bits) => Fixed::from_bits(bits),
        None if value < 0 => Fixed::MIN,
        None => Fixed::MAX,
    }
}

const fn fnv1a_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

#[allow(clippy::too_many_arguments)]
const fn derive_face_id(
    family: &str,
    design_ppem: u16,
    ascender: i16,
    descender: i16,
    line_height: u16,
    format: StaticBitmapFormat,
    bitmap: &[u8],
    ascii_len: usize,
    sparse_len: usize,
) -> FontFaceId {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a_bytes(hash, family.as_bytes());
    hash = fnv1a_bytes(hash, &design_ppem.to_le_bytes());
    hash = fnv1a_bytes(hash, &ascender.to_le_bytes());
    hash = fnv1a_bytes(hash, &descender.to_le_bytes());
    hash = fnv1a_bytes(hash, &line_height.to_le_bytes());
    hash = fnv1a_bytes(hash, &[format.bits()]);
    hash = fnv1a_bytes(hash, &(bitmap.len() as u64).to_le_bytes());
    hash = fnv1a_bytes(hash, &(ascii_len as u64).to_le_bytes());
    hash = fnv1a_bytes(hash, &(sparse_len as u64).to_le_bytes());
    let sample_prefix = if bitmap.len() < 64 { bitmap.len() } else { 64 };
    let mut i = 0;
    while i < sample_prefix {
        hash ^= bitmap[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    if bitmap.len() > 64 {
        let mut j = bitmap.len() - 64;
        while j < bitmap.len() {
            hash ^= bitmap[j] as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            j += 1;
        }
    }
    // Keep bit 63 clear (reserved for MIRX faces) and set bit 62.
    FontFaceId::new((hash & !(1 << 63)) | (1 << 62))
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/static_bitmap.rs"]
mod tests;
