use super::*;
use crate::wire::crc32;
use alloc::vec::Vec;

#[test]
fn fragmented_heap_can_rollback_in_the_original_allocation() {
    let limits = LiveLimits::mcu_256k();
    let len = 48 * 1024 - 24;
    let free = Some(limits.max_module_bytes + limits.min_free_heap_reserve);
    let mut service = TransferService::new();
    let source = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    let msg = ModuleBegin {
        transfer: TransferId {
            session: 1,
            number: 1,
        },
        total_len: len as u32,
        crc32: crc32(&source),
        token: "watch",
    };
    assert_eq!(service.begin(msg, &limits, free, 0), StatusCode::Ok);
    service.rx.write_chunk(0, &source, 0).unwrap();
    let (_, package) = service.rx.verify_and_take().unwrap();
    let ptr = package.as_slice().as_ptr();
    service.current_mirx = Some(package.clone());
    // Borrowing is forbidden until every VM and asset reference is gone.
    assert!(!service.park(len, free, &limits));
    drop(package);
    assert!(!service.park(len, Some(len + limits.min_free_heap_reserve - 1), &limits));
    for reason in ["abort", "crc", "invalid"] {
        assert!(service.park(limits.max_module_bytes, free, &limits));
        let edit = b"rejected";
        let next = ModuleBegin {
            total_len: edit.len() as u32,
            crc32: crc32(edit) ^ u32::from(reason == "crc"),
            ..msg
        };
        assert_eq!(service.begin(next, &limits, free, 1), StatusCode::Ok);
        service.rx.write_chunk(0, edit, 1).unwrap();
        match reason {
            "abort" => service.abort_upload(),
            "crc" => assert_eq!(service.rx.verify_and_take(), Err(StatusCode::CrcMismatch)),
            _ => service.current_mirx = Some(service.rx.verify_and_take().unwrap().1),
        }
        service.unpark().unwrap();
        let restored = service.current_mirx.as_ref().unwrap().as_slice();
        assert_eq!(restored.as_ptr(), ptr);
        assert_eq!(restored, source);
    }
}
