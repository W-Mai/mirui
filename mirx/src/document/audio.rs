use alloc::vec::Vec;

use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, EditError};
use crate::audio::{AudioReadError, AudioView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a zero-copy, validated `AUDIO` view.
    pub fn audio(&self) -> Result<AudioView<'a>, ChunkAccessError<AudioReadError>> {
        if self.chunk_type() != ChunkType::AUDIO {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::AUDIO,
                actual: self.chunk_type(),
            });
        }
        let payload = resolve_node_payload(self.document(), self.node())
            .map_err(|_| ChunkAccessError::NonContiguousPayload)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        AudioView::open(bytes, &self.document().payload_limits)
            .map_err(ChunkAccessError::InvalidPayload)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`AudioView`] without copying or re-encoding its payload.
    pub fn push_audio_view(&mut self, audio: AudioView<'a>) -> Result<ChunkId, EditError> {
        self.push_audio_view_with_flags(audio, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`AudioView`] with explicit chunk flags without copying.
    pub fn push_audio_view_with_flags(
        &mut self,
        audio: AudioView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::AUDIO,
            flags,
            payload: PayloadInput::Borrowed(audio.bytes()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_audio_view(
        &mut self,
        id: ChunkId,
        audio: AudioView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::AUDIO,
            audio.bytes(),
            |bytes, limits| {
                AudioView::open(bytes, limits)
                    .map(|_| ())
                    .map_err(EditError::InvalidAudio)
            },
            audio_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Appends one checked `AUDIO` (`MRAU`) payload with no chunk flags.
    pub fn push_audio(&mut self, bytes: &[u8]) -> Result<ChunkId, EditError> {
        self.push_audio_with_flags(bytes, ChunkFlags::NONE)
    }

    /// Appends one checked `AUDIO` (`MRAU`) payload with explicit chunk flags.
    pub fn push_audio_with_flags(
        &mut self,
        bytes: &[u8],
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::AUDIO, flags, || {
            AudioView::open(bytes, &limits).map_err(EditError::InvalidAudio)?;
            copy_bytes(bytes)
        })
    }

    pub(super) fn replace_audio(&mut self, id: ChunkId, bytes: &[u8]) -> Result<(), EditError> {
        let limits = self.payload_limits;
        self.replace_typed_owned_with(
            id,
            ChunkType::AUDIO,
            || {
                AudioView::open(bytes, &limits).map_err(EditError::InvalidAudio)?;
                Ok(bytes)
            },
            |payload, existing| {
                Ok(existing
                    .bytes()
                    .is_some_and(|existing| existing == *payload))
            },
            copy_bytes,
            audio_edit_resolution_error,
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

fn audio_edit_resolution_error(_: ImagePayloadError) -> EditError {
    EditError::NonContiguousPayload {
        chunk_type: ChunkType::AUDIO,
    }
}
