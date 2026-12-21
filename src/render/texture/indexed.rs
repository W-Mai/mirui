use super::{ColorFormat, PlaneLayout, RenderError, TexBuf, Texture};
use crate::types::Color;

/// Packed palette-index sample formats supported by `mirui` textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndexedFormat {
    /// 1-bit MSB-first palette indices (2-entry RGBA8888 palette).
    I1,
    /// 2-bit MSB-first palette indices (4-entry RGBA8888 palette).
    I2,
    /// 4-bit MSB-first palette indices (16-entry RGBA8888 palette).
    I4,
    /// 8-bit palette indices (256-entry RGBA8888 palette).
    I8,
}

impl IndexedFormat {
    /// Number of bits per palette index (1, 2, 4, or 8).
    #[inline]
    pub const fn bit_depth(self) -> u8 {
        match self {
            Self::I1 => 1,
            Self::I2 => 2,
            Self::I4 => 4,
            Self::I8 => 8,
        }
    }

    /// Required number of RGBA8888 palette entries (`1 << bit_depth`).
    #[inline]
    pub const fn palette_len(self) -> usize {
        1usize << self.bit_depth()
    }

    /// Required byte length of the packed straight-alpha RGBA8888 palette table.
    #[inline]
    pub const fn palette_byte_len(self) -> usize {
        self.palette_len() * 4
    }

    /// Minimum row byte stride for `width` pixels, delegating to the single
    /// `mirx::image::ColorFormat::minimum_stride` geometry seam.
    #[inline]
    pub const fn minimum_stride(self, width: u32) -> Option<u32> {
        self.as_mirx().minimum_stride(width)
    }

    #[inline]
    pub(crate) const fn as_mirx(self) -> mirx::image::ColorFormat {
        match self {
            Self::I1 => mirx::image::ColorFormat::I1,
            Self::I2 => mirx::image::ColorFormat::I2,
            Self::I4 => mirx::image::ColorFormat::I4,
            Self::I8 => mirx::image::ColorFormat::I8,
        }
    }

    #[inline]
    pub(crate) const fn from_mirx(format: mirx::image::ColorFormat) -> Option<Self> {
        match format {
            mirx::image::ColorFormat::I1 => Some(Self::I1),
            mirx::image::ColorFormat::I2 => Some(Self::I2),
            mirx::image::ColorFormat::I4 => Some(Self::I4),
            mirx::image::ColorFormat::I8 => Some(Self::I8),
            _ => None,
        }
    }
}

/// Physical storage encoding of a texture's samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    /// Direct pixel encoding without a palette lookup.
    Direct(ColorFormat),
    /// Packed palette-index encoding paired with an [`IndexedPalette`].
    Indexed(IndexedFormat),
}

impl SampleFormat {
    /// Returns the direct pixel format, if this sample format is not indexed.
    #[inline]
    pub const fn direct(self) -> Option<ColorFormat> {
        match self {
            Self::Direct(format) => Some(format),
            Self::Indexed(_) => None,
        }
    }

    /// Returns the indexed format, if this sample format uses a palette.
    #[inline]
    pub const fn indexed(self) -> Option<IndexedFormat> {
        match self {
            Self::Indexed(format) => Some(format),
            Self::Direct(_) => None,
        }
    }

    /// Returns `true` when samples are packed palette indices.
    #[inline]
    pub const fn is_indexed(self) -> bool {
        matches!(self, Self::Indexed(_))
    }

    /// Returns the bits-per-index for indexed formats, or `None` for direct formats.
    #[inline]
    pub const fn indexed_bit_depth(self) -> Option<u8> {
        match self {
            Self::Indexed(format) => Some(format.bit_depth()),
            Self::Direct(_) => None,
        }
    }

    /// Minimum row byte stride for `width` pixels, delegating to the single
    /// `mirx::image::ColorFormat::minimum_stride` geometry seam.
    #[inline]
    pub const fn minimum_stride(self, width: u32) -> Option<u32> {
        self.as_mirx().minimum_stride(width)
    }

    #[inline]
    pub(crate) const fn as_mirx(self) -> mirx::image::ColorFormat {
        match self {
            Self::Direct(format) => format.as_mirx(),
            Self::Indexed(format) => format.as_mirx(),
        }
    }
}

/// Borrowed straight-alpha RGBA8888 palette backing an indexed [`Texture`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexedPalette<'a> {
    bytes: &'a [u8],
}

impl<'a> IndexedPalette<'a> {
    /// Validates and borrows a packed straight-alpha RGBA8888 byte slice (`len % 4 == 0`).
    #[inline]
    pub const fn from_rgba_bytes(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() % 4 != 0 {
            return None;
        }
        Some(Self { bytes })
    }

    #[inline]
    pub(crate) const fn from_mirx(table: mirx::palette::ColorTableView<'a>) -> Self {
        Self {
            bytes: table.as_bytes(),
        }
    }

    /// Raw packed straight-alpha RGBA8888 palette bytes.
    #[inline]
    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    /// Number of color entries in the palette.
    #[inline]
    pub const fn len(self) -> usize {
        self.bytes.len() / 4
    }

    /// Returns `true` when the palette has zero entries.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.bytes.is_empty()
    }

    /// Looks up the `mirui`-native straight-alpha [`Color`] at `index`.
    #[inline]
    pub const fn get(self, index: usize) -> Option<Color> {
        let Some(offset) = index.checked_mul(4) else {
            return None;
        };
        if offset + 4 > self.bytes.len() {
            return None;
        }
        Some(Color::rgba(
            self.bytes[offset],
            self.bytes[offset + 1],
            self.bytes[offset + 2],
            self.bytes[offset + 3],
        ))
    }

    /// Iterates every [`Color`] entry in palette order without allocating.
    #[inline]
    pub fn iter(self) -> impl ExactSizeIterator<Item = Color> + DoubleEndedIterator + 'a {
        self.bytes
            .chunks_exact(4)
            .map(|rgba| Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3]))
    }
}

#[derive(Clone, Copy)]
pub(super) struct IndexLayout {
    pub format: IndexedFormat,
    pub stride: usize,
    pub bit: u8,
}

#[derive(Clone, Copy)]
pub(super) struct IndexPlane<'a> {
    pub layout: IndexLayout,
    pub palette: IndexedPalette<'a>,
}

/// Packed samples and their palette. Dynamic palettes occupy the tail of
/// the same allocation. Static assets keep their original color table.
pub(super) struct AlignedIndex {
    pub storage: super::AlignedBytes,
    pub layout: IndexLayout,
    pub palette: Option<IndexedPalette<'static>>,
    pub plane_len: usize,
}

impl AlignedIndex {
    pub fn plane(&self) -> (&[u8], IndexPlane<'_>) {
        let (bytes, tail) = self.storage.as_slice().split_at(self.plane_len);
        let palette = self.palette.unwrap_or_else(|| {
            IndexedPalette::from_rgba_bytes(tail).expect("validated complete RGBA entries")
        });
        (
            bytes,
            IndexPlane {
                layout: self.layout,
                palette,
            },
        )
    }
}

impl<'a> IndexPlane<'a> {
    pub fn new(
        format: IndexedFormat,
        palette: IndexedPalette<'a>,
        stride: usize,
        logical: PlaneLayout,
        bytes: &[u8],
    ) -> Result<Self, RenderError> {
        if palette.len() != format.palette_len() {
            return Err(RenderError::InvalidTexture);
        }
        let layout = IndexLayout {
            format,
            stride,
            bit: 0,
        };
        if layout.minimum_bytes(logical.width(), logical.height())? > bytes.len() {
            return Err(RenderError::InvalidTexture);
        }
        Ok(Self { layout, palette })
    }
}

impl IndexLayout {
    pub fn minimum_bytes(self, width: u16, height: u16) -> Result<usize, RenderError> {
        let depth = self.format.bit_depth();
        let leading = u32::from(self.bit) / u32::from(depth);
        let row = self
            .format
            .minimum_stride(u32::from(width) + leading)
            .ok_or(RenderError::InvalidTexture)? as usize;
        if row > self.stride || height == 0 || width == 0 {
            return Err(RenderError::InvalidTexture);
        }
        self.stride
            .checked_mul(usize::from(height) - 1)
            .and_then(|prefix| prefix.checked_add(row))
            .ok_or(RenderError::InvalidTexture)
    }
}

impl ColorFormat {
    pub(crate) const fn as_mirx(self) -> mirx::image::ColorFormat {
        match self {
            Self::RGB565 => mirx::image::ColorFormat::RGB565,
            Self::RGB565Swapped => mirx::image::ColorFormat::RGB565Swapped,
            Self::RGB888 => mirx::image::ColorFormat::RGB888,
            Self::RGBA8888 => mirx::image::ColorFormat::RGBA8888,
            Self::BGRA8888 => mirx::image::ColorFormat::BGRA8888,
        }
    }

    pub(super) const fn sample_format(self) -> SampleFormat {
        SampleFormat::Direct(self)
    }
}

impl<'a> Texture<'a> {
    /// Borrows densely packed, MSB-first palette indices and a complete straight-alpha RGBA8888
    /// palette byte slice (`4 * (1 << format.bit_depth())` bytes).
    /// A new row starts on a byte boundary. Use `with_stride` for padded rows.
    pub fn from_indexed(
        bytes: &'a [u8],
        width: u16,
        height: u16,
        format: IndexedFormat,
        palette_rgba: &'a [u8],
    ) -> Result<Self, RenderError> {
        let palette =
            IndexedPalette::from_rgba_bytes(palette_rgba).ok_or(RenderError::InvalidTexture)?;
        let logical = PlaneLayout::packed(width, height, ColorFormat::RGBA8888)
            .map_err(|_| RenderError::InvalidTexture)?;
        let stride = format
            .minimum_stride(u32::from(width))
            .ok_or(RenderError::InvalidTexture)? as usize;
        let plane = IndexPlane::new(format, palette, stride, logical, bytes)?;
        Ok(Self::from_layout(
            TexBuf::Indexed(bytes, plane),
            logical,
            true,
        ))
    }

    pub(super) fn indexed_plane(&self) -> Option<(&[u8], IndexPlane<'_>)> {
        match &self.buf {
            TexBuf::Indexed(bytes, index) => Some((bytes, *index)),
            TexBuf::IndexedAligned(source) => Some(source.plane()),
            _ => None,
        }
    }

    /// Physical encoding of a source sample, including packed palette indices.
    pub fn sample_format(&self) -> SampleFormat {
        match &self.buf {
            TexBuf::Mapped(source) => source.sample_format(),
            TexBuf::Decoded(source) => source.sample_format(),
            TexBuf::RepalettedDecoded(source, _) => source.sample_format(),
            _ => self.indexed_plane().map_or_else(
                || self.format.sample_format(),
                |(_, index)| SampleFormat::Indexed(index.layout.format),
            ),
        }
    }

    /// Indexed format when this texture stores packed palette indices.
    pub fn indexed_format(&self) -> Option<IndexedFormat> {
        self.sample_format().indexed()
    }

    /// The immutable palette used to interpret this texture's packed indices.
    pub fn indexed_palette(&self) -> Option<IndexedPalette<'_>> {
        match &self.buf {
            TexBuf::Mapped(source) => source.indexed_palette(),
            TexBuf::Decoded(source) => source.indexed_palette(),
            TexBuf::RepalettedDecoded(_, palette) => Some(*palette),
            _ => self.indexed_plane().map(|(_, index)| index.palette),
        }
    }

    /// Returns a zero-copy, zero-allocation borrowed texture view sharing this indexed
    /// texture's packed samples with a caller-supplied [`IndexedPalette`].
    ///
    /// Supports borrowed, owned/aligned, mapped, and decoded indexed textures.
    /// Fails with [`RenderError::InvalidTexture`] if this texture is not indexed or
    /// `palette.len()` does not match `format.palette_len()`.
    pub fn repaletted<'p>(
        &'p self,
        palette: IndexedPalette<'p>,
    ) -> Result<Texture<'p>, RenderError> {
        let logical = PlaneLayout::packed(self.width, self.height, ColorFormat::RGBA8888)
            .map_err(|_| RenderError::InvalidTexture)?;
        let buf = match &self.buf {
            TexBuf::Indexed(bytes, plane) => {
                if palette.len() != plane.layout.format.palette_len() {
                    return Err(RenderError::InvalidTexture);
                }
                TexBuf::Indexed(
                    bytes,
                    IndexPlane {
                        layout: plane.layout,
                        palette,
                    },
                )
            }
            TexBuf::IndexedAligned(source) => {
                let (bytes, plane) = source.plane();
                if palette.len() != plane.layout.format.palette_len() {
                    return Err(RenderError::InvalidTexture);
                }
                TexBuf::Indexed(
                    bytes,
                    IndexPlane {
                        layout: plane.layout,
                        palette,
                    },
                )
            }
            TexBuf::Mapped(source) => {
                let (bytes, plane) = source.indexed_plane().ok_or(RenderError::InvalidTexture)?;
                if palette.len() != plane.layout.format.palette_len() {
                    return Err(RenderError::InvalidTexture);
                }
                TexBuf::Indexed(
                    bytes,
                    IndexPlane {
                        layout: plane.layout,
                        palette,
                    },
                )
            }
            TexBuf::Decoded(source) => {
                let format = source
                    .sample_format()
                    .indexed()
                    .ok_or(RenderError::InvalidTexture)?;
                if palette.len() != format.palette_len() {
                    return Err(RenderError::InvalidTexture);
                }
                TexBuf::RepalettedDecoded(source, palette)
            }
            TexBuf::RepalettedDecoded(source, _) => {
                let format = source
                    .sample_format()
                    .indexed()
                    .ok_or(RenderError::InvalidTexture)?;
                if palette.len() != format.palette_len() {
                    return Err(RenderError::InvalidTexture);
                }
                TexBuf::RepalettedDecoded(source, palette)
            }
            _ => return Err(RenderError::InvalidTexture),
        };
        let mut view = Texture::from_layout(buf, logical, true);
        view.alpha_mode = self.alpha_mode;
        Ok(view)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/texture/indexed.rs"]
mod tests;
