use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, DocumentState, EditError};
use crate::palette::{Palette, PaletteDecodeError, PaletteEncodeError, PaletteView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a borrowed PALETTE view.
    pub fn palette(&self) -> Result<PaletteView<'a>, ChunkAccessError<PaletteDecodeError>> {
        if self.chunk_type() != ChunkType::PALETTE {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::PALETTE,
                actual: self.chunk_type(),
            });
        }
        let payload = resolve_node_payload(self.document(), self.node())
            .map_err(palette_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        PaletteView::open(bytes, &self.document().payload_limits).map_err(map_palette_access_error)
    }

    /// Decodes this chunk into an owned PALETTE value.
    pub fn decode_palette(&self) -> Result<Palette, ChunkAccessError<PaletteDecodeError>> {
        let view = self.palette()?;
        view.decode(&self.document().payload_limits)
            .map_err(map_palette_access_error)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`PaletteView`] without decoding or re-encoding
    /// its payload.
    pub fn push_palette_view(&mut self, palette: PaletteView<'a>) -> Result<ChunkId, EditError> {
        self.push_palette_view_with_flags(palette, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`PaletteView`] with explicit chunk flags
    /// without decoding or re-encoding its payload.
    pub fn push_palette_view_with_flags(
        &mut self,
        palette: PaletteView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::PALETTE,
            flags,
            payload: PayloadInput::Borrowed(palette.payload()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_palette_view(
        &mut self,
        id: ChunkId,
        palette: PaletteView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::PALETTE,
            palette.payload(),
            |bytes, limits| {
                PaletteView::open(bytes, limits)
                    .map(|_| ())
                    .map_err(invalid_palette_decode_error)
            },
            palette_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Resolves one validated, zero-allocation PALETTE view by stable identity.
    ///
    /// The document's retained resource profile bounds the color scan.
    /// Preserved trailing bytes do not block reads.
    pub(super) fn palette_at(
        &self,
        id: ChunkId,
    ) -> Result<PaletteView<'_>, ChunkAccessError<PaletteDecodeError>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return Err(ChunkAccessError::ChunkLayoutRequired);
        };
        let node = chunks
            .chunks
            .iter()
            .find(|node| node.id == id)
            .ok_or(ChunkAccessError::InvalidChunkId)?;
        if node.chunk_type != ChunkType::PALETTE {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::PALETTE,
                actual: node.chunk_type,
            });
        }

        let payload = resolve_node_payload(self, node).map_err(palette_access_resolution_error)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        PaletteView::open(bytes, &self.payload_limits).map_err(map_palette_access_error)
    }

    /// Appends one checked PALETTE payload with no chunk flags.
    pub fn push_palette(&mut self, palette: &Palette) -> Result<ChunkId, EditError> {
        self.push_palette_with_flags(palette, ChunkFlags::NONE)
    }

    /// Appends one checked PALETTE payload with explicit chunk flags.
    ///
    /// Structural gates and retained resource limits are checked before one
    /// canonical payload allocation is committed.
    pub fn push_palette_with_flags(
        &mut self,
        palette: &Palette,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        let limits = self.payload_limits;
        self.push_typed_owned_with(ChunkType::PALETTE, flags, || {
            let plan = palette.payload_plan().map_err(EditError::InvalidPalette)?;
            plan.validate_limits(&limits)
                .map_err(invalid_palette_decode_error)?;
            plan.payload_to_vec().map_err(palette_encode_error_for_edit)
        })
    }

    /// Replaces one PALETTE payload without changing its identity or descriptor.
    ///
    /// Exact canonical bytes are a no-op. Successful changes preserve color
    /// order and duplicates in one owned canonical payload.
    pub(super) fn replace_palette(
        &mut self,
        id: ChunkId,
        palette: &Palette,
    ) -> Result<(), EditError> {
        let limits = self.payload_limits;
        self.replace_typed_owned_with(
            id,
            ChunkType::PALETTE,
            || {
                let plan = palette.payload_plan().map_err(EditError::InvalidPalette)?;
                plan.validate_limits(&limits)
                    .map_err(invalid_palette_decode_error)?;
                Ok(plan)
            },
            |plan, existing| {
                Ok(existing
                    .bytes()
                    .is_some_and(|payload| (*plan).equals_payload(payload)))
            },
            |plan| plan.payload_to_vec().map_err(palette_encode_error_for_edit),
            palette_edit_resolution_error,
        )
    }

    pub(super) fn begin_palette_edit(&mut self, id: ChunkId) -> Result<Palette, EditError> {
        self.ensure_mutable()?;
        let limits = self.payload_limits;
        let view = self.palette_at(id).map_err(palette_access_error_for_edit)?;
        Palette::decode_view_with_limits(view, &limits).map_err(invalid_palette_decode_error)
    }
}

fn map_palette_access_error(error: PaletteDecodeError) -> ChunkAccessError<PaletteDecodeError> {
    match error {
        PaletteDecodeError::AllocationFailed => ChunkAccessError::AllocationFailed,
        error => ChunkAccessError::InvalidPayload(error),
    }
}

fn invalid_palette_decode_error(error: PaletteDecodeError) -> EditError {
    match error {
        PaletteDecodeError::AllocationFailed => EditError::AllocationFailed,
        error => EditError::InvalidPalette(PaletteEncodeError::InvalidPayload(error)),
    }
}

fn palette_encode_error_for_edit(error: PaletteEncodeError) -> EditError {
    match error {
        PaletteEncodeError::AllocationFailed
        | PaletteEncodeError::InvalidPayload(PaletteDecodeError::AllocationFailed) => {
            EditError::AllocationFailed
        }
        error => EditError::InvalidPalette(error),
    }
}

fn palette_access_resolution_error(_: ImagePayloadError) -> ChunkAccessError<PaletteDecodeError> {
    ChunkAccessError::InvalidPayload(PaletteDecodeError::SizeOverflow)
}

fn palette_edit_resolution_error(_: ImagePayloadError) -> EditError {
    invalid_palette_decode_error(PaletteDecodeError::SizeOverflow)
}

fn palette_access_error_for_edit(error: ChunkAccessError<PaletteDecodeError>) -> EditError {
    match error {
        ChunkAccessError::ChunkLayoutRequired => EditError::ChunkLayoutRequired,
        ChunkAccessError::InvalidChunkId => EditError::InvalidChunkId,
        ChunkAccessError::UnexpectedChunkType { .. } => EditError::InvalidChunkType,
        ChunkAccessError::NonContiguousPayload => EditError::NonContiguousPayload {
            chunk_type: ChunkType::PALETTE,
        },
        ChunkAccessError::InvalidPayload(error) => invalid_palette_decode_error(error),
        ChunkAccessError::AllocationFailed => EditError::AllocationFailed,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/palette.rs"]
mod tests;
