use alloc::vec::Vec;

#[cfg(test)]
use super::DocumentState;
use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, EditError};
use crate::payload::image::{ImageAssetEncodeError, ImagePayloadError};
use crate::{ChunkFlags, ChunkId, ChunkType};

#[cfg(test)]
use crate::FlatImageAsset;
use crate::image::{EncodedImageAsset, ImageSource, ImageView};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a borrowed IMAGE view.
    pub fn image(&self) -> Result<ImageView<'a>, ChunkAccessError<ImagePayloadError>> {
        if self.chunk_type() != ChunkType::IMAGE {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::IMAGE,
                actual: self.chunk_type(),
            });
        }
        resolve_node_payload(self.document(), self.node())?
            .image_view()
            .map_err(Into::into)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`ImageView`] without decoding or re-encoding
    /// encoded image storage.
    pub fn push_image_view(&mut self, image: ImageView<'a>) -> Result<ChunkId, EditError> {
        self.push_image_view_with_flags(image, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`ImageView`] with explicit chunk flags without
    /// decoding or re-encoding encoded image storage.
    pub fn push_image_view_with_flags(
        &mut self,
        image: ImageView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        match image {
            ImageView::Raw(surface) => self.push_image_with_flags(&surface, flags),
            ImageView::Encoded(encoded) => self.push_raw(RawChunkInput {
                chunk_type: ChunkType::IMAGE,
                flags,
                payload: PayloadInput::Borrowed(encoded.payload_bytes()),
                policy: RawChunkPolicy::infer(),
            }),
        }
    }

    pub(super) fn replace_image_view(
        &mut self,
        id: ChunkId,
        image: ImageView<'a>,
    ) -> Result<(), EditError> {
        match image {
            ImageView::Raw(surface) => self.replace_image(id, &surface),
            ImageView::Encoded(encoded) => self.replace_typed_borrowed_with(
                id,
                ChunkType::IMAGE,
                encoded.payload_bytes(),
                |_, limits| {
                    encoded
                        .preflight(limits)
                        .map_err(|err| EditError::InvalidPayload(ImagePayloadError::Encoded(err)))
                },
                EditError::InvalidPayload,
            ),
        }
    }
}

impl Document<'_> {
    /// Resolves one IMAGE node by its stable document-session identity.
    ///
    /// RAW and promoted samples remain borrowed. Encoded metadata retains the
    /// source position for explicit group, integrity and decode checks, without
    /// allocating decoded samples.
    #[cfg(test)]
    pub(super) fn image(
        &self,
        id: ChunkId,
    ) -> Result<ImageView<'_>, ChunkAccessError<ImagePayloadError>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return Err(ChunkAccessError::ChunkLayoutRequired);
        };
        let node = chunks
            .chunks
            .iter()
            .find(|node| node.id == id)
            .ok_or(ChunkAccessError::InvalidChunkId)?;
        if node.chunk_type != ChunkType::IMAGE {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::IMAGE,
                actual: node.chunk_type,
            });
        }
        resolve_node_payload(self, node)?
            .image_view()
            .map_err(Into::into)
    }

    /// Appends a checked IMAGE payload with no chunk flags.
    pub fn push_image(
        &mut self,
        image: &(impl ImageSource + ?Sized),
    ) -> Result<ChunkId, EditError> {
        self.push_image_with_flags(image, ChunkFlags::NONE)
    }

    /// Appends a checked IMAGE payload with explicit chunk flags.
    ///
    /// The asset is encoded into one owned payload after structural edit gates
    /// have passed. A FLAT document is promoted atomically before insertion.
    pub fn push_image_with_flags(
        &mut self,
        image: &(impl ImageSource + ?Sized),
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_typed_owned_with(ChunkType::IMAGE, flags, || encode_image_for_edit(image))
    }

    /// Appends already encoded IMAGE samples after bounded syntax validation.
    pub fn push_encoded_image(
        &mut self,
        image: &EncodedImageAsset<'_>,
    ) -> Result<ChunkId, EditError> {
        self.push_encoded_image_with_flags(image, ChunkFlags::NONE)
    }

    /// Appends encoded IMAGE storage with explicit flags and one payload allocation.
    /// Structural gates, metadata, codec syntax and limits are checked first.
    pub fn push_encoded_image_with_flags(
        &mut self,
        image: &EncodedImageAsset<'_>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_encoded_image_with_codec(image, flags, &crate::coding::BuiltInCodecs)
    }

    /// Appends encoded IMAGE storage validated through a custom [`crate::coding::UnitCodec`],
    /// allowing private `CodingId` payloads to pass preflight before encoding.
    pub fn push_encoded_image_with_codec<C: crate::coding::UnitCodec + ?Sized>(
        &mut self,
        image: &EncodedImageAsset<'_>,
        flags: ChunkFlags,
        codec: &C,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::IMAGE, flags, || {
            image
                .preflight_with(&limits, codec)
                .map_err(|error| image_encode_error_for_edit(error.into()))?;
            image
                .encode()
                .map_err(|error| image_encode_error_for_edit(error.into()))
        })
    }

    pub(super) fn replace_encoded_image(
        &mut self,
        id: ChunkId,
        image: &EncodedImageAsset<'_>,
    ) -> Result<(), EditError> {
        self.replace_encoded_image_with_codec(id, image, &crate::coding::BuiltInCodecs)
    }

    pub(super) fn replace_encoded_image_with_codec<C: crate::coding::UnitCodec + ?Sized>(
        &mut self,
        id: ChunkId,
        image: &EncodedImageAsset<'_>,
        codec: &C,
    ) -> Result<(), EditError> {
        let limits = self.payload_limits;
        self.replace_typed_owned_with(
            id,
            ChunkType::IMAGE,
            || {
                image
                    .preflight_with(&limits, codec)
                    .map_err(|error| image_encode_error_for_edit(error.into()))?;
                Ok(*image)
            },
            |image, existing| {
                existing
                    .equals_encoded(*image)
                    .map_err(|error| image_encode_error_for_edit(error.into()))
            },
            |image| {
                image
                    .encode()
                    .map_err(|error| image_encode_error_for_edit(error.into()))
            },
            EditError::InvalidPayload,
        )
    }

    /// Replaces one IMAGE payload without changing its identity or descriptor.
    ///
    /// Exact canonical bytes are a no-op. Successful changes store one owned
    /// payload and refresh derived primary hints when the node is primary.
    pub(super) fn replace_image(
        &mut self,
        id: ChunkId,
        image: &(impl ImageSource + ?Sized),
    ) -> Result<(), EditError> {
        self.replace_typed_owned_with(
            id,
            ChunkType::IMAGE,
            || {
                let view = image.view().map_err(EditError::InvalidPayload)?;
                view.encoded_len()
                    .map_err(|error| image_encode_error_for_edit(error.into()))?;
                Ok(view)
            },
            |plan, existing| Ok(existing.equals_surface(*plan)),
            |plan| {
                plan.encode()
                    .map_err(|error| image_encode_error_for_edit(error.into()))
            },
            EditError::InvalidPayload,
        )
    }
}

fn encode_image_for_edit(image: &(impl ImageSource + ?Sized)) -> Result<Vec<u8>, EditError> {
    image
        .view()
        .map_err(EditError::InvalidPayload)?
        .encode()
        .map_err(|error| image_encode_error_for_edit(error.into()))
}

fn image_encode_error_for_edit(error: ImageAssetEncodeError) -> EditError {
    match error {
        ImageAssetEncodeError::InvalidPayload(error) => EditError::InvalidPayload(error),
        ImageAssetEncodeError::AllocationFailed => EditError::AllocationFailed,
        ImageAssetEncodeError::BufferTooSmall { .. } => {
            unreachable!("allocating IMAGE encoder has no caller-provided buffer")
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/image/tests.rs"]
mod tests;
