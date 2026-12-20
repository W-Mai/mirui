//! Zero-copy view for `ChunkType::MODULE` (`MRVM` bytecode module payloads).

use crate::wire::read_u16_le;

/// Four-byte magic prefix identifying a `mirvm` bytecode payload.
pub const MODULE_MAGIC: [u8; 4] = *b"MRVM";

/// Supported major wire version of `MRVM` payloads.
pub const MODULE_FORMAT_MAJOR: u16 = 1;

/// Minimum envelope header length:
/// - `[0..4]`: `MRVM` magic
/// - `[4..6]`: format major version (u16 LE)
/// - `[6..8]`: format minor version (u16 LE)
/// - `[8..16]`: 64-bit `mirui-schema` ABI fingerprint (u64 LE)
pub const MODULE_HEADER_MIN_LEN: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ModuleReadError {
    Truncated { needed: usize, available: usize },
    BadMagic,
    UnsupportedVersion { major: u16, minor: u16 },
}

impl core::fmt::Display for ModuleReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { needed, available } => write!(
                f,
                "truncated MRVM module payload: needed {needed} bytes, available {available}"
            ),
            Self::BadMagic => f.write_str("invalid MRVM module magic"),
            Self::UnsupportedVersion { major, minor } => {
                write!(f, "unsupported MRVM module version {major}.{minor}")
            }
        }
    }
}

impl core::error::Error for ModuleReadError {}

/// Zero-copy borrowed view of one `ChunkType::MODULE` payload inside a MIRX file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleView<'a> {
    bytes: &'a [u8],
    format_major: u16,
    format_minor: u16,
    abi_fingerprint: u64,
}

impl<'a> ModuleView<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, ModuleReadError> {
        if bytes.len() < MODULE_HEADER_MIN_LEN {
            return Err(ModuleReadError::Truncated {
                needed: MODULE_HEADER_MIN_LEN,
                available: bytes.len(),
            });
        }
        if bytes[..4] != MODULE_MAGIC {
            return Err(ModuleReadError::BadMagic);
        }
        let format_major = read_u16_le(bytes, 4).expect("checked length >= 16");
        let format_minor = read_u16_le(bytes, 6).expect("checked length >= 16");
        if format_major != MODULE_FORMAT_MAJOR {
            return Err(ModuleReadError::UnsupportedVersion {
                major: format_major,
                minor: format_minor,
            });
        }
        let abi_fingerprint =
            u64::from_le_bytes(bytes[8..16].try_into().expect("checked length >= 16"));
        Ok(Self {
            bytes,
            format_major,
            format_minor,
            abi_fingerprint,
        })
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub const fn format_major(self) -> u16 {
        self.format_major
    }

    pub const fn format_minor(self) -> u16 {
        self.format_minor
    }

    pub const fn abi_fingerprint(self) -> u64 {
        self.abi_fingerprint
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::{ChunkType, Document, PayloadLimits, Reader};

    fn sample_mrvm(fingerprint: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(MODULE_HEADER_MIN_LEN + body.len());
        out.extend_from_slice(&MODULE_MAGIC);
        out.extend_from_slice(&MODULE_FORMAT_MAJOR.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&fingerprint.to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn module_chunk_round_trips_zero_copy_with_crc_and_preflight() {
        let payload = sample_mrvm(0x1234_5678_9abc_def0, b"bytecode-body");
        let mut doc = Document::new();
        let id = doc.push_module(&payload).unwrap();
        doc.set_primary(id).unwrap();
        let bytes = doc
            .encode(&crate::document::EncodeOptions::default())
            .unwrap();

        let reader = Reader::open(&bytes).unwrap();
        reader
            .validate_known_payloads(&PayloadLimits::EMBEDDED)
            .unwrap();
        let primary = reader.primary().unwrap();
        assert_eq!(primary.chunk_type(), ChunkType::MODULE);
        let module = primary.module().unwrap().unwrap();
        assert_eq!(module.format_major(), MODULE_FORMAT_MAJOR);
        assert_eq!(module.format_minor(), 0);
        assert_eq!(module.abi_fingerprint(), 0x1234_5678_9abc_def0);
        assert_eq!(module.bytes(), payload.as_slice());

        // Verify zero-copy pointer lies directly inside the input MIRX byte buffer.
        let start = bytes.as_ptr() as usize;
        let end = start + bytes.len();
        let ptr = module.bytes().as_ptr() as usize;
        assert!(ptr >= start && ptr + module.bytes().len() <= end);
    }

    #[test]
    fn module_rejects_bad_magic_truncation_and_unknown_major() {
        assert_eq!(
            ModuleView::open(b"MRV"),
            Err(ModuleReadError::Truncated {
                needed: MODULE_HEADER_MIN_LEN,
                available: 3,
            })
        );
        assert_eq!(ModuleView::open(&[0u8; 16]), Err(ModuleReadError::BadMagic));

        let mut bad_ver = sample_mrvm(1, &[]);
        bad_ver[4..6].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            ModuleView::open(&bad_ver),
            Err(ModuleReadError::UnsupportedVersion { major: 2, minor: 0 })
        );
    }
}
