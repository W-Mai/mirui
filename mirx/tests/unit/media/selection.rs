use super::*;
use alloc::vec;

#[test]
fn selection_forms_share_rank_select_and_iterator_semantics() {
    for cell_count in [0, 1, 7, 8, 9, 255, 256, 257, 511, 512, 513, 2049] {
        for step in [1, 2, 7, 257, 800] {
            let cells: alloc::vec::Vec<u32> = (0..cell_count).step_by(step).collect();
            let native = UnitSelection::cells(cell_count, &cells).unwrap();
            assert!(native.iter().eq(cells.iter().copied()));
            assert!(native.iter().rev().eq(cells.iter().rev().copied()));
            for encoding in [UnitSelectionEncoding::List, UnitSelectionEncoding::Bitmap] {
                let size = encoding.encoded_len(cell_count, &cells).unwrap();
                let mut bytes = vec![0xa5; size + 2];
                assert_eq!(
                    encoding.encode_into(cell_count, &cells, &mut bytes[1..]),
                    Ok(size)
                );
                assert_eq!(bytes[0], 0xa5);
                assert_eq!(bytes[size + 1], 0xa5);
                let selection = match encoding {
                    UnitSelectionEncoding::List => {
                        UnitSelection::list(cell_count, &bytes[1..size + 1])
                    }
                    UnitSelectionEncoding::Bitmap => {
                        UnitSelection::bitmap(cell_count, &bytes[1..size + 1])
                    }
                }
                .unwrap();
                assert_eq!(selection.len(), cells.len());
                assert!(selection.iter().eq(cells.iter().copied()));
                assert!(selection.iter().rev().eq(cells.iter().rev().copied()));
                for cell in 0..cell_count {
                    assert_eq!(selection.position(cell), cells.binary_search(&cell).ok());
                }
                for (index, &cell) in cells.iter().enumerate() {
                    assert_eq!(selection.get(index), Some(cell));
                    assert_eq!(selection.iter().nth(index), Some(cell));
                    assert_eq!(
                        selection.iter().nth_back(cells.len() - index - 1),
                        Some(cell)
                    );
                }
                assert_eq!(selection.get(usize::MAX), None);
                assert_eq!(selection.position(cell_count), None);
                let mut exhausted = selection.iter();
                assert_eq!(exhausted.nth(usize::MAX), None);
                assert_eq!(exhausted.next_back(), None);
            }
        }
    }
    let all = UnitSelection::all(u32::MAX).unwrap();
    assert_eq!(all.get(u32::MAX as usize - 1), Some(u32::MAX - 1));
    assert_eq!(all.iter().nth(u32::MAX as usize - 1), Some(u32::MAX - 1));
    assert_eq!(all.iter().count(), u32::MAX as usize);
    assert_eq!(all.iter().last(), Some(u32::MAX - 1));
}

#[test]
fn independent_bitmap_packet_uses_lsb_cells_and_prefix_populations() {
    let mut bytes = [0u8; 41];
    bytes[4] = 2;
    bytes[8] = 0x81;
    bytes[40] = 1;
    let selection = UnitSelection::bitmap(257, &bytes).unwrap();
    assert!(selection.iter().eq([0, 7, 256]));
    assert_eq!(selection.position(256), Some(2));
    assert_eq!(selection.position(8), None);
    let mut out = [0; 41];
    UnitSelectionEncoding::Bitmap
        .encode_into(257, &[0, 7, 256], &mut out)
        .unwrap();
    assert_eq!(out, bytes);
    assert!(
        UnitSelection::list(8, &[0, 0, 0, 0, 7, 0, 0, 0])
            .unwrap()
            .iter()
            .eq([0, 7])
    );
}

#[test]
fn invalid_maps_and_encoder_errors_never_change_output() {
    assert!(matches!(
        UnitSelection::cells(1, &[1]),
        Err(UnitSelectionError::CellOutOfBounds { .. })
    ));
    assert!(matches!(
        UnitSelection::cells(2, &[1, 1]),
        Err(UnitSelectionError::CellsNotIncreasing { .. })
    ));
    assert_eq!(
        UnitSelection::list(10, &[0]),
        Err(UnitSelectionError::Truncated)
    );
    assert!(matches!(
        UnitSelection::list(1, &[1, 0, 0, 0]),
        Err(UnitSelectionError::CellOutOfBounds { .. })
    ));
    assert!(matches!(
        UnitSelection::list(1, &[0; 8]),
        Err(UnitSelectionError::CellsNotIncreasing { .. })
    ));
    assert_eq!(
        UnitSelection::bitmap(1, &[0, 0, 0, 0, 2]),
        Err(UnitSelectionError::NonZeroPadding)
    );
    assert!(matches!(
        UnitSelection::bitmap(1, &[1, 0, 0, 0, 1]),
        Err(UnitSelectionError::CheckpointMismatch { .. })
    ));
    assert!(matches!(
        UnitSelection::bitmap(1, &[]),
        Err(UnitSelectionError::LengthMismatch { .. })
    ));
    assert!(UnitSelection::bitmap(0, &[]).unwrap().is_empty());
    assert!(UnitSelection::bitmap(257, &[0; 41]).unwrap().is_empty());
    for encoding in [UnitSelectionEncoding::List, UnitSelectionEncoding::Bitmap] {
        let mut out = [0xa5; 20];
        for cells in [&[2, 1][..], &[1, 1], &[10]] {
            assert!(encoding.encode_into(10, cells, &mut out).is_err());
            assert_eq!(out, [0xa5; 20]);
        }
    }
}

#[test]
fn selected_cell_ranges_share_rank_boundaries_across_forms() {
    let cells = [0, 7, 8, 255, 256, 511, 512];
    for encoding in [UnitSelectionEncoding::List, UnitSelectionEncoding::Bitmap] {
        let mut bytes = vec![0; encoding.encoded_len(513, &cells).unwrap()];
        encoding.encode_into(513, &cells, &mut bytes).unwrap();
        let selection = match encoding {
            UnitSelectionEncoding::List => UnitSelection::list(513, &bytes),
            UnitSelectionEncoding::Bitmap => UnitSelection::bitmap(513, &bytes),
        }
        .unwrap();
        for start in [0, 1, 7, 8, 9, 254, 255, 256, 257, 511, 512, 513] {
            for end in [0, 1, 7, 8, 9, 254, 255, 256, 257, 511, 512, 513] {
                if start > end {
                    assert!(selection.range(start..end).is_none());
                    continue;
                }
                let expected: alloc::vec::Vec<_> = cells
                    .iter()
                    .copied()
                    .filter(|cell| *cell >= start && *cell < end)
                    .collect();
                let range = selection.range(start..end).unwrap();
                assert_eq!(range.len(), expected.len());
                assert!(range.clone().eq(expected.iter().copied()));
                assert!(range.rev().eq(expected.iter().rev().copied()));
            }
        }
        assert!(selection.range(0..514).is_none());
    }
    let all = UnitSelection::all(u32::MAX).unwrap();
    assert!(
        all.range(u32::MAX - 2..u32::MAX)
            .unwrap()
            .eq([u32::MAX - 2, u32::MAX - 1])
    );
    assert_eq!(all.range(0..u32::MAX).unwrap().count(), u32::MAX as usize);
}
