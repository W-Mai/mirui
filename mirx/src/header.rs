#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(test)]
use crate::error::ParseError;

pub const MAGIC: [u8; 4] = *b"MIRX";

/// Current MIRX major version.
pub const VERSION_MAJOR: u8 = 1;

/// Current MIRX minor version.
pub const VERSION_MINOR: u8 = 0;

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const FILE_HEADER_LEN: usize = 8;
pub const FLAT_HEADER_LEN: usize = 28;
pub const CHUNK_FILE_HEADER_LEN: usize = 44;
pub const CHUNK_TABLE_ENTRY_LEN: usize = 16;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Layout {
    Flat = 0x00,
    Chunk = 0x01,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl Layout {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match ret {
                    Some(Layout::Flat) => b == 0x00,
                    Some(Layout::Chunk) => b == 0x01,
                    None => b != 0x00 && b != 0x01,
                },
    ))]
    pub const fn from_u8(b: u8) -> Option<Self> {
        Some(match b {
            0x00 => Self::Flat,
            0x01 => Self::Chunk,
            _ => return None,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match self {
                    Layout::Flat => ret == 0x00,
                    Layout::Chunk => ret == 0x01,
                },
    ))]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Flat => 0x00,
            Self::Chunk => 0x01,
        }
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileHeader {
    pub version_major: u8,
    pub version_minor: u8,
    pub layout: Layout,
    pub flags: u8,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl FileHeader {
    #[cfg(test)]
    pub fn parse(buf: &[u8]) -> Result<Self, ParseError> {
        if buf.len() < FILE_HEADER_LEN {
            return Err(ParseError::Truncated);
        }
        if buf[0..4] != MAGIC {
            return Err(ParseError::BadMagic);
        }
        let version_major = buf[4];
        let version_minor = buf[5];
        if version_major != VERSION_MAJOR || version_minor != VERSION_MINOR {
            return Err(ParseError::UnsupportedVersion {
                major: version_major,
                minor: version_minor,
            });
        }
        let layout = Layout::from_u8(buf[6]).ok_or(ParseError::UnknownLayout(buf[6]))?;
        let flags = buf[7];
        if flags != 0 {
            return Err(ParseError::ReservedNonZero);
        }
        Ok(Self {
            version_major,
            version_minor,
            layout,
            flags,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ensures
            final(out)[0] == b'M' && final(out)[1] == b'I' && final(out)[2] == b'R' && final(out)[3] == b'X',
            final(out)[4] == self.version_major,
            final(out)[5] == self.version_minor,
            final(out)[6] == verus_proofs::spec_layout_u8(self.layout),
            final(out)[7] == self.flags,
    ))]
    pub fn write_into(&self, out: &mut [u8; FILE_HEADER_LEN]) {
        out[0] = b'M';
        out[1] = b'I';
        out[2] = b'R';
        out[3] = b'X';
        out[4] = self.version_major;
        out[5] = self.version_minor;
        out[6] = self.layout.to_u8();
        out[7] = self.flags;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatHeader {
    pub file: FileHeader,
    pub color_format: u8,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub header_crc32: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkFileHeader {
    pub file: FileHeader,
    pub chunk_count: u16,
    pub chunk_table_offset: u32,
    pub file_size: u32,
    pub primary_chunk_type: u16,
    pub primary_sample_layout: u16,
    pub primary_width: u32,
    pub primary_height: u32,
    pub primary_stride: u32,
    pub header_crc32: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkEntry {
    pub chunk_type: u16,
    pub chunk_flags: u16,
    pub chunk_offset: u32,
    pub chunk_size: u32,
}

impl ChunkEntry {
    /// Bit 0 marks critical chunks; unknown critical chunks must be rejected.
    pub const FLAG_CRITICAL: u16 = 1 << 0;

    #[cfg(test)]
    pub(crate) const fn is_critical(&self) -> bool {
        self.chunk_flags & Self::FLAG_CRITICAL != 0
    }
}

pub mod chunk_type {
    pub const IMAGE: u16 = 0x0001;
    pub const FRAMES: u16 = 0x0002;
    pub const VECTOR: u16 = 0x0003;
    pub const FONT: u16 = 0x0004;
    pub const MODULE: u16 = 0x0005;
    pub const AUDIO: u16 = 0x0006;
    pub const META: u16 = 0x0010;
    pub const PALETTE: u16 = 0x0080;
}

#[cfg(test)]
#[path = "../tests/unit/header.rs"]
mod tests;

#[cfg(verus_keep_ghost)]
#[path = "../proofs/verus/header.rs"]
mod verus_proofs;
