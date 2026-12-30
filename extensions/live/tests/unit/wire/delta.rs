use super::*;

#[cfg(feature = "alloc")]
use alloc::vec;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

/// Construct a valid MIRX v1 chunk-layout container from `(chunk_type, payload)` pairs.
#[cfg(feature = "alloc")]
fn build_synthetic_mirx(chunks: &[(u16, &[u8])]) -> Vec<u8> {
    let table_offset = MIRX_CHUNK_FILE_HEADER_LEN;
    let table_len = chunks.len() * MIRX_CHUNK_TABLE_ENTRY_LEN;
    let mut data_offset = table_offset + table_len;
    let mut total_size = data_offset;
    for (_, payload) in chunks {
        total_size += payload.len();
    }
    let mut out = vec![0u8; total_size];
    out[0..4].copy_from_slice(&MIRX_MAGIC);
    out[4] = MIRX_VERSION_MAJOR;
    out[5] = MIRX_VERSION_MINOR;
    out[6] = MIRX_LAYOUT_CHUNK;
    out[7] = 0;
    out[8..10].copy_from_slice(&(chunks.len() as u16).to_le_bytes());
    out[12..16].copy_from_slice(&(table_offset as u32).to_le_bytes());
    out[16..20].copy_from_slice(&(total_size as u32).to_le_bytes());
    let hdr_crc = crc32(&out[..40]);
    out[40..44].copy_from_slice(&hdr_crc.to_le_bytes());

    for (i, (ty, payload)) in chunks.iter().enumerate() {
        let e = table_offset + i * MIRX_CHUNK_TABLE_ENTRY_LEN;
        out[e..e + 2].copy_from_slice(&ty.to_le_bytes());
        out[e + 4..e + 8].copy_from_slice(&(data_offset as u32).to_le_bytes());
        out[e + 8..e + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        out[data_offset..data_offset + payload.len()].copy_from_slice(payload);
        data_offset += payload.len();
    }
    out
}

#[cfg(feature = "alloc")]
fn decode_with_step(patch: &[u8], base: &[u8], target_len: usize, step: usize) -> Vec<u8> {
    let mut decoder = DeltaDecoder::new(target_len);
    let mut out = Vec::with_capacity(target_len);
    for chunk in patch.chunks(step.max(1)) {
        decoder
            .feed::<()>(chunk, base, |slice| {
                out.extend_from_slice(slice);
                Ok(())
            })
            .unwrap();
    }
    let crc = decoder.finish().unwrap();
    assert_eq!(crc, crc32c(&out));
    out
}

#[test]
#[cfg(feature = "alloc")]
fn chunk_digest_parser_validates_and_matches_zero_alloc_indexer() {
    let mod_payload = b"MRVM_BYTECODE_PAYLOAD_V1";
    let font_payload = vec![0xA5u8; 4096];
    let img_payload = (0..2048).map(|i| (i * 37) as u8).collect::<Vec<_>>();
    let mirx = build_synthetic_mirx(&[
        (0x0010, mod_payload),
        (0x0002, &font_payload),
        (0x0001, &img_payload),
    ]);

    assert_eq!(mirx_chunk_count(&mirx), 3);
    let digests = parse_mirx_chunk_digests(&mirx).unwrap();
    assert_eq!(digests.len(), 3);
    assert_eq!(digests[0].chunk_type, 0x0010);
    assert_eq!(digests[0].size, mod_payload.len() as u32);
    assert_eq!(digests[0].crc32, crc32c(mod_payload));
    assert_eq!(digests[1].chunk_type, 0x0002);
    assert_eq!(digests[1].size, 4096);
    assert_eq!(digests[1].crc32, crc32c(&font_payload));
    assert_eq!(digests[2].chunk_type, 0x0001);
    assert_eq!(digests[2].size, 2048);
    assert_eq!(digests[2].crc32, crc32c(&img_payload));
    assert_eq!(mirx_chunk_digest_at(&mirx, 3), None);

    // Real MIRX chunks end in a 4-byte little-endian IEEE CRC-32 trailer.
    // Verify CRC-32C digests never cancel to a constant across equal-length content edits.
    let with_ieee_trailer = |body: &[u8]| {
        let mut v = body.to_vec();
        v.extend_from_slice(&crc32(body).to_le_bytes());
        v
    };
    let mut img_b = img_payload.clone();
    img_b[123] ^= 0x01;
    let mirx_a = build_synthetic_mirx(&[(0x0001, &with_ieee_trailer(&img_payload))]);
    let mirx_b = build_synthetic_mirx(&[(0x0001, &with_ieee_trailer(&img_b))]);
    assert_eq!(crc32(&mirx_a), crc32(&mirx_b));
    assert_ne!(crc32c(&mirx_a), crc32c(&mirx_b));
    assert_ne!(
        mirx_chunk_digest_at(&mirx_a, 0).unwrap().crc32,
        mirx_chunk_digest_at(&mirx_b, 0).unwrap().crc32
    );

    // Corrupt header CRC -> rejected cleanly.
    let mut bad = mirx.clone();
    bad[40] ^= 0xFF;
    assert_eq!(mirx_chunk_count(&bad), 0);
    assert_eq!(parse_mirx_chunk_digests(&bad), None);

    // Corrupt reserved bytes -> rejected cleanly.
    let mut bad_res = mirx;
    bad_res[10] = 1;
    assert_eq!(mirx_chunk_count(&bad_res), 0);
}

#[test]
#[cfg(feature = "alloc")]
fn two_stage_delta_achieves_high_compression_and_bit_exact_roundtrip() {
    let mut mod_v1: Vec<u8> = (0usize..18_000)
        .map(|i| ((i.wrapping_mul(131) ^ (i >> 3)) & 0xFF) as u8)
        .collect();
    let font = (0usize..96_000)
        .map(|i| ((i.wrapping_mul(73) + 19) & 0xFF) as u8)
        .collect::<Vec<_>>();
    let image = (0usize..64_000)
        .map(|i| ((i.wrapping_mul(29) ^ 0x5A) & 0xFF) as u8)
        .collect::<Vec<_>>();
    let base = build_synthetic_mirx(&[(0x0010, &mod_v1), (0x0002, &font), (0x0001, &image)]);

    // Simulate a realistic 1-line UI edit inside MODULE (insert 12 bytes + edit 4 bytes).
    mod_v1[4000..4004].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    mod_v1.splice(9500..9500, [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    let target = build_synthetic_mirx(&[(0x0010, &mod_v1), (0x0002, &font), (0x0001, &image)]);

    // Full-base Stage A + Stage B delta should shrink ~178 KiB down to well under 512 bytes.
    let patch = encode_delta_if_smaller(&base, &target).expect("delta should be profitable");
    assert!(
        patch.len() < 512,
        "expected < 512 B patch for 1-line edit in {} B bundle, got {} B",
        target.len(),
        patch.len()
    );

    // Verify 1-byte, 7-byte, 224-byte, and full-slice streaming reconstruction.
    for step in [1, 7, 13, 224, patch.len()] {
        let rebuilt = decode_with_step(&patch, &base, target.len(), step);
        assert_eq!(rebuilt, target);
    }

    // Cross-session Stage A chunk-digest-only delta (host doesn't have MODULE bytes).
    let base_digests = parse_mirx_chunk_digests(&base).unwrap();
    let stage_a_patch = encode_delta_from_chunk_digests_if_smaller(&base_digests, &target)
        .expect("chunk-digest delta should save 160 KiB of media");
    assert!(
        stage_a_patch.len() < mod_v1.len() + 256,
        "stage A patch {} B should roughly equal changed MODULE ({} B)",
        stage_a_patch.len(),
        mod_v1.len()
    );
    assert_eq!(
        decode_with_step(&stage_a_patch, &base, target.len(), 224),
        target
    );
}

#[test]
#[cfg(feature = "alloc")]
fn delta_handles_identical_empty_zeros_reordered_chunks_and_random_edits() {
    let chunk_a = (0..2048).map(|i| (i * 11) as u8).collect::<Vec<_>>();
    let chunk_b = (0..4096).map(|i| (i * 23 + 7) as u8).collect::<Vec<_>>();
    let zeros = vec![0u8; 3000];
    let base = build_synthetic_mirx(&[(0x0001, &chunk_a), (0x0002, &chunk_b), (0x0003, &zeros)]);

    // Identical target collapses to a single 9-byte COPY_BASE.
    let same = encode_delta(&base, &base);
    assert_eq!(same.len(), 9);
    assert_eq!(same[0], DELTA_OP_COPY_BASE);
    assert_eq!(decode_with_step(&same, &base, base.len(), 1), base);

    // Reordered chunks still match via Stage A.
    let reordered =
        build_synthetic_mirx(&[(0x0003, &zeros), (0x0002, &chunk_b), (0x0001, &chunk_a)]);
    let reorder_patch = encode_delta(&base, &reordered);
    assert!(reorder_patch.len() < 160);
    assert_eq!(
        decode_with_step(&reorder_patch, &base, reordered.len(), 3),
        reordered
    );

    // Long zero runs compress to 5-byte ZERO_FILL ops even against an empty base.
    let all_zeros = vec![0u8; 10_000];
    let zero_patch = encode_delta(&[], &all_zeros);
    assert_eq!(zero_patch.len(), 5);
    assert_eq!(zero_patch[0], DELTA_OP_ZERO_FILL);
    assert_eq!(
        decode_with_step(&zero_patch, &[], all_zeros.len(), 1),
        all_zeros
    );

    // Deterministic pseudo-random mutations (insert/delete/overwrite/chunk boundary).
    let mut seed: u64 = 0x51A7_9E37_C0DE_BEEF;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut cur = base.clone();
    for _ in 0..24 {
        let mut next = cur.clone();
        let edits = (next_u64() % 6 + 1) as usize;
        for _ in 0..edits {
            match next_u64() % 4 {
                0 if !next.is_empty() => {
                    let pos = (next_u64() as usize) % next.len();
                    next[pos] = next_u64() as u8;
                }
                1 => {
                    let pos = (next_u64() as usize) % (next.len() + 1);
                    let len = (next_u64() % 48 + 1) as usize;
                    let fill: Vec<u8> = (0..len).map(|_| next_u64() as u8).collect();
                    next.splice(pos..pos, fill);
                }
                2 if next.len() > 32 => {
                    let len = ((next_u64() % 40) as usize).min(next.len() - 1);
                    let pos = (next_u64() as usize) % (next.len() - len);
                    next.drain(pos..pos + len);
                }
                _ => {
                    let pos = (next_u64() as usize) % (next.len() + 1);
                    let len = (next_u64() % 24 + 8) as usize;
                    next.splice(pos..pos, vec![0u8; len]);
                }
            }
        }
        let patch = encode_delta(&cur, &next);
        let step = ((next_u64() % 19) + 1) as usize;
        assert_eq!(decode_with_step(&patch, &cur, next.len(), step), next);
        cur = next;
    }
}

#[test]
fn decoder_rejects_all_malformed_and_overflow_inputs_without_panicking() {
    let base = [1u8, 2, 3, 4, 5, 6, 7, 8];

    // Invalid tag byte (0x83..=0xFF).
    for tag in [0x83u8, 0x84, 0xFE, 0xFF] {
        let mut d = DeltaDecoder::new(8);
        assert_eq!(
            d.feed::<()>(&[tag], &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::InvalidTag))
        );
    }

    // Zero-length LITERAL_LONG / ZERO_FILL / COPY_BASE.
    for patch in [
        [DELTA_OP_LITERAL_LONG, 0, 0, 0, 0].as_slice(),
        [DELTA_OP_ZERO_FILL, 0, 0, 0, 0].as_slice(),
        [DELTA_OP_COPY_BASE, 0, 0, 0, 0, 0, 0, 0, 0].as_slice(),
    ] {
        let mut d = DeltaDecoder::new(8);
        assert_eq!(
            d.feed::<()>(patch, &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::ZeroLengthOp))
        );
    }

    // COPY_BASE u32::MAX overflow and out-of-bounds base slice.
    for (off, len) in [(u32::MAX, 1u32), (4, 5), (8, 1), (0, 9), (u32::MAX - 2, 10)] {
        let mut patch = [0u8; 9];
        patch[0] = DELTA_OP_COPY_BASE;
        patch[1..5].copy_from_slice(&off.to_le_bytes());
        patch[5..9].copy_from_slice(&len.to_le_bytes());
        let mut d = DeltaDecoder::new(64);
        assert_eq!(
            d.feed::<()>(&patch, &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::BaseOutOfBounds))
        );
    }

    // Target overflow on LITERAL_SHORT, LITERAL_LONG, COPY_BASE, ZERO_FILL.
    {
        let mut d = DeltaDecoder::new(3);
        assert_eq!(
            d.feed::<()>(&[3, 1, 2, 3, 4], &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::TargetOverflow))
        );
    }
    {
        let mut d = DeltaDecoder::new(3);
        let mut patch = [0u8; 5];
        patch[0] = DELTA_OP_ZERO_FILL;
        patch[1..5].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            d.feed::<()>(&patch, &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::TargetOverflow))
        );
    }
    {
        let mut d = DeltaDecoder::new(3);
        let mut patch = [0u8; 9];
        patch[0] = DELTA_OP_COPY_BASE;
        patch[1..5].copy_from_slice(&0u32.to_le_bytes());
        patch[5..9].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            d.feed::<()>(&patch, &base, |_| Ok(())),
            Err(DeltaFeedError::Delta(DeltaError::TargetOverflow))
        );
    }

    // Truncated op header or literal payload detected in finish().
    {
        let mut d = DeltaDecoder::new(4);
        d.feed::<()>(&[DELTA_OP_COPY_BASE, 0, 0], &base, |_| Ok(()))
            .unwrap();
        assert_eq!(d.finish(), Err(DeltaError::TruncatedOp));
    }
    {
        let mut d = DeltaDecoder::new(4);
        d.feed::<()>(&[3, 1, 2], &base, |_| Ok(())).unwrap();
        assert_eq!(d.finish(), Err(DeltaError::TruncatedOp));
    }
    {
        let mut d = DeltaDecoder::new(4);
        d.feed::<()>(&[1, 1, 2], &base, |_| Ok(())).unwrap();
        assert_eq!(d.finish(), Err(DeltaError::TargetIncomplete));
    }
}
