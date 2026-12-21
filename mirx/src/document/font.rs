use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, DocumentState, EditError};
use crate::font::{Font, FontError, FontView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a borrowed FONT view.
    pub fn font(&self) -> Result<FontView<'a>, ChunkAccessError<FontError>> {
        if self.chunk_type() != ChunkType::FONT {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FONT,
                actual: self.chunk_type(),
            });
        }
        resolve_node_payload(self.document(), self.node())
            .map_err(font_access_resolution_error)?
            .font_view(&self.document().payload_limits)
            .map_err(map_font_access_error)
    }

    /// Decodes this chunk into an owned FONT value.
    pub fn decode_font(&self) -> Result<Font, ChunkAccessError<FontError>> {
        if self.chunk_type() != ChunkType::FONT {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FONT,
                actual: self.chunk_type(),
            });
        }
        self.font()?;
        let payload = resolve_node_payload(self.document(), self.node())
            .map_err(font_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        Font::decode_with_limits(bytes, &self.document().payload_limits)
            .map_err(map_font_access_error)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`FontView`] without decoding or re-encoding
    /// its payload.
    pub fn push_font_view(&mut self, font: FontView<'a>) -> Result<ChunkId, EditError> {
        self.push_font_view_with_flags(font, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`FontView`] with explicit chunk flags without
    /// decoding or re-encoding its payload.
    pub fn push_font_view_with_flags(
        &mut self,
        font: FontView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::FONT,
            flags,
            payload: PayloadInput::Borrowed(font.payload_bytes()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_font_view(
        &mut self,
        id: ChunkId,
        font: FontView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::FONT,
            font.payload_bytes(),
            |bytes, limits| {
                FontView::open(bytes, limits)
                    .and_then(|view| view.preflight(limits))
                    .map_err(font_encode_error_for_edit)
            },
            font_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Resolves and bounded-decodes one FONT node by its stable identity.
    ///
    /// The document's retained [`crate::PayloadLimits`] profile bounds both owned
    /// FONT metadata and stored bytes. Preserved trailing bytes do not block typed reads.
    pub(super) fn decode_font_at(&self, id: ChunkId) -> Result<Font, ChunkAccessError<FontError>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return Err(ChunkAccessError::ChunkLayoutRequired);
        };
        let node = chunks
            .chunks
            .iter()
            .find(|node| node.id == id)
            .ok_or(ChunkAccessError::InvalidChunkId)?;
        if node.chunk_type != ChunkType::FONT {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::FONT,
                actual: node.chunk_type,
            });
        }

        let payload = resolve_node_payload(self, node).map_err(font_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        payload
            .font_view(&self.payload_limits)
            .map_err(map_font_access_error)?;
        Font::decode_with_limits(bytes, &self.payload_limits).map_err(map_font_access_error)
    }

    /// Appends one checked FONT payload with no chunk flags.
    pub fn push_font(&mut self, font: &Font) -> Result<ChunkId, EditError> {
        self.push_font_with_flags(font, ChunkFlags::NONE)
    }

    /// Appends one checked FONT payload with explicit chunk flags.
    ///
    /// Structural gates and the document's retained resource profile are
    /// checked before one canonical payload allocation is committed.
    pub fn push_font_with_flags(
        &mut self,
        font: &Font,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::FONT, flags, || {
            font.preflight(&limits)
                .map_err(font_encode_error_for_edit)?;
            font.encode().map_err(font_encode_error_for_edit)
        })
    }

    /// Replaces one FONT payload without changing its identity or descriptor.
    ///
    /// Exact canonical bytes are a no-op. A semantically equivalent payload
    /// with offset gaps is rewritten into canonical contiguous form.
    pub(super) fn replace_font(&mut self, id: ChunkId, font: &Font) -> Result<(), EditError> {
        let limits = self.payload_limits;
        self.replace_typed_owned_with(
            id,
            ChunkType::FONT,
            || {
                font.preflight(&limits)
                    .map_err(font_encode_error_for_edit)?;
                Ok(font)
            },
            |plan, existing| {
                let Some(bytes) = existing.bytes() else {
                    return Ok(false);
                };
                if !plan
                    .matches_payload(bytes)
                    .map_err(font_encode_error_for_edit)?
                {
                    return Ok(false);
                }
                Ok(existing.font_view(&limits).is_ok())
            },
            |plan| plan.encode().map_err(font_encode_error_for_edit),
            font_edit_resolution_error,
        )
    }

    pub(super) fn begin_font_edit(&mut self, id: ChunkId) -> Result<Font, EditError> {
        self.ensure_mutable()?;
        self.decode_font_at(id).map_err(font_access_error_for_edit)
    }
}

fn map_font_access_error(error: FontError) -> ChunkAccessError<FontError> {
    match error {
        FontError::AllocationFailed => ChunkAccessError::AllocationFailed,
        error => ChunkAccessError::InvalidPayload(error),
    }
}

fn font_encode_error_for_edit(error: FontError) -> EditError {
    match error {
        FontError::AllocationFailed => EditError::AllocationFailed,
        error => EditError::InvalidFont(error),
    }
}

fn font_access_resolution_error(_: ImagePayloadError) -> ChunkAccessError<FontError> {
    ChunkAccessError::InvalidPayload(FontError::SizeOverflow)
}

fn font_edit_resolution_error(_: ImagePayloadError) -> EditError {
    font_encode_error_for_edit(FontError::SizeOverflow)
}

fn font_access_error_for_edit(error: ChunkAccessError<FontError>) -> EditError {
    match error {
        ChunkAccessError::ChunkLayoutRequired => EditError::ChunkLayoutRequired,
        ChunkAccessError::InvalidChunkId => EditError::InvalidChunkId,
        ChunkAccessError::UnexpectedChunkType { .. } => EditError::InvalidChunkType,
        ChunkAccessError::NonContiguousPayload => EditError::NonContiguousPayload {
            chunk_type: ChunkType::FONT,
        },
        ChunkAccessError::InvalidPayload(error) => font_encode_error_for_edit(error),
        ChunkAccessError::AllocationFailed => EditError::AllocationFailed,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/font/tests.rs"]
mod tests;
