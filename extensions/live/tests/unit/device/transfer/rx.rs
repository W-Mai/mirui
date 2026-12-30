use super::*;

#[test]
fn mapped_replacements_do_not_overwrite_prefixes_or_pin_failed_candidates() {
    let mut limits = LiveLimits::mcu_256k();
    limits.max_module_bytes = 128 * 1024;
    let mut rx = RxTransfer::new();
    rx.set_storage(
        super::super::storage::MappedStorage::new(mirui::core::storage::MemoryStorage::new()),
        16,
    );
    let window = usize::from(limits.max_chunk_bytes) * usize::from(limits.window_size);
    let available = Some(limits.min_free_heap_reserve + window);
    let mut first = None;
    for n in [65_535, 65_536, 65_537, 131_072] {
        let payload = alloc::vec![n as u8;n];
        rx.begin("a", n, 0, &limits, available, 0).unwrap();
        rx.write_chunk(0, b"bad", 10).unwrap();
        rx.begin("a", n, crc32(&payload), &limits, available, 11)
            .unwrap();
        assert_eq!(rx.buf.len(), window);
        assert_eq!(rx.write_chunk(0, &payload[..127], 13), Ok(127));
        assert_eq!(rx.write_chunk(0, &payload[..127], 5000), Ok(127));
        assert_eq!(
            rx.write_chunk(0, &[12; 127], 5000),
            Err(StatusCode::InvalidPayload)
        );
        assert!(rx.is_stalled(5000, 1000));
        assert_eq!(
            rx.write_chunk(125, &payload[125..200], 5001),
            Err(StatusCode::OutOfOrder)
        );
        assert_eq!(
            rx.write_chunk(127, &[], 5001),
            Err(StatusCode::InvalidPayload)
        );
        for chunk in payload[127..].chunks(224) {
            rx.write_chunk(rx.received(), chunk, 5002).unwrap();
        }
        assert_eq!(rx.write_chunk(n - 224, &payload[n - 224..], 7), Ok(n));
        assert_eq!(
            rx.write_chunk(0, &payload[..5], 7),
            Err(StatusCode::OutOfOrder)
        );
        let (_, bytes) = rx.verify_and_take().unwrap();
        assert_eq!(&*bytes, payload);
        assert_eq!(bytes.buffer_bytes(), 0);
        first.get_or_insert(bytes);
        rx.begin("b", n, 0, &limits, available, 0).unwrap();
        rx.write_chunk(0, &payload, 1).unwrap();
        assert!(matches!(rx.verify_and_take(), Err(StatusCode::CrcMismatch)));
    }
    assert_eq!(first.unwrap().len(), 65_535);
    assert_eq!(
        rx.begin("a", 131_073, 1, &limits, available, 0),
        Err(StatusCode::TooLarge)
    );
    rx.begin(
        "a",
        3,
        crc32(b"abc"),
        &limits,
        Some(limits.min_free_heap_reserve + 3),
        0,
    )
    .unwrap();
    assert!(!rx.mapped);
    rx.abort();
    rx.begin("a", 1024, 0, &limits, available, 0).unwrap();
    assert!(rx.mapped);
    rx.abort();
}

#[test]
fn retired_buffer_is_charged_only_once_and_released_on_abort() {
    let limits = LiveLimits::mcu_256k();
    let mut rx = RxTransfer::new();
    let size = limits.max_module_bytes;
    let reserve = limits.min_free_heap_reserve;
    let old = alloc::vec![0xff;size];
    let ptr = old.as_ptr();
    rx.recycle(old);
    rx.begin("watch", size, 0, &limits, Some(reserve), 1)
        .unwrap();
    assert_eq!(rx.buf.as_ptr(), ptr);
    assert!(rx.buf.iter().all(|&b| b == 0));
    rx.abort();
    assert_eq!(rx.buf.capacity(), 0);
    rx.recycle(alloc::vec![0;size]);
    assert_eq!(
        rx.begin("watch", size, 0, &limits, Some(reserve - 1), 2),
        Err(StatusCode::OutOfMemory)
    );
    assert_eq!(rx.buf.capacity(), 0);
    rx.recycle(alloc::vec![0;size]);
    rx.begin("clock", 128, 0, &limits, Some(reserve), 3)
        .unwrap();
    assert_eq!(rx.buf.capacity(), 128);
}

#[test]
fn growth_room_respects_the_live_heap_budget_and_small_payloads() {
    let limits = LiveLimits::mcu_256k();
    let max = limits.max_module_bytes;
    let free = max + limits.min_free_heap_reserve;
    for (len, available, expected) in [
        (max / 4, Some(free), max / 4),
        (max / 2, Some(free), max),
        (max / 2, Some(free - 1), max / 2),
        (max / 2, None, max / 2),
    ] {
        let mut rx = RxTransfer::new();
        rx.begin("watch", len, 0, &limits, available, 0).unwrap();
        assert_eq!(rx.buf.len(), len);
        assert_eq!(rx.buf.capacity(), expected);
    }
}

#[test]
fn largest_mcu_package_reuses_the_receive_allocation() {
    let limits = LiveLimits::mcu_256k();
    let max = 64 * 1024;
    assert_eq!(limits.max_module_bytes, max);
    let mut rx = RxTransfer::new();
    let payload = alloc::vec![0x5a; max];
    let available = max + limits.min_free_heap_reserve;
    rx.begin("watch", max, crc32(&payload), &limits, Some(available), 0)
        .unwrap();
    let start = rx.buf.as_ptr();
    for (i, chunk) in payload.chunks(256).enumerate() {
        rx.write_chunk(i * 256, chunk, 1).unwrap();
    }
    let (_, package) = rx.verify_and_take().unwrap();
    assert_eq!(rx.buf.capacity(), 0);
    assert!(!rx.is_active());
    assert_eq!(package.as_slice().as_ptr(), start);
    let mounted = package.clone();
    drop(package);
    rx.begin("second", 8, 0, &limits, None, 2).unwrap();
    assert_eq!(mounted.as_slice().as_ptr(), start);
    assert_eq!(mounted.as_slice(), payload);
}

#[test]
fn restarting_a_full_size_upload_reuses_the_active_buffer() {
    let limits = LiveLimits::mcu_256k();
    let size = limits.max_module_bytes;
    let mut rx = RxTransfer::new();
    rx.begin("old", size, 0, &limits, None, 0).unwrap();
    rx.write_chunk(0, b"partial", 1).unwrap();
    let start = rx.buf.as_ptr();
    let payload = alloc::vec![0xa5; size];
    let free = Some(limits.min_free_heap_reserve);
    rx.begin("new", size, crc32(&payload), &limits, free, 10)
        .unwrap();
    assert_eq!(rx.buf.as_ptr(), start);
    assert_eq!(rx.received(), 0);
    assert!(!rx.is_stalled(10, 5));
    assert_eq!(rx.write_chunk(7, b"old", 11), Err(StatusCode::OutOfOrder));
    rx.write_chunk(0, &payload, 12).unwrap();
    let (token, package) = rx.verify_and_take().unwrap();
    assert_eq!(token, "new");
    assert_eq!(package.as_slice(), payload);
}

#[test]
fn replacing_an_active_upload_can_release_a_large_buffer() {
    let limits = LiveLimits::mcu_256k();
    let mut rx = RxTransfer::new();
    rx.begin("large", limits.max_module_bytes, 0, &limits, None, 0)
        .unwrap();
    rx.begin("small", 128, 0, &limits, Some(0), 1).unwrap();
    assert_eq!(rx.buf.capacity(), 128);
}

#[test]
fn restarting_cannot_spend_the_heap_reserve() {
    let limits = LiveLimits::mcu_256k();
    let mut rx = RxTransfer::new();
    for growth in [0, 1] {
        rx.begin("old", 1024, 0, &limits, None, 0).unwrap();
        let free = limits.min_free_heap_reserve + growth - 1;
        assert_eq!(
            rx.begin("new", 1024 + growth, 0, &limits, Some(free), 1),
            Err(StatusCode::OutOfMemory)
        );
        assert!(!rx.is_active());
        assert_eq!(rx.buf.capacity(), 0);
    }
}

#[test]
fn replacing_an_incomplete_transfer_reserves_the_entire_new_length() {
    let limits = LiveLimits::mcu_256k();
    let mut rx = RxTransfer::new();
    let old = 16 * 1024;
    let new = old + 1;
    rx.begin("old", old, 0, &limits, None, 0).unwrap();
    rx.write_chunk(0, b"first", 1).unwrap();
    let available = new - old + limits.min_free_heap_reserve;
    rx.begin("new", new, 0, &limits, Some(available), 2)
        .unwrap();
    assert_eq!(rx.received(), 0);
    assert_eq!(rx.buf.len(), new);
    assert!(
        rx.buf.capacity() <= limits.max_module_bytes,
        "reserved {} bytes",
        rx.buf.capacity()
    );
    assert!(rx.buf.iter().all(|b| *b == 0));
    assert_eq!(
        rx.begin("limit", limits.max_module_bytes + 1, 0, &limits, None, 4),
        Err(StatusCode::TooLarge)
    );
    rx.begin("retry", 2, crc32(b"ok"), &limits, None, 5)
        .unwrap();
    rx.write_chunk(0, b"ok", 6).unwrap();
    let (token, bytes) = rx.verify_and_take().unwrap();
    assert_eq!(token, "retry");
    assert_eq!(bytes.as_slice(), b"ok");
}

#[test]
fn delta_transfer_ram_and_mapped_reconstruct_bit_exact_with_retransmissions() {
    use crate::wire::{DELTA_OP_COPY_BASE, encode_delta};

    let mut limits = LiveLimits::mcu_256k();
    limits.max_module_bytes = 64 * 1024;
    let base_vec: Vec<u8> = (0usize..12_000)
        .map(|i| (i.wrapping_mul(41) ^ 0x3C) as u8)
        .collect();
    let mut target_vec = base_vec.clone();
    target_vec[300..312].copy_from_slice(b"HELLO_DELTA!");
    target_vec.splice(6000..6000, [0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    let patch = encode_delta(&base_vec, &target_vec);
    assert!(
        patch.len() < 200,
        "unexpected large patch {} B",
        patch.len()
    );

    let base = SharedBytes::from(base_vec.clone());

    for mapped in [false, true] {
        let mut rx = RxTransfer::new();
        if mapped {
            rx.set_storage(
                super::super::storage::MappedStorage::new(
                    mirui::core::storage::MemoryStorage::new(),
                ),
                16,
            );
        }
        rx.begin_delta(
            "delta_app",
            base.clone(),
            target_vec.len(),
            crc32c(&target_vec),
            patch.len(),
            crc32(&patch),
            &limits,
            None,
            10,
        )
        .unwrap();
        assert_eq!(rx.mapped, mapped);

        // Stream in 19-byte fragments, exercising exact retransmission + bad duplicate + OOO.
        let mut off = 0usize;
        for chunk in patch.chunks(19) {
            let next = rx.write_chunk(off, chunk, 20).unwrap();
            assert_eq!(next, off + chunk.len());
            // Exact duplicate retransmission must succeed without double-applying ops.
            assert_eq!(rx.write_chunk(off, chunk, 5000), Ok(next));
            // Conflicting retransmission must be rejected.
            let mut corrupted = chunk.to_vec();
            corrupted[0] ^= 0xFF;
            assert_eq!(
                rx.write_chunk(off, &corrupted, 5000),
                Err(StatusCode::InvalidPayload)
            );
            off = next;
        }
        let (tok, rebuilt) = rx.verify_and_take().unwrap();
        assert_eq!(tok, "delta_app");
        assert_eq!(rebuilt.as_slice(), target_vec.as_slice());
    }

    // Corrupted patch opcode aborts cleanly without leaving rx active.
    let mut rx = RxTransfer::new();
    let bad_patch = [DELTA_OP_COPY_BASE, 0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0];
    rx.begin_delta(
        "bad",
        base.clone(),
        target_vec.len(),
        crc32c(&target_vec),
        bad_patch.len(),
        crc32(&bad_patch),
        &limits,
        None,
        0,
    )
    .unwrap();
    assert_eq!(
        rx.write_chunk(0, &bad_patch, 1),
        Err(StatusCode::InvalidPayload)
    );
    assert!(!rx.is_active());

    // Loaned buffer (checkpoint-parked reload) must reject delta with BaseMismatch.
    let mut loaned_rx = RxTransfer::new();
    loaned_rx.lend(alloc::vec![0u8; 4096]);
    assert_eq!(
        loaned_rx.begin_delta(
            "loaned",
            base,
            target_vec.len(),
            crc32c(&target_vec),
            patch.len(),
            crc32(&patch),
            &limits,
            None,
            0,
        ),
        Err(StatusCode::BaseMismatch)
    );
}
