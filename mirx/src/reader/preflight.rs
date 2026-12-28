use super::{ChunkRef, ContainerHeader, PayloadLimits, ReadOptions, Reader, UnknownCriticalPolicy};
use crate::ChunkType;
use crate::audio::{AudioReadError, AudioView};
use crate::extension::{ExtensionChunk, ExtensionSpec};
use crate::font::{FontError, FontView};
use crate::frames::{FramesError, FramesView};
use crate::image::{FlatImageView, ImageReadError, ImageView};
use crate::meta::{MetaDecodeError, MetaView};
use crate::module::{ModuleReadError, ModuleView};
use crate::palette::{PaletteDecodeError, PaletteView};
use crate::reader::ReadError;
use crate::scene::{Scene, VectorReadError, VectorView};

/// Source location of a payload validation result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PayloadLocation {
    Chunk {
        index: u16,
        chunk_type: ChunkType,
        payload_offset: u32,
    },
}

impl core::fmt::Display for PayloadLocation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Chunk {
                index,
                chunk_type,
                payload_offset,
            } => write!(
                f,
                "chunk #{index} ({chunk_type}) at offset {payload_offset}"
            ),
        }
    }
}

/// Semantic failure reported by bounded payload validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PayloadValidationFailure {
    UnsupportedStandardPayload,
    Image(ImageReadError),
    Font(FontError),
    Vector(VectorReadError),
    Meta(MetaDecodeError),
    Palette(PaletteDecodeError),
    Frames(FramesError),
    Module(ModuleReadError),
    Audio(AudioReadError),
}

impl core::fmt::Display for PayloadValidationFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedStandardPayload => {
                f.write_str("unsupported standard critical payload")
            }
            Self::Image(err) => write!(f, "invalid IMAGE payload: {err}"),
            Self::Font(err) => write!(f, "invalid FONT payload: {err}"),
            Self::Vector(err) => write!(f, "invalid VECTOR payload: {err}"),
            Self::Meta(err) => write!(f, "invalid META payload: {err}"),
            Self::Palette(err) => write!(f, "invalid PALETTE payload: {err}"),
            Self::Frames(err) => write!(f, "invalid FRAMES payload: {err}"),
            Self::Module(err) => write!(f, "invalid MODULE payload: {err}"),
            Self::Audio(err) => write!(f, "invalid AUDIO payload: {err}"),
        }
    }
}

/// A payload validation failure bound to its MIRX source location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PayloadValidationError {
    location: PayloadLocation,
    failure: PayloadValidationFailure,
}

impl PayloadValidationError {
    pub const fn location(&self) -> PayloadLocation {
        self.location
    }

    pub const fn failure(&self) -> PayloadValidationFailure {
        self.failure
    }

    pub(crate) fn at_chunk(chunk: ChunkRef<'_>, failure: PayloadValidationFailure) -> Self {
        Self {
            location: PayloadLocation::Chunk {
                index: u16::try_from(chunk.index()).expect("validated MIRX chunk count"),
                chunk_type: chunk.chunk_type(),
                payload_offset: chunk.payload_offset(),
            },
            failure,
        }
    }
}

impl core::fmt::Display for PayloadValidationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.location, self.failure)
    }
}

impl core::error::Error for PayloadValidationError {}

/// Stateless critical-chunk preflight profile for [`Reader::open_for`].
///
/// Implemented by all 7 standard borrowed views (`ImageView`, `FontView`,
/// `FramesView`, `VectorView`, `MetaView`, `PaletteView`, `ModuleView`), every
/// extension implementing [`ExtensionSpec`], and tuples of 2 to 4 profiles.
/// Because each profile only links its own validators, unused standard media
/// validators are completely dead-code-eliminated.
pub trait StaticChunkProfile {
    /// Checks one `CRITICAL` chunk.
    ///
    /// Returns `Ok(true)` if the chunk type is recognized by this profile and
    /// passed validation, `Ok(false)` if this profile does not recognize the
    /// chunk type, or `Err(ReadError)` if validation failed.
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError>;
}

/// Stateful critical-chunk preflight profile for [`Reader::open_with_profile`].
///
/// Used when preflight needs runtime context (such as a custom codec or hardware
/// capability handle).
pub trait ChunkProfile {
    /// Checks one `CRITICAL` chunk.
    ///
    /// Returns `Ok(true)` if the chunk type is recognized by this profile and
    /// passed validation, `Ok(false)` if this profile does not recognize the
    /// chunk type, or `Err(ReadError)` if validation failed.
    fn preflight_critical(
        &self,
        chunk: ChunkRef<'_>,
        limits: &PayloadLimits,
    ) -> Result<bool, ReadError>;
}

pub(super) struct StaticProfile<S>(core::marker::PhantomData<fn() -> S>);

impl<S> StaticProfile<S> {
    pub(super) const fn new() -> Self {
        Self(core::marker::PhantomData)
    }
}

impl<S: StaticChunkProfile> ChunkProfile for StaticProfile<S> {
    fn preflight_critical(
        &self,
        chunk: ChunkRef<'_>,
        limits: &PayloadLimits,
    ) -> Result<bool, ReadError> {
        S::preflight_critical(chunk, limits)
    }
}

/// Uniform typed borrowed view opened from a [`Reader`] via
/// [`Reader::open_single`] or [`Reader::open_primary`].
///
/// Implemented by all 7 standard borrowed views and every self-contained
/// extension implementing [`ExtensionChunk`].
pub trait ChunkView<'a>: Sized {
    type Error;

    fn chunk_type() -> ChunkType;

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error>;

    /// Adapts a `FLAT` container image when applicable (implemented by [`ImageView`]).
    fn from_flat(
        _flat: FlatImageView<'a>,
        _limits: &PayloadLimits,
    ) -> Option<Result<Self, Self::Error>> {
        None
    }
}

impl StaticChunkProfile for ImageView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::IMAGE {
            return Ok(false);
        }
        let image = ImageView::open_at(chunk.payload(), chunk.payload_offset()).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Image(err),
            ))
        })?;
        if let ImageView::Encoded(encoded) = image {
            encoded.preflight(limits).map_err(|err| {
                ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                    chunk,
                    PayloadValidationFailure::Image(ImageReadError::Encoded(err)),
                ))
            })?;
        }
        Ok(true)
    }
}

/// Stateful [`ChunkProfile`] that validates critical `IMAGE` chunks using a custom
/// or hardware-accelerated [`UnitCodec`](crate::coding::UnitCodec) (falling back
/// to built-in scalar codecs when `plan_unit` returns `None`).
pub struct ImageWithCodec<'c, C: ?Sized> {
    codec: &'c C,
}

impl<'c, C: crate::coding::UnitCodec + ?Sized> ImageWithCodec<'c, C> {
    pub const fn new(codec: &'c C) -> Self {
        Self { codec }
    }
}

impl<C: crate::coding::UnitCodec + ?Sized> ChunkProfile for ImageWithCodec<'_, C> {
    fn preflight_critical(
        &self,
        chunk: ChunkRef<'_>,
        limits: &PayloadLimits,
    ) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::IMAGE {
            return Ok(false);
        }
        let image = ImageView::open_at(chunk.payload(), chunk.payload_offset()).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Image(err),
            ))
        })?;
        if let ImageView::Encoded(encoded) = image {
            encoded.preflight_with(limits, self.codec).map_err(|err| {
                ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                    chunk,
                    PayloadValidationFailure::Image(ImageReadError::Encoded(err)),
                ))
            })?;
        }
        Ok(true)
    }
}

/// Stateful [`ChunkProfile`] that validates critical `FRAMES` chunks using a custom
/// or hardware-accelerated [`UnitCodec`](crate::coding::UnitCodec) (falling back
/// to built-in scalar codecs when `plan_unit` returns `None`).
pub struct FramesWithCodec<'c, C: ?Sized> {
    codec: &'c C,
}

impl<'c, C: crate::coding::UnitCodec + ?Sized> FramesWithCodec<'c, C> {
    pub const fn new(codec: &'c C) -> Self {
        Self { codec }
    }
}

impl<C: crate::coding::UnitCodec + ?Sized> ChunkProfile for FramesWithCodec<'_, C> {
    fn preflight_critical(
        &self,
        chunk: ChunkRef<'_>,
        limits: &PayloadLimits,
    ) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::FRAMES {
            return Ok(false);
        }
        FramesView::open_at(chunk.payload(), chunk.payload_offset(), limits)
            .and_then(|frames| frames.preflight_with(limits, self.codec))
            .map_err(|err| {
                ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                    chunk,
                    PayloadValidationFailure::Frames(err),
                ))
            })?;
        Ok(true)
    }
}

impl StaticChunkProfile for FontView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::FONT {
            return Ok(false);
        }
        FontView::open_at(chunk.payload(), chunk.payload_offset(), limits)
            .and_then(|font| font.preflight(limits))
            .map_err(|err| {
                ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                    chunk,
                    PayloadValidationFailure::Font(err),
                ))
            })?;
        Ok(true)
    }
}

impl StaticChunkProfile for FramesView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::FRAMES {
            return Ok(false);
        }
        FramesView::open_at(chunk.payload(), chunk.payload_offset(), limits)
            .and_then(FramesView::validate_data)
            .map_err(|err| {
                ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                    chunk,
                    PayloadValidationFailure::Frames(err),
                ))
            })?;
        Ok(true)
    }
}

impl StaticChunkProfile for VectorView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::VECTOR {
            return Ok(false);
        }
        Scene::preflight(chunk.payload(), limits).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Vector(err),
            ))
        })?;
        Ok(true)
    }
}

impl StaticChunkProfile for MetaView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::META {
            return Ok(false);
        }
        MetaView::open(chunk.payload(), limits).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Meta(err),
            ))
        })?;
        Ok(true)
    }
}

impl StaticChunkProfile for PaletteView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::PALETTE {
            return Ok(false);
        }
        PaletteView::open(chunk.payload(), limits).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Palette(err),
            ))
        })?;
        Ok(true)
    }
}

impl StaticChunkProfile for ModuleView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, _limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::MODULE {
            return Ok(false);
        }
        ModuleView::open(chunk.payload()).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Module(err),
            ))
        })?;
        Ok(true)
    }
}

impl StaticChunkProfile for AudioView<'_> {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if chunk.chunk_type() != ChunkType::AUDIO {
            return Ok(false);
        }
        AudioView::open(chunk.payload(), limits).map_err(|err| {
            ReadError::CriticalPayload(PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::Audio(err),
            ))
        })?;
        Ok(true)
    }
}

impl<T: ExtensionSpec> StaticChunkProfile for T {
    fn preflight_critical(chunk: ChunkRef<'_>, _limits: &PayloadLimits) -> Result<bool, ReadError> {
        Ok(chunk.chunk_type() == T::CHUNK_TYPE)
    }
}

impl<A: StaticChunkProfile, B: StaticChunkProfile> StaticChunkProfile for (A, B) {
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if A::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        B::preflight_critical(chunk, limits)
    }
}

impl<A: StaticChunkProfile, B: StaticChunkProfile, C: StaticChunkProfile> StaticChunkProfile
    for (A, B, C)
{
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if A::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        if B::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        C::preflight_critical(chunk, limits)
    }
}

impl<A: StaticChunkProfile, B: StaticChunkProfile, C: StaticChunkProfile, D: StaticChunkProfile>
    StaticChunkProfile for (A, B, C, D)
{
    fn preflight_critical(chunk: ChunkRef<'_>, limits: &PayloadLimits) -> Result<bool, ReadError> {
        if A::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        if B::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        if C::preflight_critical(chunk, limits)? {
            return Ok(true);
        }
        D::preflight_critical(chunk, limits)
    }
}

impl<'a> ChunkView<'a> for ImageView<'a> {
    type Error = ImageReadError;

    fn chunk_type() -> ChunkType {
        ChunkType::IMAGE
    }

    fn from_chunk(chunk: ChunkRef<'a>, _limits: &PayloadLimits) -> Result<Self, Self::Error> {
        ImageView::open_at(chunk.payload(), chunk.payload_offset())
    }

    fn from_flat(
        flat: FlatImageView<'a>,
        _limits: &PayloadLimits,
    ) -> Option<Result<Self, Self::Error>> {
        Some(
            flat.surface()
                .map(ImageView::Raw)
                .map_err(ImageReadError::Flat),
        )
    }
}

impl<'a> ChunkView<'a> for FontView<'a> {
    type Error = FontError;

    fn chunk_type() -> ChunkType {
        ChunkType::FONT
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        FontView::open_at(chunk.payload(), chunk.payload_offset(), limits)
    }
}

impl<'a> ChunkView<'a> for FramesView<'a> {
    type Error = FramesError;

    fn chunk_type() -> ChunkType {
        ChunkType::FRAMES
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        FramesView::open_at(chunk.payload(), chunk.payload_offset(), limits)
    }
}

impl<'a> ChunkView<'a> for VectorView<'a> {
    type Error = VectorReadError;

    fn chunk_type() -> ChunkType {
        ChunkType::VECTOR
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        VectorView::open(chunk.payload(), limits)
    }
}

impl<'a> ChunkView<'a> for MetaView<'a> {
    type Error = MetaDecodeError;

    fn chunk_type() -> ChunkType {
        ChunkType::META
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        MetaView::open(chunk.payload(), limits)
    }
}

impl<'a> ChunkView<'a> for PaletteView<'a> {
    type Error = PaletteDecodeError;

    fn chunk_type() -> ChunkType {
        ChunkType::PALETTE
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        PaletteView::open(chunk.payload(), limits)
    }
}

impl<'a> ChunkView<'a> for ModuleView<'a> {
    type Error = ModuleReadError;

    fn chunk_type() -> ChunkType {
        ChunkType::MODULE
    }

    fn from_chunk(chunk: ChunkRef<'a>, _limits: &PayloadLimits) -> Result<Self, Self::Error> {
        ModuleView::open(chunk.payload())
    }
}

impl<'a> ChunkView<'a> for AudioView<'a> {
    type Error = AudioReadError;

    fn chunk_type() -> ChunkType {
        ChunkType::AUDIO
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        AudioView::open(chunk.payload(), limits)
    }
}

impl<'a, T: ExtensionChunk<'a>> ChunkView<'a> for T {
    type Error = T::Error;

    fn chunk_type() -> ChunkType {
        T::CHUNK_TYPE
    }

    fn from_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        T::open_chunk(chunk, limits)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PreflightStatus {
    Validated,
    UnsupportedStandard,
    Custom,
}

impl<'a> Reader<'a> {
    /// Validates every implemented standard payload without allocating.
    ///
    /// Custom chunk types are skipped. A standard type whose preflight is not
    /// implemented is reported explicitly instead of being treated as valid.
    pub fn validate_known_payloads(
        &self,
        limits: &PayloadLimits,
    ) -> Result<(), PayloadValidationError> {
        if matches!(self.header, ContainerHeader::Flat(_)) {
            return Ok(());
        }

        for chunk in self.chunks() {
            match preflight_chunk(chunk, limits) {
                Ok(PreflightStatus::Validated | PreflightStatus::Custom) => {}
                Ok(PreflightStatus::UnsupportedStandard) => {
                    return Err(PayloadValidationError::at_chunk(
                        chunk,
                        PayloadValidationFailure::UnsupportedStandardPayload,
                    ));
                }
                Err(failure) => {
                    return Err(PayloadValidationError::at_chunk(chunk, failure));
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_structural_critical(
        &self,
        options: &ReadOptions<'_>,
    ) -> Result<(), ReadError> {
        if options.unknown_critical_policy() == UnknownCriticalPolicy::Allow {
            return Ok(());
        }
        let declared = options.critical_chunks();
        for chunk in self.chunks().filter(|chunk| chunk.flags().is_critical()) {
            let chunk_type = chunk.chunk_type();
            if chunk_type.is_known_standard() || declared.contains(&chunk_type) {
                continue;
            }
            if chunk_type.is_standard() {
                return Err(ReadError::CriticalPayload(
                    PayloadValidationError::at_chunk(
                        chunk,
                        PayloadValidationFailure::UnsupportedStandardPayload,
                    ),
                ));
            }
            return Err(ReadError::UnknownCriticalChunk {
                index: u16::try_from(chunk.index()).expect("validated MIRX chunk count"),
                chunk_type,
                payload_offset: chunk.payload_offset(),
            });
        }
        Ok(())
    }

    pub(super) fn validate_critical_with_profile<P: ChunkProfile>(
        &self,
        options: &ReadOptions<'_>,
        profile: &P,
    ) -> Result<(), ReadError> {
        let limits = options.payload_limits();
        let declared = options.critical_chunks();
        let allow_unknown = options.unknown_critical_policy() == UnknownCriticalPolicy::Allow;
        for chunk in self.chunks().filter(|chunk| chunk.flags().is_critical()) {
            if profile.preflight_critical(chunk, limits)? {
                continue;
            }
            let chunk_type = chunk.chunk_type();
            if declared.contains(&chunk_type) || allow_unknown {
                continue;
            }
            if chunk_type.is_standard() {
                return Err(ReadError::CriticalPayload(
                    PayloadValidationError::at_chunk(
                        chunk,
                        PayloadValidationFailure::UnsupportedStandardPayload,
                    ),
                ));
            }
            return Err(ReadError::UnknownCriticalChunk {
                index: u16::try_from(chunk.index()).expect("validated MIRX chunk count"),
                chunk_type,
                payload_offset: chunk.payload_offset(),
            });
        }
        Ok(())
    }
}

pub(crate) fn require_understood_critical(
    chunk: ChunkRef<'_>,
    preflight: Result<PreflightStatus, PayloadValidationFailure>,
) -> Result<(), ReadError> {
    match preflight {
        Ok(PreflightStatus::Validated) => Ok(()),
        Ok(PreflightStatus::UnsupportedStandard) => Err(ReadError::CriticalPayload(
            PayloadValidationError::at_chunk(
                chunk,
                PayloadValidationFailure::UnsupportedStandardPayload,
            ),
        )),
        Ok(PreflightStatus::Custom) => Err(ReadError::UnknownCriticalChunk {
            index: u16::try_from(chunk.index()).expect("validated MIRX chunk count"),
            chunk_type: chunk.chunk_type(),
            payload_offset: chunk.payload_offset(),
        }),
        Err(failure) => Err(ReadError::CriticalPayload(
            PayloadValidationError::at_chunk(chunk, failure),
        )),
    }
}

pub(crate) fn preflight_chunk(
    chunk: ChunkRef<'_>,
    limits: &PayloadLimits,
) -> Result<PreflightStatus, PayloadValidationFailure> {
    match chunk.chunk_type() {
        ChunkType::IMAGE => {
            if let Some(ImageView::Encoded(image)) =
                chunk.image().map_err(PayloadValidationFailure::Image)?
            {
                image.preflight(limits).map_err(|error| {
                    PayloadValidationFailure::Image(ImageReadError::Encoded(error))
                })?;
            }
            Ok(PreflightStatus::Validated)
        }
        ChunkType::FONT => {
            FontView::open_at(chunk.payload(), chunk.payload_offset(), limits)
                .and_then(|font| font.preflight(limits))
                .map_err(PayloadValidationFailure::Font)?;
            Ok(PreflightStatus::Validated)
        }
        ChunkType::VECTOR => {
            Scene::preflight(chunk.payload(), limits).map_err(PayloadValidationFailure::Vector)?;
            Ok(PreflightStatus::Validated)
        }
        ChunkType::META => {
            chunk.meta(limits).map_err(PayloadValidationFailure::Meta)?;
            Ok(PreflightStatus::Validated)
        }
        ChunkType::PALETTE => {
            chunk
                .palette(limits)
                .map_err(PayloadValidationFailure::Palette)?;
            Ok(PreflightStatus::Validated)
        }
        ChunkType::FRAMES => {
            let frames = chunk
                .frames(limits)
                .map_err(PayloadValidationFailure::Frames)?
                .expect("FRAMES chunk must return a typed view");
            frames
                .validate_data()
                .map_err(PayloadValidationFailure::Frames)?;
            Ok(PreflightStatus::Validated)
        }
        ChunkType::MODULE => {
            chunk
                .module()
                .map_err(PayloadValidationFailure::Module)?
                .expect("MODULE chunk must return a typed view");
            Ok(PreflightStatus::Validated)
        }
        ChunkType::AUDIO => {
            chunk
                .audio(limits)
                .map_err(PayloadValidationFailure::Audio)?
                .expect("AUDIO chunk must return a typed view");
            Ok(PreflightStatus::Validated)
        }
        chunk_type if chunk_type.is_standard() => Ok(PreflightStatus::UnsupportedStandard),
        _ => Ok(PreflightStatus::Custom),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/reader/preflight/tests.rs"]
mod tests;
