use alloc::vec::Vec;

use super::payload::resolve_node_payload;
use super::{Document, DocumentChunkRef, EditError};
use crate::module::{ModuleReadError, ModuleRef};
use crate::{ChunkFlags, ChunkId, ChunkType};

impl<'a> DocumentChunkRef<'a> {
    /// Returns this chunk as a zero-copy `MODULE` view.
    pub fn module(&self) -> Result<Option<ModuleRef<'a>>, ModuleReadError> {
        if self.chunk_type() != ChunkType::MODULE {
            return Ok(None);
        }
        let Ok(payload) = resolve_node_payload(self.document(), self.node()) else {
            return Err(ModuleReadError::Truncated {
                needed: crate::module::MODULE_HEADER_MIN_LEN,
                available: 0,
            });
        };
        let Some(bytes) = payload.bytes() else {
            return Err(ModuleReadError::Truncated {
                needed: crate::module::MODULE_HEADER_MIN_LEN,
                available: 0,
            });
        };
        ModuleRef::open(bytes).map(Some)
    }
}

impl Document<'_> {
    /// Appends one checked `MODULE` (`MRVM`) payload with no chunk flags.
    pub fn push_module(&mut self, bytes: Vec<u8>) -> Result<ChunkId, EditError> {
        self.push_module_with_flags(bytes, ChunkFlags::NONE)
    }

    /// Appends one checked `MODULE` (`MRVM`) payload with explicit chunk flags.
    pub fn push_module_with_flags(
        &mut self,
        bytes: Vec<u8>,
        flags: ChunkFlags,
    ) -> Result<ChunkId, EditError> {
        self.push_typed_owned_with(ChunkType::MODULE, flags, || {
            ModuleRef::open(&bytes).map_err(EditError::InvalidModule)?;
            Ok(bytes)
        })
    }
}
