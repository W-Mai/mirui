#![doc = include_str!("../README.md")]
#![no_std]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

mod alignment;
pub mod audio;
#[cfg(test)]
mod chunk;
pub mod coding;
mod crc32;
pub mod document;
mod error;
pub mod extension;
#[cfg(test)]
mod flat;
pub mod font;
mod format;
#[path = "payload/frames.rs"]
pub mod frames;
mod header;
pub mod image;
pub(crate) mod media;
#[path = "payload/meta.rs"]
pub mod meta;
mod model;
pub mod module;
#[path = "payload/palette.rs"]
pub mod palette;
mod path;
mod payload;
pub mod reader;
pub mod scene;
pub mod types;
mod wire;

pub(crate) use alignment::ByteAlignment;
#[cfg(test)]
pub(crate) use chunk::{ImageChunkInput, encode_chunk_image, encode_chunks};
pub(crate) use crc32::compute as crc32;
pub use document::{Document, DocumentChunkMut, DocumentChunkRef};
#[cfg(test)]
pub(crate) use flat::{FlatImageInput, encode_flat};
pub(crate) use format::ColorFormat;
pub use header::Layout;
pub(crate) use header::{
    CHUNK_FILE_HEADER_LEN, CHUNK_TABLE_ENTRY_LEN, FILE_HEADER_LEN, FLAT_HEADER_LEN, VERSION_MAJOR,
    VERSION_MINOR,
};
pub use model::{ChunkFlags, ChunkId, ChunkType, InvalidChunkType, PrimaryHints};
pub(crate) use payload::image::{FlatImageAsset, FlatImageView, ImagePayloadError};
pub use reader::{ChunkRef, Reader};
pub(crate) use reader::{PayloadLimits, ReadOptions, TrailingBytesPolicy};

/// Includes a `.mirx` file as `&'static [u8]`, optionally aligned in `.rodata`
/// to any power-of-two byte boundary (for example `align = 64` for XIP/DMA).
///
/// Relative paths resolve identically to [`core::include_bytes!`].
#[macro_export]
macro_rules! include_mirx {
    ($path:literal) => {
        ::core::include_bytes!($path)
    };
    (align = $align:literal, $path:literal) => {{
        #[repr(C, align($align))]
        struct Aligned<T: ?Sized>(T);
        const DATA: &Aligned<[u8]> = &Aligned(*::core::include_bytes!($path));
        &DATA.0
    }};
}

/// Constructs a zero-initialized mutable byte buffer aligned to any power-of-two
/// byte boundary, implementing `Deref<Target = [u8]>`, `DerefMut`, `AsRef<[u8]>`,
/// and `AsMut<[u8]>`.
///
/// Suitable for small stack workspaces on `no_std` targets. Large DMA buffers
/// should live in static `.bss`/`.dma_ram` storage rather than on an MCU stack.
#[macro_export]
macro_rules! aligned_bytes {
    (align = $align:literal, $len:expr) => {{
        #[repr(C, align($align))]
        struct Aligned([u8; $len]);
        impl ::core::ops::Deref for Aligned {
            type Target = [u8];
            #[inline(always)]
            fn deref(&self) -> &[u8] {
                &self.0
            }
        }
        impl ::core::ops::DerefMut for Aligned {
            #[inline(always)]
            fn deref_mut(&mut self) -> &mut [u8] {
                &mut self.0
            }
        }
        impl ::core::convert::AsRef<[u8]> for Aligned {
            #[inline(always)]
            fn as_ref(&self) -> &[u8] {
                &self.0
            }
        }
        impl ::core::convert::AsMut<[u8]> for Aligned {
            #[inline(always)]
            fn as_mut(&mut self) -> &mut [u8] {
                &mut self.0
            }
        }
        Aligned([0u8; $len])
    }};
}
