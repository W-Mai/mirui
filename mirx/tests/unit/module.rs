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
