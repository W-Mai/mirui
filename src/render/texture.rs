use super::renderer::{RenderError, RenderResource};
use super::scratch::PlaneLayout;
use crate::core::cache::HasSize;

fn state_error(error: crate::core::threading::AccessError) -> RenderError {
    use crate::core::threading::AccessError;
    match error {
        AccessError::Reentrant => RenderError::InvalidScope,
        AccessError::Busy => {
            #[cfg(feature = "sync")]
            {
                RenderError::ResourcePending
            }
            #[cfg(not(feature = "sync"))]
            {
                RenderError::InvalidScope
            }
        }
        #[cfg(feature = "sync")]
        AccessError::Capacity => RenderError::ResourceLimit(RenderResource::Texture),
    }
}

/// Single-source capability gate: retained texture upload caches are only used
/// by GPU backends and the wasm32 WebCanvas backend (matching `backends/mod.rs`).
macro_rules! if_texture_upload_cache {
    ($($item:item)*) => {
        $(
            #[cfg(any(
                feature = "sdl-gpu",
                feature = "wgpu",
                all(feature = "web-canvas", target_arch = "wasm32"),
            ))]
            $item
        )*
    };
}

macro_rules! if_not_texture_upload_cache {
    ($($item:item)*) => {
        $(
            #[cfg(not(any(
                feature = "sdl-gpu",
                feature = "wgpu",
                all(feature = "web-canvas", target_arch = "wasm32"),
            )))]
            $item
        )*
    };
}

macro_rules! if_texture_upload_cache_or_test {
    ($($item:item)*) => {
        $(
            #[cfg(any(
                feature = "sdl-gpu",
                feature = "wgpu",
                all(feature = "web-canvas", target_arch = "wasm32"),
                test,
            ))]
            $item
        )*
    };
}

/// Single-source capability gate: RGBA8 upload conversion is only used by
/// `wgpu`, the wasm32 `web-canvas` backend, and unit tests.
macro_rules! if_rgba8_upload {
    ($($item:item)*) => {
        $(
            #[cfg(any(
                feature = "wgpu",
                all(feature = "web-canvas", target_arch = "wasm32"),
                test,
            ))]
            $item
        )*
    };
}

mod access;
if_texture_upload_cache_or_test! {
    mod coverage;
}
mod decoded;
mod identity;
mod indexed;
mod native;
mod pixel_cache;
pub(crate) mod pixels;
mod region;
mod source;
#[cfg(test)]
#[path = "../../tests/unit/render/texture/thread_tests.rs"]
mod thread_tests;
pub(crate) use source::SourceMirxLoader;
mod upload;
pub use access::{TexturePixels, TexturePixelsMut};
pub use indexed::{IndexedFormat, IndexedPalette, SampleFormat};
pub use mirx::image::Region;
pub use region::TextureRegion;

if_texture_upload_cache! {
    mod cache_key;
    pub(crate) use cache_key::TextureKey;
    pub(crate) use coverage::UploadCoverage;
}
use crate::types::{Color, Fixed, Rect};
#[cfg(test)]
use alloc::borrow::Cow;
use alloc::vec::Vec;

/// Owned byte storage whose visible start satisfies a requested alignment.
///
/// The backing allocation is over-sized once and never resized, so the aligned
/// view remains stable for the lifetime of the value without custom allocation.
#[derive(Debug)]
pub struct AlignedBytes {
    storage: Vec<u8>,
    start: usize,
    len: usize,
    alignment: usize,
}

impl AlignedBytes {
    /// Allocates zero-filled storage with the requested base alignment.
    pub fn zeroed(len: usize, alignment: usize) -> Option<Self> {
        if alignment == 0 || !alignment.is_power_of_two() {
            return None;
        }
        let storage_len = len.checked_add(alignment - 1)?;
        let mut storage = Vec::new();
        storage.try_reserve_exact(storage_len).ok()?;
        storage.resize(storage_len, 0);
        let address = storage.as_ptr() as usize;
        let aligned = address.checked_add(alignment - 1)? & !(alignment - 1);
        Some(Self {
            storage,
            start: aligned - address,
            len,
            alignment,
        })
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.storage[self.start..self.start + self.len]
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.storage[self.start..self.start + self.len]
    }

    pub const fn alignment(&self) -> usize {
        self.alignment
    }

    pub(crate) fn capacity(&self) -> usize {
        self.storage.capacity()
    }
}

impl AsRef<[u8]> for AlignedBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsMut<[u8]> for AlignedBytes {
    fn as_mut(&mut self) -> &mut [u8] {
        self.as_mut_slice()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    RGB565,
    RGB565Swapped,
    RGB888,
    RGBA8888,
    BGRA8888,
}

impl ColorFormat {
    #[inline(always)]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::RGB565 | Self::RGB565Swapped => 2,
            Self::RGB888 => 3,
            Self::RGBA8888 | Self::BGRA8888 => 4,
        }
    }

    /// Pack a [`Color`] into the little-endian byte layout of this format.
    /// Returns the packed bytes in a u32 (LSB-first for 2-byte formats).
    pub fn pack(self, color: &Color) -> u32 {
        match self {
            Self::RGBA8888 => {
                (color.r as u32)
                    | ((color.g as u32) << 8)
                    | ((color.b as u32) << 16)
                    | ((color.a as u32) << 24)
            }
            Self::BGRA8888 => {
                (color.b as u32)
                    | ((color.g as u32) << 8)
                    | ((color.r as u32) << 16)
                    | ((color.a as u32) << 24)
            }
            Self::RGB888 => (color.r as u32) | ((color.g as u32) << 8) | ((color.b as u32) << 16),
            Self::RGB565 => {
                let px = ((color.r as u16 >> 3) << 11)
                    | ((color.g as u16 >> 2) << 5)
                    | (color.b as u16 >> 3);
                px as u32
            }
            Self::RGB565Swapped => {
                let px = ((color.r as u16 >> 3) << 11)
                    | ((color.g as u16 >> 2) << 5)
                    | (color.b as u16 >> 3);
                ((px >> 8) as u32) | (((px & 0xFF) as u32) << 8)
            }
        }
    }
}

enum TexBuf<'a> {
    Ref(&'a [u8]),
    Indexed(&'a [u8], indexed::IndexPlane<'a>),
    IndexedAligned(alloc::boxed::Box<indexed::AlignedIndex>),
    RepalettedDecoded(&'a decoded::DecodedTexture, indexed::IndexedPalette<'a>),
    Mut(&'a mut [u8]),
    Owned(Vec<u8>),
    BudgetedOwned {
        bytes: Vec<u8>,
        _allocation: crate::render::budget::Allocation,
    },
    Aligned(AlignedBytes),
    Shared(SharedTexturePixels),
    Native(alloc::boxed::Box<native::NativeTexture>),
    Mapped(alloc::boxed::Box<source::MappedTexture>),
    Decoded(alloc::boxed::Box<decoded::DecodedTexture>),
}

impl TexBuf<'_> {
    fn cpu_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Ref(s) => Some(s),
            Self::Mut(s) => Some(s),
            Self::Owned(v) | Self::BudgetedOwned { bytes: v, .. } => Some(v),
            Self::Aligned(v) => Some(v.as_slice()),
            Self::Native(_)
            | Self::Decoded(_)
            | Self::RepalettedDecoded(..)
            | Self::Indexed(..)
            | Self::IndexedAligned(_)
            | Self::Shared(_) => None,
            Self::Mapped(source) => source.pixels(),
        }
    }

    #[cfg(test)]
    fn as_slice(&self) -> &[u8] {
        self.cpu_bytes().expect("CPU test storage")
    }
}

/// Destination buffer interpretation for blend writes.
///
/// `Opaque` is the framebuffer path: `dst.a` is written as 255 on
/// every pixel (ignoring whatever alpha the source carried). `Blend`
/// is the alpha-aware path used when the destination buffer's alpha
/// channel matters downstream — `dst.a` accumulates via
/// non-premultiplied source-over so a sampler reading the buffer's
/// alpha sees a correct silhouette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlphaMode {
    #[default]
    Opaque,
    Blend,
}

/// Composites straight RGB over a straight RGBA destination. `alpha` is the effective source alpha, including any opacity or coverage already applied to `source.a`.
#[inline(always)]
pub fn blend_straight_source_over(source: &Color, destination: &Color, alpha: u8) -> Color {
    if alpha == 0 {
        return *destination;
    }
    if alpha == 255 {
        return Color { a: 255, ..*source };
    }
    let source_alpha = u32::from(alpha);
    let inverse = 255 - source_alpha;
    let destination_alpha = u32::from(destination.a);
    let denominator = source_alpha * 255 + destination_alpha * inverse;
    let channel = |source: u8, destination: u8| {
        ((u32::from(source) * source_alpha * 255
            + u32::from(destination) * destination_alpha * inverse
            + denominator / 2)
            / denominator) as u8
    };
    Color {
        r: channel(source.r, destination.r),
        g: channel(source.g, destination.g),
        b: channel(source.b, destination.b),
        a: ((denominator + 127) / 255) as u8,
    }
}

/// Pixel storage sampled with nearest-neighbor filtering when blitted.
/// Glyph coverage and SDF atlases use their own interpolating samplers.
///
/// Pixel constructors return [`RenderError::InvalidTexture`] for empty dimensions, overflowing layouts, or insufficient storage. [`Texture::owned`] reports allocation failure as [`RenderError::ResourceLimit`].
///
/// A texture is not implicitly duplicated. Cache handles can share an existing resource; a snapshot owns an explicit pixel copy.
/// Native storage prepares CPU pixels through [`Texture::read_pixels`]. With the `sync` feature, textures, pixel guards and their cache value handles support `Send + Sync` while preserving their borrowed lifetimes. Thread-bound native reads still require their creating thread; closing that owner invalidates native access but preserves prepared CPU regions. CPU constructors do not allocate native storage or readback caches. Without `sync`, textures retain local ownership.
///
/// ```compile_fail,E0277
/// use mirui::render::texture::Texture;
/// fn requires_clone<T: Clone>() {}
/// requires_clone::<Texture<'static>>();
/// ```
pub struct Texture<'a> {
    buf: TexBuf<'a>,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) format: ColorFormat,
    pub(crate) stride: usize,
    pub alpha_mode: AlphaMode,
    /// Increment when reusing a buffer with new pixels and retaining GPU upload caching.
    /// Borrowed and mutable constructors bypass the cache until a revision is supplied.
    pub cache_revision: u64,
    /// Bypass GPU-side upload caches keyed by source identity and revision.
    pub transient: bool,
}

impl HasSize for Texture<'_> {
    fn cache_size(&self) -> usize {
        match &self.buf {
            TexBuf::Ref(bytes) => bytes.len(),
            TexBuf::Indexed(bytes, plane) => bytes.len() + plane.palette.as_bytes().len(),
            TexBuf::IndexedAligned(source) => {
                source.storage.storage.capacity()
                    + source.palette.map_or(0, |table| table.as_bytes().len())
                    + core::mem::size_of_val(&**source)
            }
            TexBuf::Mut(bytes) => bytes.len(),
            TexBuf::Owned(bytes) | TexBuf::BudgetedOwned { bytes, .. } => bytes.capacity(),
            TexBuf::Aligned(bytes) => bytes.storage.capacity(),
            TexBuf::Shared(bytes) => bytes.0.capacity,
            TexBuf::Native(native) => native.cache_size(),
            TexBuf::Mapped(source) => source.cache_size(),
            TexBuf::Decoded(source) => source.cache_size(),
            TexBuf::RepalettedDecoded(source, palette) => {
                source.cache_size() + palette.as_bytes().len()
            }
        }
    }
}

/// Owned pixels shared between a texture and its producer.
#[derive(Clone)]
pub struct SharedTexturePixels(crate::core::threading::Shared<SharedPixelsStorage>);

struct SharedPixelsStorage {
    bytes: crate::core::threading::State<crate::core::cache::Handle<AlignedBytes>>,
    len: usize,
    capacity: usize,
}

impl SharedTexturePixels {
    /// Takes ownership of an aligned pixel buffer.
    pub fn new(bytes: AlignedBytes) -> Self {
        Self(crate::core::threading::Shared::new(SharedPixelsStorage {
            len: bytes.len,
            capacity: bytes.storage.capacity(),
            bytes: crate::core::threading::State::new(crate::core::cache::Handle::new(bytes)),
        }))
    }

    /// Updates pixels when no read guards retain them.
    pub fn update<R>(&self, write: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        let mut bytes = self.0.bytes.try_take().ok()?;
        Some(write(bytes.get_mut()?.as_mut_slice()))
    }
}

impl Texture<'static> {
    /// Displays shared CPU pixels whose producer can update them between renders.
    ///
    /// Pixel guards prevent concurrent writes, and uploads bypass the GPU cache.
    pub fn from_shared_pixels(
        bytes: SharedTexturePixels,
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        let layout = Self::checked_layout(bytes.0.len, width, height, format)?;
        Ok(Self::from_layout(TexBuf::Shared(bytes), layout, true))
    }

    /// Checks whether a texture still displays the producer's pixel buffer.
    pub fn uses_shared_pixels(&self, bytes: &SharedTexturePixels) -> bool {
        matches!(&self.buf, TexBuf::Shared(source)
            if crate::core::threading::Shared::ptr_eq(&source.0, &bytes.0))
    }

    pub(crate) const fn expect_static(
        buf: &'static [u8],
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Self {
        let layout = match Self::checked_layout(buf.len(), width, height, format) {
            Ok(layout) => layout,
            Err(_) => panic!("invalid static texture layout"),
        };
        Self::from_layout(TexBuf::Ref(buf), layout, false)
    }

    /// Cacheable pixels with static storage.
    pub const fn from_static(
        buf: &'static [u8],
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        let layout = match Self::checked_layout(buf.len(), width, height, format) {
            Ok(layout) => layout,
            Err(error) => return Err(error),
        };
        Ok(Self::from_layout(TexBuf::Ref(buf), layout, false))
    }
}

impl<'a> Texture<'a> {
    pub(super) fn from_plane(plane: &'a mut crate::render::scratch::AlignedPlane<'_>) -> Self {
        let layout = plane.layout();
        Self::from_layout(TexBuf::Mut(plane.bytes_mut()), layout, true)
    }

    /// Mutable pixels; GPU uploads bypass pointer-keyed caches by default.
    pub fn new(
        buf: &'a mut [u8],
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        let layout = Self::checked_layout(buf.len(), width, height, format)?;
        Ok(Self::from_layout(TexBuf::Mut(buf), layout, true))
    }

    /// Borrowed pixels; GPU uploads bypass pointer-keyed caches by default.
    pub fn from_ref(
        buf: &'a [u8],
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        let layout = Self::checked_layout(buf.len(), width, height, format)?;
        Ok(Self::from_layout(TexBuf::Ref(buf), layout, true))
    }
}

impl Texture<'static> {
    pub(crate) fn with_allocation(mut self, allocation: crate::render::budget::Allocation) -> Self {
        let TexBuf::Owned(bytes) = self.buf else {
            panic!("output allocation requires owned CPU pixels");
        };
        assert_eq!(allocation.bytes(), bytes.capacity());
        self.buf = TexBuf::BudgetedOwned {
            bytes,
            _allocation: allocation,
        };
        self
    }

    /// Owned mutable pixels; GPU uploads bypass pointer-keyed caches by default.
    pub fn owned(width: u16, height: u16, format: ColorFormat) -> Result<Self, RenderError> {
        let layout =
            PlaneLayout::packed(width, height, format).map_err(|_| RenderError::InvalidTexture)?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(layout.required_bytes())
            .map_err(|_| RenderError::ResourceLimit(RenderResource::Texture))?;
        buf.resize(layout.required_bytes(), 0);
        Ok(Self::from_layout(TexBuf::Owned(buf), layout, true))
    }

    /// Take ownership of packed pixel bytes without copying them.
    pub fn from_vec(
        buf: Vec<u8>,
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        let layout = Self::checked_layout(buf.len(), width, height, format)?;
        Ok(Self::from_layout(TexBuf::Owned(buf), layout, true))
    }

    /// Reclaim the owned byte buffer from a transient owned texture for pooling.
    pub(crate) fn into_owned_vec(self) -> Option<Vec<u8>> {
        match self.buf {
            TexBuf::Owned(buf) => Some(buf),
            _ => None,
        }
    }
}

impl<'a> Texture<'a> {
    const fn checked_layout(
        len: usize,
        width: u16,
        height: u16,
        format: ColorFormat,
    ) -> Result<PlaneLayout, RenderError> {
        let layout = match PlaneLayout::packed(width, height, format) {
            Ok(layout) => layout,
            Err(_) => return Err(RenderError::InvalidTexture),
        };
        if len < layout.minimum_bytes() {
            return Err(RenderError::InvalidTexture);
        }
        Ok(layout)
    }

    const fn from_layout(buf: TexBuf<'a>, layout: PlaneLayout, transient: bool) -> Self {
        Self {
            buf,
            width: layout.width(),
            height: layout.height(),
            format: layout.format(),
            stride: layout.stride_bytes(),
            alpha_mode: AlphaMode::Opaque,
            cache_revision: 0,
            transient,
        }
    }

    pub fn with_transient(mut self, transient: bool) -> Self {
        self.transient = transient;
        self
    }

    /// Opt into GPU upload caching with an explicit content revision.
    pub fn with_cache_revision(mut self, revision: u64) -> Self {
        self.cache_revision = revision;
        self.transient = false;
        self
    }

    pub(crate) fn valid_storage(&self) -> bool {
        self.pixel_layout().is_ok()
    }

    /// Resolve an optional texel sub-rectangle against this texture's dimensions,
    /// defaulting to `(0, 0, width, height)` when `None`.
    #[inline]
    pub fn resolve_src_rect(&self, src_rect: Option<Rect>) -> Rect {
        src_rect.unwrap_or_else(|| Rect::new(0, 0, self.width, self.height))
    }

    /// Resolve and validate an optional texel sub-rectangle against this texture's
    /// dimensions, returning [`RenderError::InvalidGeometry`] when empty or out of bounds.
    #[inline]
    pub fn validate_src_rect(&self, src_rect: Option<Rect>) -> Result<Rect, RenderError> {
        match src_rect {
            None => {
                if self.width == 0 || self.height == 0 {
                    return Err(RenderError::InvalidGeometry);
                }
                Ok(Rect::new(0, 0, self.width, self.height))
            }
            Some(src) => {
                let (sx0, sy0, sx1, sy1) = src.pixel_bounds();
                if src.w <= Fixed::ZERO
                    || src.h <= Fixed::ZERO
                    || sx0 < 0
                    || sy0 < 0
                    || sx1 <= sx0
                    || sy1 <= sy0
                    || sx1 > i32::from(self.width)
                    || sy1 > i32::from(self.height)
                {
                    return Err(RenderError::InvalidGeometry);
                }
                Ok(src)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirxLoadError {
    Texture(RenderError),
    Read(mirx::reader::ReadError),
    Image(mirx::image::ImageReadError),
    Surface(mirx::image::ImageEncodeError),
    Plan(mirx::image::SurfacePlanError),
    Groups(mirx::image::EncodedImageError),
    Request(mirx::image::DecodeRequestError),
    Decode(mirx::image::DecodeError),
    Copy(mirx::image::SurfaceCopyError),
    /// Format mirx writes but mirui can't render (alpha-only, luma, RGB565A8).
    UnsupportedFormat(mirx::image::ColorFormat),
    /// The decoded surface requires more than one physical plane.
    UnsupportedLayout(mirx::image::SampleLayout),
    /// Parsed OK but no IMAGE chunk (e.g. VECTOR-only file).
    NoImageChunk,
    /// `width` or `height` exceeds `u16`.
    DimensionOverflow,
    /// The aligned output or workspace allocation size overflowed `usize`.
    AllocationSizeOverflow,
    /// The decode buffers would exceed the configured memory limit.
    MemoryLimit,
    /// The requested output or workspace must be supplied by the caller.
    ExternalMemoryRequired,
}

impl From<mirx::reader::ReadError> for MirxLoadError {
    fn from(err: mirx::reader::ReadError) -> Self {
        MirxLoadError::Read(err)
    }
}

impl From<mirx::image::ImageReadError> for MirxLoadError {
    fn from(err: mirx::image::ImageReadError) -> Self {
        MirxLoadError::Image(err)
    }
}

impl From<mirx::image::ImageEncodeError> for MirxLoadError {
    fn from(err: mirx::image::ImageEncodeError) -> Self {
        MirxLoadError::Surface(err)
    }
}

impl From<mirx::image::SurfacePlanError> for MirxLoadError {
    fn from(err: mirx::image::SurfacePlanError) -> Self {
        MirxLoadError::Plan(err)
    }
}

impl From<mirx::image::EncodedImageError> for MirxLoadError {
    fn from(err: mirx::image::EncodedImageError) -> Self {
        MirxLoadError::Groups(err)
    }
}

impl From<mirx::image::DecodeRequestError> for MirxLoadError {
    fn from(err: mirx::image::DecodeRequestError) -> Self {
        MirxLoadError::Request(err)
    }
}

impl From<mirx::image::DecodeError> for MirxLoadError {
    fn from(err: mirx::image::DecodeError) -> Self {
        MirxLoadError::Decode(err)
    }
}

impl From<mirx::image::SurfaceCopyError> for MirxLoadError {
    fn from(err: mirx::image::SurfaceCopyError) -> Self {
        MirxLoadError::Copy(err)
    }
}

impl From<core::num::TryFromIntError> for MirxLoadError {
    fn from(_: core::num::TryFromIntError) -> Self {
        MirxLoadError::DimensionOverflow
    }
}

impl core::fmt::Display for MirxLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Texture(err) => write!(f, "mirx texture storage is invalid: {err:?}"),
            Self::Read(err) => write!(f, "mirx read failed: {err}"),
            Self::Image(err) => write!(f, "mirx image metadata is invalid: {err}"),
            Self::Surface(err) => write!(f, "mirx flat surface is invalid: {err}"),
            Self::Plan(err) => write!(f, "mirx output layout is invalid: {err}"),
            Self::Groups(err) => write!(f, "mirx image groups are invalid: {err}"),
            Self::Request(err) => write!(f, "mirx decode request is unsupported: {err}"),
            Self::Decode(err) => write!(f, "mirx image decode failed: {err}"),
            Self::Copy(err) => write!(f, "mirx image transfer failed: {err}"),
            Self::UnsupportedFormat(fmt) => write!(f, "mirx format {fmt:?} not supported by mirui"),
            Self::UnsupportedLayout(layout) => {
                write!(f, "mirx sample layout {layout:?} not supported by mirui")
            }
            Self::NoImageChunk => f.write_str("mirx file has no IMAGE chunk"),
            Self::DimensionOverflow => f.write_str("mirx image dimensions exceed u16"),
            Self::AllocationSizeOverflow => f.write_str("mirx decode allocation size overflow"),
            Self::MemoryLimit => f.write_str("mirx decode exceeds the memory limit"),
            Self::ExternalMemoryRequired => {
                f.write_str("mirx output or workspace requires caller-owned memory")
            }
        }
    }
}

impl core::error::Error for MirxLoadError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Read(err) => Some(err),
            Self::Image(err) => Some(err),
            Self::Surface(err) => Some(err),
            Self::Plan(err) => Some(err),
            Self::Groups(err) => Some(err),
            Self::Request(err) => Some(err),
            Self::Decode(err) => Some(err),
            Self::Copy(err) => Some(err),
            Self::Texture(_)
            | Self::UnsupportedFormat(_)
            | Self::UnsupportedLayout(_)
            | Self::NoImageChunk
            | Self::DimensionOverflow
            | Self::AllocationSizeOverflow
            | Self::MemoryLimit
            | Self::ExternalMemoryRequired => None,
        }
    }
}

pub(super) enum SurfaceTextureError {
    UnsupportedFormat(mirx::image::ColorFormat),
    UnsupportedLayout(mirx::image::SampleLayout),
    DimensionOverflow,
    Texture(RenderError),
}

impl From<core::num::TryFromIntError> for SurfaceTextureError {
    fn from(_: core::num::TryFromIntError) -> Self {
        Self::DimensionOverflow
    }
}

impl From<SurfaceTextureError> for MirxLoadError {
    fn from(error: SurfaceTextureError) -> Self {
        match error {
            SurfaceTextureError::UnsupportedFormat(format) => Self::UnsupportedFormat(format),
            SurfaceTextureError::UnsupportedLayout(layout) => Self::UnsupportedLayout(layout),
            SurfaceTextureError::DimensionOverflow => Self::DimensionOverflow,
            SurfaceTextureError::Texture(error) => Self::Texture(error),
        }
    }
}

pub(super) fn map_mirx_format(
    fmt: mirx::image::ColorFormat,
) -> Result<ColorFormat, SurfaceTextureError> {
    match fmt {
        mirx::image::ColorFormat::RGB565 => Ok(ColorFormat::RGB565),
        mirx::image::ColorFormat::RGB565Swapped => Ok(ColorFormat::RGB565Swapped),
        mirx::image::ColorFormat::RGB888 => Ok(ColorFormat::RGB888),
        // XRGB and RGBA share byte layout; opaque-vs-blend lives in AlphaMode.
        mirx::image::ColorFormat::XRGB8888 | mirx::image::ColorFormat::RGBA8888 => {
            Ok(ColorFormat::RGBA8888)
        }
        mirx::image::ColorFormat::BGRA8888 => Ok(ColorFormat::BGRA8888),
        indexed if indexed.indexed_bit_depth().is_some() => Ok(ColorFormat::RGBA8888),
        other => Err(SurfaceTextureError::UnsupportedFormat(other)),
    }
}

/// Decode execution, memory placement, physical layout, and limits for MIRX raster assets.
#[mirui::native(opaque)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MirxDecodeOptions {
    memory_limit: usize,
    request: mirx::image::DecodeRequest,
    limits: mirx::reader::PayloadLimits,
}

#[mirui::native]
impl MirxDecodeOptions {
    /// Creates decode options using target-appropriate payload limits
    /// (`PayloadLimits::HOST` with `std`, `PayloadLimits::EMBEDDED` on `no_std`).
    pub const fn new() -> Self {
        Self {
            memory_limit: usize::MAX,
            request: mirx::image::DecodeRequest::new(mirx::image::SurfaceRequirements::new()),
            limits: crate::render::mirx::default_payload_limits(),
        }
    }

    /// Creates decode options pinned to [`mirx::reader::PayloadLimits::EMBEDDED`].
    pub const fn embedded() -> Self {
        Self {
            memory_limit: usize::MAX,
            request: mirx::image::DecodeRequest::new(mirx::image::SurfaceRequirements::new()),
            limits: mirx::reader::PayloadLimits::EMBEDDED,
        }
    }

    /// Creates decode options pinned to [`mirx::reader::PayloadLimits::HOST`].
    pub const fn host() -> Self {
        Self {
            memory_limit: usize::MAX,
            request: mirx::image::DecodeRequest::new(mirx::image::SurfaceRequirements::new()),
            limits: mirx::reader::PayloadLimits::HOST,
        }
    }

    /// Bounds the heap buffers used together by an owned decode, including
    /// alignment, group slots, workspace, backup, and any retained color table.
    #[native(skip)]
    pub const fn with_memory_limit(mut self, bytes: usize) -> Self {
        self.memory_limit = bytes;
        self
    }

    pub const fn with_limits(mut self, limits: &mirx::reader::PayloadLimits) -> Self {
        self.limits = *limits;
        self
    }

    pub const fn with_requirements(
        mut self,
        requirements: mirx::image::SurfaceRequirements,
    ) -> Self {
        self.request = self.request.with_requirements(requirements);
        self
    }

    pub const fn with_request(mut self, request: mirx::image::DecodeRequest) -> Self {
        self.request = request;
        self
    }

    #[native(skip)]
    pub const fn memory_limit(self) -> usize {
        self.memory_limit
    }

    pub const fn requirements(self) -> mirx::image::SurfaceRequirements {
        self.request.requirements()
    }

    pub const fn decode_request(self) -> mirx::image::DecodeRequest {
        self.request
    }

    pub const fn limits(self) -> mirx::reader::PayloadLimits {
        self.limits
    }
}

#[mirui::native]
impl Default for MirxDecodeOptions {
    fn default() -> Self {
        Self::new()
    }
}

// Boxing the encoded plan would make the explicit caller-owned planning path
// allocate. This value is constructed once per load and never lives per frame.
#[allow(clippy::large_enum_variant)]
enum TexturePlanInner<'source, 'groups> {
    Raw(mirx::image::SurfaceView<'source>),
    RawRegion {
        source: mirx::image::SurfaceView<'source>,
        region: mirx::image::RegionMemoryPlan,
    },
    Encoded(mirx::image::ImageDecodePlan<'source, 'groups>),
}

/// Preflighted MIRX texture decode with exact caller-buffer requirements.
///
/// Group slots, encoded bytes, output, and codec workspace all remain owned by
/// the caller. Planning validates the complete selected image before output is
/// touched and retains the decode request for cache maintenance at the adapter
/// boundary.
pub struct TexturePlan<'source, 'groups> {
    inner: TexturePlanInner<'source, 'groups>,
    memory: mirx::image::SurfaceMemoryPlan,
    request: mirx::image::DecodeRequest,
    input_alignment: mirx::types::ByteAlignment,
    input_addresses_aligned: bool,
}

impl TexturePlan<'_, '_> {
    pub const fn output_requirements(&self) -> mirx::image::BufferRequirements {
        self.memory.buffer_requirements()
    }

    pub const fn workspace_requirements(&self) -> mirx::image::BufferRequirements {
        match self.inner {
            TexturePlanInner::Raw(_) | TexturePlanInner::RawRegion { .. } => {
                mirx::image::BufferRequirements::zero(self.request.workspace_alignment())
            }
            TexturePlanInner::Encoded(plan) => plan.workspace_requirements(),
        }
    }

    pub const fn output_len(&self) -> usize {
        self.output_requirements().byte_len()
    }

    pub const fn output_alignment(&self) -> mirx::types::ByteAlignment {
        self.output_requirements().base_alignment()
    }

    pub const fn workspace_len(&self) -> usize {
        self.workspace_requirements().byte_len()
    }

    pub const fn workspace_alignment(&self) -> mirx::types::ByteAlignment {
        self.workspace_requirements().base_alignment()
    }

    pub const fn input_alignment(&self) -> mirx::types::ByteAlignment {
        self.input_alignment
    }

    pub const fn input_addresses_are_aligned(&self) -> bool {
        self.input_addresses_aligned
    }

    pub const fn decode_request(&self) -> mirx::image::DecodeRequest {
        self.request
    }

    pub const fn input_sync(&self) -> mirx::image::CacheSync {
        self.request.input_sync()
    }

    pub const fn output_sync(&self) -> mirx::image::CacheSync {
        self.request.output_sync()
    }

    pub const fn memory_plan(&self) -> mirx::image::SurfaceMemoryPlan {
        self.memory
    }
}

impl<'source, 'groups> TexturePlan<'source, 'groups> {
    /// Reconstructs the preflighted texture into caller-owned storage.
    pub fn decode_into<'output>(
        self,
        output: &'output mut [u8],
        workspace: &mut [u8],
    ) -> Result<Texture<'output>, MirxLoadError>
    where
        'source: 'output,
    {
        let surface = match self.inner {
            TexturePlanInner::Raw(source) => source.copy_into(output, self.memory)?,
            TexturePlanInner::RawRegion { source, region } => {
                source.copy_region_into(output, region)?
            }
            TexturePlanInner::Encoded(plan) => plan.decode_into(output, workspace)?,
        };
        Ok(texture_from_surface(surface)?)
    }
}

fn open_mirx_image<'a>(
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<mirx::image::ImageView<'a>, MirxLoadError> {
    let options = mirx::reader::ReadOptions::new().with_payload_limits(limits);
    let reader = mirx::Reader::open_for::<mirx::image::ImageView<'_>>(bytes, &options)?;
    reader
        .open_primary::<mirx::image::ImageView<'_>>(limits)?
        .ok_or(MirxLoadError::NoImageChunk)
}

pub(super) fn texture_from_plan<'a>(
    memory: mirx::image::SurfaceMemoryPlan,
    bytes: &'a [u8],
    color_table: Option<mirx::palette::ColorTableView<'a>>,
) -> Result<Texture<'a>, SurfaceTextureError> {
    let descriptor = memory.surface();
    if descriptor.plane_count() != 1 {
        return Err(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ));
    }
    let source_format =
        descriptor
            .sample_layout()
            .color_format()
            .ok_or(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ))?;
    let format = map_mirx_format(source_format)?;
    let plane = memory
        .plane(0)
        .ok_or(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ))?;
    let plane_bytes = plane
        .bytes(bytes)
        .ok_or(SurfaceTextureError::Texture(RenderError::InvalidTexture))?;
    if let Some(indexed_format) = IndexedFormat::from_mirx(source_format) {
        if plane.flags().bits() != 0 {
            return Err(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ));
        }
        let logical = PlaneLayout::packed(
            descriptor.width().try_into()?,
            descriptor.height().try_into()?,
            format,
        )
        .map_err(|_| SurfaceTextureError::Texture(RenderError::InvalidTexture))?;
        let palette = color_table.ok_or(SurfaceTextureError::UnsupportedFormat(source_format))?;
        let index = indexed::IndexPlane::new(
            indexed_format,
            IndexedPalette::from_mirx(palette),
            plane.stride() as usize,
            logical,
            plane_bytes,
        )
        .map_err(SurfaceTextureError::Texture)?;
        return Ok(Texture::from_layout(
            TexBuf::Indexed(plane_bytes, index),
            logical,
            true,
        ));
    }
    Texture::from_ref(
        plane_bytes,
        descriptor.width().try_into()?,
        descriptor.height().try_into()?,
        format,
    )
    .and_then(|texture| texture.with_stride(plane.stride() as usize))
    .map_err(SurfaceTextureError::Texture)
}

pub(super) fn texture_from_surface(
    surface: mirx::image::SurfaceView<'_>,
) -> Result<Texture<'_>, SurfaceTextureError> {
    let descriptor = surface.surface();
    if descriptor.plane_count() != 1 {
        return Err(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ));
    }
    let source_format =
        descriptor
            .sample_layout()
            .color_format()
            .ok_or(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ))?;
    let format = map_mirx_format(source_format)?;
    let plane = surface
        .plane(0)
        .ok_or(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ))?;
    if let Some(indexed_format) = IndexedFormat::from_mirx(source_format) {
        if plane.memory().flags().bits() != 0 {
            return Err(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ));
        }
        let logical = PlaneLayout::packed(
            descriptor.width().try_into()?,
            descriptor.height().try_into()?,
            format,
        )
        .map_err(|_| SurfaceTextureError::Texture(RenderError::InvalidTexture))?;
        let palette = surface
            .color_table()
            .ok_or(SurfaceTextureError::UnsupportedFormat(source_format))?;
        let index = indexed::IndexPlane::new(
            indexed_format,
            IndexedPalette::from_mirx(palette),
            plane.memory().stride() as usize,
            logical,
            plane.bytes(),
        )
        .map_err(SurfaceTextureError::Texture)?;
        return Ok(Texture::from_layout(
            TexBuf::Indexed(plane.bytes(), index),
            logical,
            true,
        ));
    }
    Texture::from_ref(
        plane.bytes(),
        descriptor.width().try_into()?,
        descriptor.height().try_into()?,
        format,
    )
    .and_then(|texture| texture.with_stride(plane.memory().stride() as usize))
    .map_err(SurfaceTextureError::Texture)
}

fn static_texture_from_raw_in(
    source: &crate::core::resource::SharedBytes,
    surface: mirx::image::SurfaceView<'_>,
) -> Result<Option<Texture<'static>>, SurfaceTextureError> {
    if source.as_static().is_none() {
        return Ok(None);
    }
    let descriptor = surface.surface();
    if descriptor.plane_count() != 1 {
        return Err(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ));
    }
    let source_format =
        descriptor
            .sample_layout()
            .color_format()
            .ok_or(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ))?;
    let format = map_mirx_format(source_format)?;
    let plane = surface
        .plane(0)
        .ok_or(SurfaceTextureError::UnsupportedLayout(
            descriptor.sample_layout(),
        ))?;
    let Some(plane_bytes) = source.subslice(plane.bytes()).and_then(|s| s.as_static()) else {
        return Ok(None);
    };
    if let Some(indexed_format) = IndexedFormat::from_mirx(source_format) {
        if plane.memory().flags().bits() != 0 {
            return Err(SurfaceTextureError::UnsupportedLayout(
                descriptor.sample_layout(),
            ));
        }
        let logical = PlaneLayout::packed(
            descriptor.width().try_into()?,
            descriptor.height().try_into()?,
            format,
        )
        .map_err(|_| SurfaceTextureError::Texture(RenderError::InvalidTexture))?;
        let palette = surface
            .color_table()
            .ok_or(SurfaceTextureError::UnsupportedFormat(source_format))?;
        let Some(palette_bytes) = source
            .subslice(palette.as_bytes())
            .and_then(|s| s.as_static())
        else {
            return Ok(None);
        };
        let palette = IndexedPalette::from_rgba_bytes(palette_bytes)
            .ok_or(SurfaceTextureError::UnsupportedFormat(source_format))?;
        let index = indexed::IndexPlane::new(
            indexed_format,
            palette,
            plane.memory().stride() as usize,
            logical,
            plane_bytes,
        )
        .map_err(SurfaceTextureError::Texture)?;
        return Ok(Some(Texture::from_layout(
            TexBuf::Indexed(plane_bytes, index),
            logical,
            false,
        )));
    }
    let texture = Texture::from_static(
        plane_bytes,
        descriptor.width().try_into()?,
        descriptor.height().try_into()?,
        format,
    )
    .and_then(|texture| texture.with_stride(plane.memory().stride() as usize))
    .map_err(SurfaceTextureError::Texture)?;
    Ok(Some(texture))
}

impl Texture<'static> {
    /// Preflights a MIRX image into a caller-owned decode plan.
    pub fn plan_mirx<'source, 'groups>(
        bytes: &'source [u8],
        options: MirxDecodeOptions,
        group_slots: &'groups mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<TexturePlan<'source, 'groups>, MirxLoadError> {
        let request = options.decode_request();
        request.validate_reconstruction()?;
        let limits = options.limits();
        let image = open_mirx_image(bytes, &limits)?;
        Self::plan_image(image, options, group_slots)
    }

    /// Preflights an exact cropped region (`region` in source pixel coordinates)
    /// of a MIRX image into a caller-owned decode plan.
    ///
    /// For tiled encoded images, only units intersecting `region` are decoded
    /// into workspace and placed into the cropped output. For RAW images, only
    /// `region` is copied into caller output with zero workspace.
    pub fn plan_mirx_region<'source, 'groups>(
        bytes: &'source [u8],
        region: mirx::image::Region,
        options: MirxDecodeOptions,
        group_slots: &'groups mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<TexturePlan<'source, 'groups>, MirxLoadError> {
        let request = options.decode_request();
        request.validate_reconstruction()?;
        let limits = options.limits();
        let image = open_mirx_image(bytes, &limits)?;
        Self::plan_image_region(image, region, options, group_slots)
    }

    fn plan_image_region<'source, 'groups>(
        image: mirx::image::ImageView<'source>,
        region: mirx::image::Region,
        options: MirxDecodeOptions,
        group_slots: &'groups mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<TexturePlan<'source, 'groups>, MirxLoadError> {
        let request = options.decode_request();
        let descriptor = image.surface();
        if descriptor.plane_count() != 1 {
            return Err(MirxLoadError::UnsupportedLayout(descriptor.sample_layout()));
        }
        map_mirx_format(
            descriptor
                .sample_layout()
                .color_format()
                .ok_or(MirxLoadError::UnsupportedLayout(descriptor.sample_layout()))?,
        )?;
        let region_plan = descriptor.region_plan(region, request.requirements())?;
        let memory = region_plan.memory_plan();
        let _ = u16::try_from(memory.surface().width())?;
        let _ = u16::try_from(memory.surface().height())?;
        let limits = options.limits();
        let (inner, input_alignment, input_addresses_aligned) = match image {
            mirx::image::ImageView::Raw(surface) => {
                let alignment = surface
                    .plane(0)
                    .map_or(mirx::types::ByteAlignment::B1, |plane| {
                        plane.memory().required_alignment()
                    });
                let aligned = surface.plane(0).is_none_or(|plane| {
                    plane.bytes().is_empty()
                        || (plane.bytes().as_ptr() as usize) % (alignment.get() as usize) == 0
                });
                (
                    TexturePlanInner::RawRegion {
                        source: surface,
                        region: region_plan,
                    },
                    alignment,
                    aligned,
                )
            }
            mirx::image::ImageView::Encoded(image) => {
                let groups = image.groups_into(group_slots, &limits)?;
                let plan = groups.decode_region_plan_for(region, request, &limits)?;
                let alignment = plan.input_alignment();
                let aligned = plan.input_addresses_are_aligned();
                (TexturePlanInner::Encoded(plan), alignment, aligned)
            }
        };
        Ok(TexturePlan {
            inner,
            memory,
            request,
            input_alignment,
            input_addresses_aligned,
        })
    }

    fn plan_image<'source, 'groups>(
        image: mirx::image::ImageView<'source>,
        options: MirxDecodeOptions,
        group_slots: &'groups mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<TexturePlan<'source, 'groups>, MirxLoadError> {
        let request = options.decode_request();
        let memory = image.surface().memory_plan(request.requirements())?;
        // Reject unsupported render layouts during planning, before any output
        // or workspace allocation is requested.
        let descriptor = image.surface();
        if descriptor.plane_count() != 1 {
            return Err(MirxLoadError::UnsupportedLayout(descriptor.sample_layout()));
        }
        map_mirx_format(
            descriptor
                .sample_layout()
                .color_format()
                .ok_or(MirxLoadError::UnsupportedLayout(descriptor.sample_layout()))?,
        )?;
        let limits = options.limits();
        let (inner, input_alignment, input_addresses_aligned) = match image {
            mirx::image::ImageView::Raw(surface) => {
                let alignment = surface
                    .plane(0)
                    .map_or(mirx::types::ByteAlignment::B1, |plane| {
                        plane.memory().required_alignment()
                    });
                let aligned = surface.plane(0).is_none_or(|plane| {
                    plane.bytes().is_empty()
                        || (plane.bytes().as_ptr() as usize) % (alignment.get() as usize) == 0
                });
                (TexturePlanInner::Raw(surface), alignment, aligned)
            }
            mirx::image::ImageView::Encoded(image) => {
                let groups = image.groups_into(group_slots, &limits)?;
                let plan = groups.decode_plan_for(request, &limits)?;
                let alignment = plan.input_alignment();
                let aligned = plan.input_addresses_are_aligned();
                (TexturePlanInner::Encoded(plan), alignment, aligned)
            }
        };
        Ok(TexturePlan {
            inner,
            memory,
            request,
            input_alignment,
            input_addresses_aligned,
        })
    }

    /// Returns display geometry without allocating or decoding samples, using
    /// target-appropriate default limits.
    pub fn probe_mirx(bytes: &[u8]) -> Result<TextureMeta, MirxLoadError> {
        Self::probe_mirx_with(bytes, MirxDecodeOptions::new())
    }

    /// Returns display geometry without allocating or decoding samples under
    /// explicit decode limits.
    pub fn probe_mirx_with(
        bytes: &[u8],
        options: MirxDecodeOptions,
    ) -> Result<TextureMeta, MirxLoadError> {
        let limits = options.limits();
        let surface = open_mirx_image(bytes, &limits)?.surface();
        if surface.plane_count() != 1 {
            return Err(MirxLoadError::UnsupportedLayout(surface.sample_layout()));
        }
        let format = map_mirx_format(
            surface
                .sample_layout()
                .color_format()
                .ok_or(MirxLoadError::UnsupportedLayout(surface.sample_layout()))?,
        )?;
        Ok(TextureMeta {
            width: surface.width().try_into()?,
            height: surface.height().try_into()?,
            format,
        })
    }

    /// Opens a MIRX image from static or owned runtime bytes using target-default
    /// limits and tight output storage.
    ///
    /// Static `&'static [u8]` RAW images are borrowed with zero heap copies;
    /// runtime owned buffers and encoded images decode into aligned owned storage.
    pub fn from_mirx(
        bytes: impl Into<crate::core::resource::SharedBytes>,
    ) -> Result<Self, MirxLoadError> {
        Self::from_mirx_with(bytes, MirxDecodeOptions::new())
    }

    /// Opens a MIRX image under explicit decode limits and hardware layout
    /// requirements. Static RAW storage is borrowed without copying when
    /// requirements are default/tight.
    pub fn from_mirx_with(
        bytes: impl Into<crate::core::resource::SharedBytes>,
        options: MirxDecodeOptions,
    ) -> Result<Self, MirxLoadError> {
        Self::check_owned_request(options)?;
        let bytes = bytes.into();
        let limits = options.limits();
        let image = open_mirx_image(&bytes, &limits)?;
        Self::from_image_in(&bytes, image, options)
    }

    /// Reconstructs an already-opened MIRX image into an independent owned texture.
    ///
    /// Indexed samples retain their bit depth, stride, and palette without expanding
    /// to RGBA.
    pub fn from_image(
        image: mirx::image::ImageView<'_>,
        options: MirxDecodeOptions,
    ) -> Result<Self, MirxLoadError> {
        Self::check_owned_request(options)?;
        Self::decode_image(image, options, None)
    }

    /// Creates a texture from an already-opened MIRX image backed by `source`.
    ///
    /// When `source` is backed by static bytes and `options` uses the default
    /// tight decode request, RAW samples (and static palettes) are borrowed
    /// directly without copying; otherwise pixels are decoded into aligned owned
    /// storage.
    pub fn from_image_in(
        source: &crate::core::resource::SharedBytes,
        image: mirx::image::ImageView<'_>,
        options: MirxDecodeOptions,
    ) -> Result<Self, MirxLoadError> {
        Self::check_owned_request(options)?;
        if options.decode_request() == mirx::image::DecodeRequest::default()
            && let mirx::image::ImageView::Raw(surface) = image
            && let Some(texture) = static_texture_from_raw_in(source, surface)?
        {
            return Ok(texture);
        }
        let static_palette = image
            .color_table()
            .and_then(|table| source.subslice(table.as_bytes()))
            .and_then(|slice| slice.as_static())
            .and_then(IndexedPalette::from_rgba_bytes);
        Self::decode_image(image, options, static_palette)
    }

    fn check_owned_request(options: MirxDecodeOptions) -> Result<(), MirxLoadError> {
        let request = options.decode_request();
        request.validate_reconstruction()?;
        if request.output() != mirx::image::MemoryPlacement::Cpu
            || request.workspace() != mirx::image::MemoryPlacement::Cpu
        {
            return Err(MirxLoadError::ExternalMemoryRequired);
        }
        Ok(())
    }

    fn decode_image(
        image: mirx::image::ImageView<'_>,
        options: MirxDecodeOptions,
        palette: Option<IndexedPalette<'static>>,
    ) -> Result<Self, MirxLoadError> {
        let group_count = image.encoded().map_or(0, |image| image.group_count());
        let group_bytes = group_count
            .checked_mul(size_of::<Option<mirx::image::UnitGroup<'_>>>())
            .ok_or(MirxLoadError::AllocationSizeOverflow)?;
        let mut remaining = options.memory_limit;
        let mut charge = |bytes| {
            remaining = remaining
                .checked_sub(bytes)
                .ok_or(MirxLoadError::MemoryLimit)?;
            Ok::<_, MirxLoadError>(())
        };
        charge(group_bytes)?;
        if group_count > options.limits().max_raster_groups() as usize {
            return Err(MirxLoadError::MemoryLimit);
        }
        let mut group_slots = Vec::new();
        group_slots
            .try_reserve_exact(group_count)
            .map_err(|_| MirxLoadError::AllocationSizeOverflow)?;
        group_slots.resize(group_count, None);
        let plan = Self::plan_image(image, options, &mut group_slots)?;
        let output_len = plan.output_len();
        let output_alignment = plan.output_alignment();
        let workspace_len = plan.workspace_len();
        let workspace_alignment = plan.workspace_alignment();
        let memory = plan.memory_plan();
        let mut len = output_len;
        if let Some(table) = image.color_table() {
            charge(size_of::<indexed::AlignedIndex>())?;
            if palette.is_none() {
                len = len
                    .checked_add(table.as_bytes().len())
                    .ok_or(MirxLoadError::AllocationSizeOverflow)?;
            }
        }
        charge(len)?;
        charge(output_alignment.get() as usize - 1)?;
        charge(workspace_len)?;
        charge(workspace_alignment.get() as usize - 1)?;
        let mut output = AlignedBytes::zeroed(len, output_alignment.get() as usize)
            .ok_or(MirxLoadError::AllocationSizeOverflow)?;
        let mut workspace = AlignedBytes::zeroed(workspace_len, workspace_alignment.get() as usize)
            .ok_or(MirxLoadError::AllocationSizeOverflow)?;
        let (pixels, tail) = output.as_mut_slice().split_at_mut(output_len);
        let decoded = plan.decode_into(pixels, workspace.as_mut_slice())?;
        let layout = decoded.pixel_layout().map_err(MirxLoadError::Texture)?;
        let index = if let TexBuf::Indexed(_, index) = decoded.buf {
            if palette.is_none() {
                tail.copy_from_slice(index.palette.as_bytes());
            }
            Some(index.layout)
        } else {
            None
        };
        debug_assert_eq!(memory.plane(0).map(|plane| plane.data_offset()), Some(0));
        let storage = match index {
            Some(layout) => TexBuf::IndexedAligned(alloc::boxed::Box::new(indexed::AlignedIndex {
                storage: output,
                layout,
                palette,
                plane_len: output_len,
            })),
            None => TexBuf::Aligned(output),
        };
        Ok(Self::from_layout(storage, layout, false))
    }
}

/// Cheap geometry snapshot used as [`HasProbe::Meta`](crate::core::resource::HasProbe::Meta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureMeta {
    pub width: u16,
    pub height: u16,
    pub format: ColorFormat,
}

impl HasSize for TextureMeta {
    fn cache_size(&self) -> usize {
        1
    }
}

impl crate::core::resource::HasProbe for Texture<'static> {
    type Meta = TextureMeta;

    fn extract_meta(&self) -> TextureMeta {
        TextureMeta {
            width: self.width,
            height: self.height,
            format: self.format,
        }
    }
}

impl From<MirxLoadError> for crate::core::resource::LoadError {
    fn from(err: MirxLoadError) -> Self {
        crate::core::resource::LoadError::Failed(match err {
            MirxLoadError::Texture(_) => "mirx texture storage is invalid",
            MirxLoadError::Read(_) => "mirx read failed",
            MirxLoadError::Image(_) => "mirx image metadata is invalid",
            MirxLoadError::Surface(_) => "mirx flat surface is invalid",
            MirxLoadError::Plan(_) => "mirx output layout is invalid",
            MirxLoadError::Groups(_) => "mirx image groups are invalid",
            MirxLoadError::Request(_) => "mirx decode request is unsupported",
            MirxLoadError::Decode(_) => "mirx image decode failed",
            MirxLoadError::Copy(_) => "mirx image transfer failed",
            MirxLoadError::UnsupportedFormat(_) => "mirx format not supported by mirui",
            MirxLoadError::UnsupportedLayout(_) => "mirx sample layout not supported by mirui",
            MirxLoadError::NoImageChunk => "mirx file has no IMAGE chunk",
            MirxLoadError::DimensionOverflow => "mirx image dimensions exceed u16",
            MirxLoadError::AllocationSizeOverflow => "mirx decode allocation size overflow",
            MirxLoadError::MemoryLimit => "mirx decode exceeds the memory limit",
            MirxLoadError::ExternalMemoryRequired => {
                "mirx output or workspace requires caller-owned memory"
            }
        })
    }
}

/// Looks up MIRX bytes by token via `fetch`; `None` lets the chain continue.
///
/// Accepts closures returning `&'static [u8]`, `Vec<u8>`, `Box<[u8]>`, `Rc<[u8]>`,
/// or `SharedBytes`.
pub struct MirxLoader<F> {
    fetch: F,
    options: MirxDecodeOptions,
}

impl<F, B> MirxLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<crate::core::resource::SharedBytes>,
{
    pub fn new(fetch: F) -> Self {
        Self {
            fetch,
            options: MirxDecodeOptions::new(),
        }
    }

    pub const fn with_options(mut self, options: MirxDecodeOptions) -> Self {
        self.options = options;
        self
    }
}

impl<F, B> crate::core::resource::Loader<Texture<'static>> for MirxLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<crate::core::resource::SharedBytes>,
{
    type State = ();

    fn recognize(
        &self,
        input: crate::core::resource::LoadInput<'_>,
    ) -> crate::core::resource::FormatMatch {
        use crate::core::resource::{FormatMatch, LoadInput};
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(
        &self,
        _: &mut (),
        cx: &mut crate::core::resource::LoadContext<'_>,
    ) -> core::task::Poll<Result<Texture<'static>, crate::core::resource::LoadError>> {
        let bytes = (self.fetch)(cx.token()).ok_or(crate::core::resource::LoadError::NotMine)?;
        core::task::Poll::Ready(Texture::from_mirx_with(bytes, self.options).map_err(Into::into))
    }
}

impl<F, B> crate::core::resource::ProbeLoader<Texture<'static>> for MirxLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<crate::core::resource::SharedBytes>,
{
    fn poll_probe(
        &self,
        _: &mut (),
        cx: &mut crate::core::resource::LoadContext<'_>,
    ) -> core::task::Poll<Result<TextureMeta, crate::core::resource::LoadError>> {
        let bytes: crate::core::resource::SharedBytes = (self.fetch)(cx.token())
            .ok_or(crate::core::resource::LoadError::NotMine)?
            .into();
        core::task::Poll::Ready(Texture::probe_mirx_with(&bytes, self.options).map_err(Into::into))
    }
}

impl crate::core::resource::ResourceManager<Texture<'static>> {
    /// Registers MIRX bytes (static or owned) under `token`. Peeks metadata eagerly
    /// so layout queries skip the full decode path.
    pub fn add_mirx(
        &self,
        token: impl Into<alloc::borrow::Cow<'static, str>>,
        bytes: impl Into<crate::core::resource::SharedBytes>,
    ) -> Result<(), MirxLoadError> {
        self.add_mirx_with(token, bytes, MirxDecodeOptions::new())
    }

    /// Registers MIRX bytes with explicit decode limits and hardware layout
    /// requirements. Metadata probing honors `options.limits()` without decoding
    /// pixel storage.
    pub fn add_mirx_with(
        &self,
        token: impl Into<alloc::borrow::Cow<'static, str>>,
        bytes: impl Into<crate::core::resource::SharedBytes>,
        options: MirxDecodeOptions,
    ) -> Result<(), MirxLoadError> {
        let bytes = bytes.into();
        let meta = Texture::probe_mirx_with(&bytes, options)?;
        self.add_probed_factory(token, meta, move || {
            Texture::from_mirx_with(bytes.clone(), options).ok()
        });
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/render/texture.rs"]
mod tests;
