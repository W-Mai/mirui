use super::{MEDIA_CRC_LEN, MEDIA_HEADER_LEN, MEDIA_SECTION_LEN, MediaLayout};

#[kani::proof]
fn proof_media_layout_parse_untrusted() {
    let header: [u8; 8] = kani::any();
    let header_len: usize = kani::any();
    kani::assume(header_len <= 8);
    let payload_len: usize = kani::any();

    if let Ok(layout) = MediaLayout::parse(&header[..header_len], payload_len) {
        assert_eq!(header_len, MEDIA_HEADER_LEN);
        assert!(payload_len <= u32::MAX as usize);
        let dir = layout.directory_range();
        assert_eq!(dir.start, MEDIA_HEADER_LEN);
        assert_eq!(
            dir.end - dir.start,
            usize::from(layout.header().section_count()) * MEDIA_SECTION_LEN
        );
        match layout.checksum_trailer() {
            Some(trailer) => {
                assert!(!layout.header().flags().has_indexed_integrity());
                assert_eq!(trailer.end - trailer.start, MEDIA_CRC_LEN);
                assert_eq!(trailer.end, payload_len);
                assert!(dir.end <= trailer.start);
            }
            None => {
                assert!(layout.header().flags().has_indexed_integrity());
                assert!(dir.end <= payload_len);
            }
        }
    }
}

#[kani::proof]
fn proof_section_scan_enforces_order_and_disjointness() {
    let header: [u8; 8] = kani::any();
    let payload_len: usize = kani::any();
    kani::assume(payload_len <= 256);

    let Ok(layout) = MediaLayout::parse(&header, payload_len) else {
        return;
    };
    kani::assume(layout.header().section_count() == 2);

    let rec0: [u8; MEDIA_SECTION_LEN] = kani::any();
    let rec1: [u8; MEDIA_SECTION_LEN] = kani::any();
    let mut scan = layout.sections();

    let before0 = scan;
    let Ok(Some(d0)) = scan.accept(&rec0) else {
        assert_eq!(scan, before0);
        return;
    };
    let end0 = d0.offset().checked_add(d0.size()).unwrap();
    assert!(d0.offset() as usize >= layout.directory_range().end);

    let before1 = scan;
    let Ok(Some(d1)) = scan.accept(&rec1) else {
        assert_eq!(scan, before1);
        return;
    };
    assert!(d1.offset() >= end0);
    let end1 = d1.offset().checked_add(d1.size()).unwrap();
    if let Some(trailer) = layout.checksum_trailer() {
        assert!(end1 as usize <= trailer.start);
    } else {
        assert!(end1 as usize <= payload_len);
    }
    assert_eq!(scan.record_range(), None);
}
