use alloc::vec::Vec;

#[cfg(test)]
use super::DocumentState;
use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, EditError};
use crate::frames::{EncodedFrames, FramesError, FramesView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a borrowed FRAMES view.
    pub fn frames(&self) -> Result<FramesView<'a>, ChunkAccessError<FramesError>> {
        if self.chunk_type() != ChunkType::FRAMES {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FRAMES,
                actual: self.chunk_type(),
            });
        }
        resolve_node_payload(self.document(), self.node())
            .map_err(frames_access_resolution_error)?
            .frames_view(&self.document().payload_limits)
            .map_err(Into::into)
    }
}

impl<'a> Document<'a> {
    /// Appends a borrowed FRAMES payload without decoding or re-encoding it.
    pub fn push_frames_view(&mut self, frames: FramesView<'a>) -> Result<ChunkId, EditError> {
        self.push_frames_view_with_flags(frames, ChunkFlags::NONE)
    }

    /// Appends a borrowed FRAMES payload with explicit chunk flags.
    pub fn push_frames_view_with_flags(
        &mut self,
        frames: FramesView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::FRAMES,
            flags,
            payload: PayloadInput::Borrowed(frames.payload_bytes()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_frames_view(
        &mut self,
        id: ChunkId,
        frames: FramesView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::FRAMES,
            frames.payload_bytes(),
            validate_frames,
            frames_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Resolves one validated, zero-allocation FRAMES view by stable identity.
    ///
    /// The view retains the source file position so declared input alignment
    /// is checked against the actual chunk placement.
    #[cfg(test)]
    pub(super) fn frames(
        &self,
        id: ChunkId,
    ) -> Result<FramesView<'_>, ChunkAccessError<FramesError>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return Err(ChunkAccessError::ChunkLayoutRequired);
        };
        let node = chunks
            .chunks
            .iter()
            .find(|node| node.id == id)
            .ok_or(ChunkAccessError::InvalidChunkId)?;
        if node.chunk_type != ChunkType::FRAMES {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FRAMES,
                actual: node.chunk_type,
            });
        }

        let payload = resolve_node_payload(self, node).map_err(frames_access_resolution_error)?;
        payload
            .frames_view(&self.payload_limits)
            .map_err(Into::into)
    }

    /// Appends one finished FRAMES sequence with no chunk flags.
    pub fn push_frames(&mut self, frames: &EncodedFrames) -> Result<ChunkId, EditError> {
        self.push_frames_with_flags(frames, ChunkFlags::NONE)
    }

    /// Appends one finished FRAMES sequence with explicit chunk flags.
    pub fn push_frames_with_flags(
        &mut self,
        frames: &EncodedFrames,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::FRAMES, flags, || {
            let bytes = frames.payload();
            validate_frames(bytes, &limits)?;
            copy_bytes(bytes)
        })
    }

    /// Replaces one FRAMES sequence without changing chunk identity or flags.
    pub(super) fn replace_frames(
        &mut self,
        id: ChunkId,
        frames: &EncodedFrames,
    ) -> Result<(), EditError> {
        let limits = self.payload_limits;
        let bytes = frames.payload();
        self.replace_typed_owned_with(
            id,
            ChunkType::FRAMES,
            || {
                validate_frames(bytes, &limits)?;
                Ok(bytes)
            },
            |payload, existing| {
                Ok(existing
                    .bytes()
                    .is_some_and(|existing| existing == *payload))
            },
            copy_bytes,
            frames_edit_resolution_error,
        )
    }
}

fn copy_bytes(bytes: &[u8]) -> Result<Vec<u8>, EditError> {
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(bytes.len())
        .map_err(|_| EditError::AllocationFailed)?;
    owned.extend_from_slice(bytes);
    Ok(owned)
}

fn validate_frames(payload: &[u8], limits: &crate::PayloadLimits) -> Result<(), EditError> {
    FramesView::open(payload, limits)
        .and_then(FramesView::validate_data)
        .map_err(EditError::InvalidFrames)
}

fn frames_access_resolution_error(_: ImagePayloadError) -> ChunkAccessError<FramesError> {
    ChunkAccessError::NonContiguousPayload
}

fn frames_edit_resolution_error(_: ImagePayloadError) -> EditError {
    EditError::NonContiguousPayload {
        chunk_type: ChunkType::FRAMES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::EncodeOptions;
    use crate::frames::{FrameEncodingSet, FrameSequence, FramesEncoder};
    use crate::image::{ColorDescription, SampleLayout, SurfaceDescriptor};
    use crate::meta::Meta;
    use crate::{PayloadLimits, Reader};

    fn encoded(value: u8, input_alignment: u32) -> EncodedFrames {
        let sequence = FrameSequence::new(2, 1_000, 40)
            .unwrap()
            .with_max_delta_frames(1)
            .unwrap();
        let surface =
            SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
        let profiles = FrameEncodingSet::lossless()
            .with_rle(false)
            .with_pixel(false)
            .with_lz4(false)
            .with_reversible_frequency(false)
            .with_delta(false);
        let mut encoder = FramesEncoder::new(sequence, surface)
            .unwrap()
            .with_profiles(profiles)
            .unwrap()
            .with_input_alignment(crate::ByteAlignment::new(input_alignment).unwrap())
            .unwrap();
        encoder.push(&[value, value + 1]).unwrap();
        encoder.push(&[value + 2, value + 3]).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn typed_insert_access_and_replacement_share_the_sectioned_contract() {
        let mut document = Document::new();
        let first = encoded(1, 1);
        let id = document.push_frames(&first).unwrap();
        let view = document.get(id).unwrap().frames().unwrap();
        assert_eq!(view.sequence().frame_count(), 2);
        assert_eq!(view.surface().sample_layout(), SampleLayout::A8);

        let second = encoded(10, 1);
        document
            .get_mut(id)
            .unwrap()
            .replace_frames(&second)
            .unwrap();
        assert_eq!(
            document
                .get(id)
                .unwrap()
                .frames()
                .unwrap()
                .sequence()
                .frame_count(),
            2
        );
        assert_eq!(document.get(id).unwrap().id(), id);
    }

    #[test]
    fn writer_places_aligned_frame_data_at_an_absolute_address() {
        let mut document = Document::new();
        let aligned = encoded(1, 64);
        document.push_frames(&aligned).unwrap();
        let bytes = document.encode(&EncodeOptions::new()).unwrap();
        let reader = Reader::open(&bytes).unwrap();
        reader
            .validate_known_payloads(&PayloadLimits::HOST)
            .unwrap();
        let chunk = reader.chunks().next().unwrap();
        let frames = chunk.frames(&PayloadLimits::HOST).unwrap().unwrap();
        assert_eq!(
            frames.input_alignment().map(crate::ByteAlignment::get),
            Ok(64)
        );
        assert_eq!(
            frames.media().validate_file_alignment(
                chunk.payload_offset(),
                crate::ByteAlignment::new(64).unwrap(),
            ),
            Ok(())
        );
    }

    #[test]
    fn typed_access_rejects_other_chunk_types_and_unknown_ids() {
        let mut document = Document::new();
        let meta = Meta::new();
        let meta_id = document.push_meta(&meta).unwrap();
        assert!(matches!(
            document.frames(meta_id),
            Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FRAMES,
                actual: ChunkType::META
            })
        ));
        assert_eq!(
            document.frames(ChunkId::new(99)),
            Err(ChunkAccessError::InvalidChunkId)
        );
    }
}
