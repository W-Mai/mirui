use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, DocumentState, EditError};
use crate::meta::{Meta, MetaDecodeError, MetaEncodeError, MetaView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a borrowed META view.
    pub fn meta(&self) -> Result<MetaView<'a>, ChunkAccessError<MetaDecodeError>> {
        if self.chunk_type() != ChunkType::META {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::META,
                actual: self.chunk_type(),
            });
        }
        let payload = resolve_node_payload(self.document(), self.node())
            .map_err(meta_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        MetaView::open(bytes, &self.document().payload_limits).map_err(map_meta_access_error)
    }

    /// Decodes this chunk into an owned META value.
    pub fn decode_meta(&self) -> Result<Meta, ChunkAccessError<MetaDecodeError>> {
        let view = self.meta()?;
        view.decode(&self.document().payload_limits)
            .map_err(map_meta_access_error)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`MetaView`] without decoding or re-encoding
    /// its payload.
    pub fn push_meta_view(&mut self, meta: MetaView<'a>) -> Result<ChunkId, EditError> {
        self.push_meta_view_with_flags(meta, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`MetaView`] with explicit chunk flags without
    /// decoding or re-encoding its payload.
    pub fn push_meta_view_with_flags(
        &mut self,
        meta: MetaView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::META,
            flags,
            payload: PayloadInput::Borrowed(meta.payload()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_meta_view(
        &mut self,
        id: ChunkId,
        meta: MetaView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::META,
            meta.payload(),
            |bytes, limits| {
                MetaView::open(bytes, limits)
                    .map(|_| ())
                    .map_err(invalid_meta_decode_error)
            },
            meta_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Resolves one validated, zero-allocation META view by stable identity.
    ///
    /// The document's retained resource profile bounds the entry scan and
    /// aggregate key/value bytes. Preserved trailing bytes do not block reads.
    pub(super) fn meta_at(
        &self,
        id: ChunkId,
    ) -> Result<MetaView<'_>, ChunkAccessError<MetaDecodeError>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return Err(ChunkAccessError::ChunkLayoutRequired);
        };
        let node = chunks
            .chunks
            .iter()
            .find(|node| node.id == id)
            .ok_or(ChunkAccessError::InvalidChunkId)?;
        if node.chunk_type != ChunkType::META {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::META,
                actual: node.chunk_type,
            });
        }

        let payload = resolve_node_payload(self, node).map_err(meta_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        MetaView::open(bytes, &self.payload_limits).map_err(map_meta_access_error)
    }

    /// Appends one checked META payload with no chunk flags.
    pub fn push_meta(&mut self, meta: &Meta) -> Result<ChunkId, EditError> {
        self.push_meta_with_flags(meta, ChunkFlags::NONE)
    }

    /// Appends one checked META payload with explicit chunk flags.
    ///
    /// Structural gates and retained resource limits are checked before one
    /// canonical payload allocation is committed.
    pub fn push_meta_with_flags(
        &mut self,
        meta: &Meta,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::META, flags, || {
            let plan = meta.payload_plan().map_err(EditError::InvalidMeta)?;
            plan.validate_limits(&limits)
                .map_err(invalid_meta_decode_error)?;
            plan.payload_to_vec().map_err(meta_encode_error_for_edit)
        })
    }

    /// Replaces one META payload without changing its identity or descriptor.
    ///
    /// Exact canonical bytes are a no-op. Successful changes preserve entry
    /// order and duplicate keys in one owned canonical payload.
    pub(super) fn replace_meta(&mut self, id: ChunkId, meta: &Meta) -> Result<(), EditError> {
        let limits = self.payload_limits;
        self.replace_typed_owned_with(
            id,
            ChunkType::META,
            || {
                let plan = meta.payload_plan().map_err(EditError::InvalidMeta)?;
                plan.validate_limits(&limits)
                    .map_err(invalid_meta_decode_error)?;
                Ok(plan)
            },
            |plan, existing| {
                Ok(existing
                    .bytes()
                    .is_some_and(|payload| (*plan).equals_payload(payload)))
            },
            |plan| plan.payload_to_vec().map_err(meta_encode_error_for_edit),
            meta_edit_resolution_error,
        )
    }

    pub(super) fn begin_meta_edit(&mut self, id: ChunkId) -> Result<Meta, EditError> {
        self.ensure_mutable()?;
        let limits = self.payload_limits;
        let view = self.meta_at(id).map_err(meta_access_error_for_edit)?;
        Meta::decode_view_with_limits(view, &limits).map_err(invalid_meta_decode_error)
    }
}

fn map_meta_access_error(error: MetaDecodeError) -> ChunkAccessError<MetaDecodeError> {
    match error {
        MetaDecodeError::AllocationFailed => ChunkAccessError::AllocationFailed,
        error => ChunkAccessError::InvalidPayload(error),
    }
}

fn invalid_meta_decode_error(error: MetaDecodeError) -> EditError {
    match error {
        MetaDecodeError::AllocationFailed => EditError::AllocationFailed,
        error => EditError::InvalidMeta(MetaEncodeError::InvalidPayload(error)),
    }
}

fn meta_encode_error_for_edit(error: MetaEncodeError) -> EditError {
    match error {
        MetaEncodeError::AllocationFailed
        | MetaEncodeError::InvalidPayload(MetaDecodeError::AllocationFailed) => {
            EditError::AllocationFailed
        }
        error => EditError::InvalidMeta(error),
    }
}

fn meta_access_resolution_error(_: ImagePayloadError) -> ChunkAccessError<MetaDecodeError> {
    ChunkAccessError::InvalidPayload(MetaDecodeError::SizeOverflow)
}

fn meta_edit_resolution_error(_: ImagePayloadError) -> EditError {
    invalid_meta_decode_error(MetaDecodeError::SizeOverflow)
}

fn meta_access_error_for_edit(error: ChunkAccessError<MetaDecodeError>) -> EditError {
    match error {
        ChunkAccessError::ChunkLayoutRequired => EditError::ChunkLayoutRequired,
        ChunkAccessError::InvalidChunkId => EditError::InvalidChunkId,
        ChunkAccessError::UnexpectedChunkType { .. } => EditError::InvalidChunkType,
        ChunkAccessError::NonContiguousPayload => EditError::NonContiguousPayload {
            chunk_type: ChunkType::META,
        },
        ChunkAccessError::InvalidPayload(error) => invalid_meta_decode_error(error),
        ChunkAccessError::AllocationFailed => EditError::AllocationFailed,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/meta.rs"]
mod tests;
