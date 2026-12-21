use alloc::vec::Vec;
use core::fmt;
use core::iter::FusedIterator;
use core::slice;

use super::payload::{encode_error_for_image, resolve_node_payload};
use super::{ChunkNode, Document, DocumentChunkMut, DocumentState, EncodeError, PayloadStorage};
use crate::{ChunkFlags, ChunkId, ChunkType};

/// Logical provenance of a document payload.
///
/// Provenance is independent of whether the document borrows or owns its input
/// allocation. The representation is private so document internals remain
/// encapsulated.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct PayloadOrigin(u8);

impl PayloadOrigin {
    /// Payload retained from the input supplied when the document was opened.
    pub const ORIGINAL_SOURCE: Self = Self(0);
    /// Bytes borrowed independently of the document's input source.
    pub const BORROWED: Self = Self(1);
    /// Bytes owned by the document independently of its input source.
    pub const OWNED: Self = Self(2);
    /// Bytes produced from a structured payload representation.
    pub const SYNTHESIZED: Self = Self(3);
}

impl fmt::Debug for PayloadOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match *self {
            Self::ORIGINAL_SOURCE => "OriginalSource",
            Self::BORROWED => "Borrowed",
            Self::OWNED => "Owned",
            Self::SYNTHESIZED => "Synthesized",
            _ => "Unknown",
        };
        formatter.write_str(name)
    }
}

/// Immutable view of one chunk in an editable document.
#[derive(Clone, Copy)]
pub struct DocumentChunkRef<'a> {
    document: &'a Document<'a>,
    node: &'a ChunkNode<'a>,
}

impl<'a> DocumentChunkRef<'a> {
    pub(super) const fn document(&self) -> &'a Document<'a> {
        self.document
    }

    pub(super) const fn node(&self) -> &'a ChunkNode<'a> {
        self.node
    }

    pub const fn id(&self) -> ChunkId {
        self.node.id
    }

    pub const fn chunk_type(&self) -> ChunkType {
        self.node.chunk_type
    }

    pub const fn flags(&self) -> ChunkFlags {
        self.node.flags
    }

    pub const fn payload_origin(&self) -> PayloadOrigin {
        match &self.node.payload {
            PayloadStorage::SourceRange(_) => PayloadOrigin::ORIGINAL_SOURCE,
            PayloadStorage::Borrowed(_) => PayloadOrigin::BORROWED,
            PayloadStorage::Owned(_) => PayloadOrigin::OWNED,
            PayloadStorage::PromotedFlat => PayloadOrigin::SYNTHESIZED,
        }
    }

    /// Returns the encoded payload bytes when they already exist.
    pub fn payload_bytes(&self) -> Option<&'a [u8]> {
        resolve_node_payload(self.document, self.node).ok()?.bytes()
    }

    /// Returns the encoded payload length.
    ///
    /// The fallible result also supports payload representations whose encoded
    /// size must be planned before bytes are materialized.
    pub fn payload_len(&self) -> Result<usize, EncodeError> {
        resolve_node_payload(self.document, self.node)
            .map_err(encode_error_for_image)?
            .encoded_len()
    }

    /// Copies the complete encoded payload into caller-provided storage.
    ///
    /// The output remains unchanged when validation fails or when `out` is too
    /// short. Bytes after the returned payload length are untouched.
    pub fn copy_payload_into(&self, out: &mut [u8]) -> Result<usize, EncodeError> {
        resolve_node_payload(self.document, self.node)
            .map_err(encode_error_for_image)?
            .copy_into(out)
    }

    /// Materializes the complete encoded payload after computing its full size.
    pub fn payload_to_vec(&self) -> Result<Vec<u8>, EncodeError> {
        resolve_node_payload(self.document, self.node)
            .map_err(encode_error_for_image)?
            .to_vec()
    }

    /// Opens this chunk as a typed self-contained extension chunk `T`.
    pub fn extension<T: crate::extension::ExtensionChunk<'a>>(
        &self,
    ) -> Result<T, super::ChunkAccessError<T::Error>> {
        if self.chunk_type() != T::CHUNK_TYPE {
            return Err(super::ChunkAccessError::UnexpectedChunkType {
                expected: T::CHUNK_TYPE,
                actual: self.chunk_type(),
            });
        }
        let payload = resolve_node_payload(self.document, self.node)
            .map_err(|_| super::ChunkAccessError::NonContiguousPayload)?;
        let (bytes, payload_offset) = match payload {
            super::payload::ResolvedNodePayload::Contiguous { bytes, placement } => (
                bytes,
                match placement {
                    super::payload::PayloadPlacement::Fixed(offset) => offset,
                    super::payload::PayloadPlacement::Unplaced => 0,
                },
            ),
            super::payload::ResolvedNodePayload::PromotedImage(_) => {
                return Err(super::ChunkAccessError::NonContiguousPayload);
            }
        };
        let index = match &self.document.state {
            DocumentState::Chunk(chunks) => chunks
                .chunks
                .iter()
                .position(|node| node.id == self.node.id)
                .unwrap_or(0),
            DocumentState::Flat(_) => 0,
        };
        let chunk_ref = crate::ChunkRef::new(
            index,
            self.node.chunk_type,
            self.node.flags,
            payload_offset,
            bytes,
        );
        T::open_chunk(chunk_ref, &self.document.payload_limits)
            .map_err(super::ChunkAccessError::InvalidPayload)
    }
}

/// Lazy iterator over document chunks in table order.
#[derive(Clone)]
pub struct ChunkIter<'a> {
    document: &'a Document<'a>,
    nodes: slice::Iter<'a, ChunkNode<'a>>,
}

impl<'a> ChunkIter<'a> {
    fn new(document: &'a Document<'a>, nodes: &'a [ChunkNode<'a>]) -> Self {
        Self {
            document,
            nodes: nodes.iter(),
        }
    }

    fn view(&self, node: &'a ChunkNode<'a>) -> DocumentChunkRef<'a> {
        DocumentChunkRef {
            document: self.document,
            node,
        }
    }
}

impl<'a> Iterator for ChunkIter<'a> {
    type Item = DocumentChunkRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.nodes.next()?;
        Some(self.view(node))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.nodes.size_hint()
    }
}

impl DoubleEndedIterator for ChunkIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let node = self.nodes.next_back()?;
        Some(self.view(node))
    }
}

impl ExactSizeIterator for ChunkIter<'_> {}
impl FusedIterator for ChunkIter<'_> {}

/// Lazy iterator over chunks with one requested type.
#[derive(Clone)]
pub struct ChunksOfType<'a> {
    inner: ChunkIter<'a>,
    chunk_type: ChunkType,
}

impl<'a> Iterator for ChunksOfType<'a> {
    type Item = DocumentChunkRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner
            .find(|chunk| chunk.chunk_type() == self.chunk_type)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.inner.len()))
    }
}

impl DoubleEndedIterator for ChunksOfType<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.inner
            .rfind(|chunk| chunk.chunk_type() == self.chunk_type)
    }
}

impl FusedIterator for ChunksOfType<'_> {}

impl<'source> Document<'source> {
    /// Iterates over all chunks in table order without allocating.
    pub fn chunks(&self) -> ChunkIter<'_> {
        let nodes = match &self.state {
            DocumentState::Chunk(chunks) => chunks.chunks.as_slice(),
            DocumentState::Flat(_) => &[],
        };
        ChunkIter::new(self, nodes)
    }

    /// Looks up a chunk by its stable document-session identity.
    pub fn get(&self, id: ChunkId) -> Option<DocumentChunkRef<'_>> {
        self.chunks().find(|chunk| chunk.id() == id)
    }

    /// Looks up a chunk for descriptor or payload editing.
    pub fn get_mut(&mut self, id: ChunkId) -> Option<DocumentChunkMut<'_, 'source>> {
        let DocumentState::Chunk(chunks) = &self.state else {
            return None;
        };
        let index = chunks.chunks.iter().position(|node| node.id == id)?;
        Some(DocumentChunkMut::new(self, index))
    }

    /// Iterates over chunks of `chunk_type` in table order without allocating.
    pub fn chunks_of_type(&self, chunk_type: ChunkType) -> ChunksOfType<'_> {
        ChunksOfType {
            inner: self.chunks(),
            chunk_type,
        }
    }

    /// Returns the selected primary chunk identity, when present.
    pub const fn primary(&self) -> Option<ChunkId> {
        match &self.state {
            DocumentState::Chunk(chunks) => chunks.primary,
            DocumentState::Flat(_) => None,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/query.rs"]
mod tests;
