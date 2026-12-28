use super::*;

#[test]
fn snapshot_preserves_pixels_and_rejects_incomplete_or_foreign_frames() {
    for pair in [0xca, 0x7b, 0x98] {
        let frame = PixelFrame::from_bytes(&[pair; 72]).unwrap();
        assert_eq!(import(&export(frame).unwrap()), Ok(frame));
    }
    let frame = PixelFrame::from_bytes(&[0x61; 72]).unwrap();
    let data = export(frame).unwrap();
    assert_eq!(import(&data), Ok(frame));
    let original = data.items()[0].formats()[0].bytes();
    for (index, value) in [(0, 0), (4, 13), (6, 0), (PALETTE_END, 0xf0)] {
        let mut bytes = original.to_vec();
        bytes[index] = value;
        let mut item = ClipboardItem::with_capacity(1).unwrap();
        item.push(ClipboardFormat::new(MIME, bytes)).unwrap();
        let mut invalid = ClipboardData::with_capacity(1, SNAPSHOT_BYTES).unwrap();
        invalid.push(item).unwrap();
        assert_eq!(import(&invalid), Err(ClipboardError::InvalidData));
    }
    assert_eq!(
        import(&ClipboardData::text("pixels").unwrap()),
        Err(ClipboardError::Unsupported)
    );
    assert!(PixelFrame::from_bytes(&original[PALETTE_END..original.len() - 1]).is_none());
}
