use super::{ContainerHeader, Reader};
use crate::{ChunkRef, PrimaryHints};

impl<'a> Reader<'a> {
    /// Resolves the first table entry matching the wire primary type.
    pub fn primary(&self) -> Option<ChunkRef<'a>> {
        let chunk_type = self.header.primary_type()?;
        self.chunks().find(|chunk| chunk.chunk_type() == chunk_type)
    }

    /// Returns the raw primary display hints without normalizing legacy or
    /// future values.
    pub const fn primary_hints(&self) -> PrimaryHints {
        match self.header {
            ContainerHeader::Flat(header) => PrimaryHints::new(
                crate::image::SampleLayout::new(header.color_format as u16),
                header.width,
                header.height,
                header.stride,
            ),
            ContainerHeader::Chunk(header) => PrimaryHints::new(
                crate::image::SampleLayout::new(header.primary_sample_layout),
                header.primary_width,
                header.primary_height,
                header.primary_stride,
            ),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/reader/primary.rs"]
mod tests;
