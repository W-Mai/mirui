use alloc::vec::Vec;

use super::payload::resolve_node_payload;
use super::raw::{PayloadInput, RawChunkInput, RawChunkPolicy};
use super::{ChunkAccessError, Document, DocumentChunkRef, EditError};
use crate::module::{ModuleReadError, ModuleView};
use crate::payload::image::ImagePayloadError;
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a zero-copy `MODULE` view.
    pub fn module(&self) -> Result<ModuleView<'a>, ChunkAccessError<ModuleReadError>> {
        if self.chunk_type() != ChunkType::MODULE {
            return Err(ChunkAccessError::UnexpectedChunkType {
                expected: ChunkType::MODULE,
                actual: self.chunk_type(),
            });
        }
        let payload = resolve_node_payload(self.document(), self.node())
            .map_err(|_| ChunkAccessError::NonContiguousPayload)?;
        let bytes = payload
            .bytes()
            .ok_or(ChunkAccessError::NonContiguousPayload)?;
        ModuleView::open(bytes).map_err(ChunkAccessError::InvalidPayload)
    }
}

impl<'a> Document<'a> {
    /// Appends a typed borrowed [`ModuleView`] without copying or re-encoding
    /// its payload.
    pub fn push_module_view(&mut self, module: ModuleView<'a>) -> Result<ChunkId, EditError> {
        self.push_module_view_with_flags(module, ChunkFlags::NONE)
    }

    /// Appends a typed borrowed [`ModuleView`] with explicit chunk flags
    /// without copying or re-encoding its payload.
    pub fn push_module_view_with_flags(
        &mut self,
        module: ModuleView<'a>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_raw(RawChunkInput {
            chunk_type: ChunkType::MODULE,
            flags,
            payload: PayloadInput::Borrowed(module.bytes()),
            policy: RawChunkPolicy::infer(),
        })
    }

    pub(super) fn replace_module_view(
        &mut self,
        id: ChunkId,
        module: ModuleView<'a>,
    ) -> Result<(), EditError> {
        self.replace_typed_borrowed_with(
            id,
            ChunkType::MODULE,
            module.bytes(),
            |bytes, _| {
                ModuleView::open(bytes)
                    .map(|_| ())
                    .map_err(EditError::InvalidModule)
            },
            module_edit_resolution_error,
        )
    }
}

impl Document<'_> {
    /// Appends one checked `MODULE` (`MRVM`) payload with no chunk flags.
    pub fn push_module(&mut self, bytes: &[u8]) -> Result<ChunkId, EditError> {
        self.push_module_with_flags(bytes, ChunkFlags::NONE)
    }

    /// Appends one checked `MODULE` (`MRVM`) payload with explicit chunk flags.
    pub fn push_module_with_flags(
        &mut self,
        bytes: &[u8],
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_typed_owned_with(ChunkType::MODULE, flags, || {
            ModuleView::open(bytes).map_err(EditError::InvalidModule)?;
            copy_bytes(bytes)
        })
    }

    pub(super) fn replace_module(&mut self, id: ChunkId, bytes: &[u8]) -> Result<(), EditError> {
        self.replace_typed_owned_with(
            id,
            ChunkType::MODULE,
            || {
                ModuleView::open(bytes).map_err(EditError::InvalidModule)?;
                Ok(bytes)
            },
            |payload, existing| {
                Ok(existing
                    .bytes()
                    .is_some_and(|existing| existing == *payload))
            },
            copy_bytes,
            module_edit_resolution_error,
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

fn module_edit_resolution_error(_: ImagePayloadError) -> EditError {
    EditError::NonContiguousPayload {
        chunk_type: ChunkType::MODULE,
    }
}
