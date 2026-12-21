use super::*;

#[test]
fn iosurface_create_partial_pack_and_readback_matches_bgra_layout() {
    let mut handle = IoSurfaceHandle::new(10, 6).expect("create macOS IOSurface");
    let fmt = unsafe { IOSurfaceGetPixelFormat(handle.raw) };
    assert_eq!(fmt, PIXEL_FORMAT_BGRA);
    assert!(handle.bytes_per_row >= 40);

    let mut src = alloc::vec![0u8; 10 * 6 * 4];
    // Pixel (3, 2) = RGBA(0x12, 0x34, 0x56, 0x80)
    let p = (2 * 10 + 3) * 4;
    src[p..p + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x80]);
    // Pixel (4, 2) = RGBA(0xAA, 0xBB, 0xCC, 0xFF)
    let q = (2 * 10 + 4) * 4;
    src[q..q + 4].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xFF]);

    let rect = PhysicalRect::new(3, 2, 2, 1).unwrap();
    let rect2 = PhysicalRect::new(8, 5, 1, 1).unwrap();
    let p2 = (5 * 10 + 8) * 4;
    src[p2..p2 + 4].copy_from_slice(&[0x10, 0x20, 0x30, 0xFF]);
    handle
        .write_rgba_rects(&src, 10, &[rect, rect2])
        .expect("write disjoint partial damage rects");

    unsafe {
        assert_eq!(IOSurfaceLock(handle.raw, 1, ptr::null_mut()), 0);
        let base = IOSurfaceGetBaseAddress(handle.raw).cast::<u8>();
        let bpr = handle.bytes_per_row;
        let row2 = core::slice::from_raw_parts(base.add(2 * bpr), bpr);
        // Untouched neighbor (2, 2) stays zeroed.
        assert_eq!(&row2[2 * 4..3 * 4], &[0, 0, 0, 0]);
        // Written pixels are BGRA with opaque alpha 0xFF.
        assert_eq!(&row2[3 * 4..4 * 4], &[0x56, 0x34, 0x12, 0xFF]);
        assert_eq!(&row2[4 * 4..5 * 4], &[0xCC, 0xBB, 0xAA, 0xFF]);
        assert_eq!(&row2[5 * 4..6 * 4], &[0, 0, 0, 0]);
        let row5 = core::slice::from_raw_parts(base.add(5 * bpr), bpr);
        assert_eq!(&row5[7 * 4..8 * 4], &[0, 0, 0, 0]);
        assert_eq!(&row5[8 * 4..9 * 4], &[0x30, 0x20, 0x10, 0xFF]);
        assert_eq!(IOSurfaceUnlock(handle.raw, 1, ptr::null_mut()), 0);
    }
}
