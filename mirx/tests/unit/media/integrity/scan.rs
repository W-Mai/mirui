use super::*;
use crate::media::integrity::IntegrityTable;

fn scan_records(bytes: &[u8]) -> Result<(), IntegrityError> {
    let mut scan = IntegrityScan::new(bytes.len())?;
    while let Some(range) = scan.record_range() {
        scan.accept(&bytes[range])?;
    }
    Ok(())
}

#[test]
fn record_windows_match_borrowed_validation_and_retry_without_advancing() {
    let ranges = [
        IntegrityRange::new(80..84, 1).unwrap(),
        IntegrityRange::new(84..90, 2).unwrap(),
        IntegrityRange::new(100..104, 3).unwrap(),
    ];
    let mut bytes = [0; 36];
    IntegrityTable::encode_into(&ranges, &mut bytes).unwrap();
    for offset in 0..bytes.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut changed = bytes;
            changed[offset] = value;
            assert_eq!(
                scan_records(&changed),
                IntegrityTable::open(&changed).map(|_| ())
            );
        }
    }
    let mut scan = IntegrityScan::new(bytes.len()).unwrap();
    for expected in ranges {
        let position = scan.record_range().unwrap();
        let before = scan;
        assert_eq!(scan.accept(&[]), Err(IntegrityError::Truncated));
        assert_eq!(scan, before);
        let invalid = IntegrityRange::new(1..2, 0).unwrap().encode_record();
        if position.start != 0 {
            assert!(scan.accept(&invalid).is_err());
            assert_eq!(scan, before);
        }
        assert_eq!(scan.accept(&bytes[position]), Ok(Some(expected)));
    }
    assert_eq!(scan.record_range(), None);
    assert_eq!(scan.accept(&[]), Ok(None));
    assert_eq!(IntegrityScan::new(0).unwrap().record_range(), None);
    for size in 1..36 {
        if size % 12 != 0 {
            assert_eq!(IntegrityScan::new(size), Err(IntegrityError::Truncated));
        }
    }
    if usize::BITS > 32 {
        assert_eq!(
            IntegrityScan::new(usize::MAX),
            Err(IntegrityError::SizeOverflow)
        );
    }
}

#[test]
fn partition_checks_preserve_crc_across_short_windows_and_rejected_input() {
    let bytes: [u8; 257] = core::array::from_fn(|index| index as u8);
    let start = u32::MAX - bytes.len() as u32;
    let partition = IntegrityRange::new(start..u32::MAX, crate::crc32::compute(&bytes)).unwrap();
    for size in [1, 2, 3, 12, 128, 256, 257] {
        let mut check = partition.check();
        assert!(check.finish().is_err());
        check = partition.check();
        while let Some(range) = check.read_range() {
            let first = (range.start - start) as usize;
            let len = (bytes.len() - first).min(size);
            assert_eq!(check.accept(&[]), Err(MediaPayloadError::InvalidDataRange));
            assert_eq!(check.read_range(), Some(range));
            check.accept(&bytes[first..first + len]).unwrap();
        }
        assert_eq!(check.accept(&[0]), Err(MediaPayloadError::InvalidDataRange));
        check.finish().unwrap();
    }
    let mut check = partition.check();
    check.accept(&bytes[..256]).unwrap();
    assert_eq!(
        check.accept(&[0; 2]),
        Err(MediaPayloadError::InvalidDataRange)
    );
    assert_eq!(check.read_range(), Some(u32::MAX - 1..u32::MAX));
    check.accept(&bytes[256..]).unwrap();
    check.finish().unwrap();
    for index in 0..bytes.len() {
        let mut changed = bytes;
        changed[index] ^= 1;
        let mut check = partition.check();
        check.accept(&changed).unwrap();
        assert!(
            matches!(check.finish(), Err(MediaPayloadError::RangeCrcMismatch { offset, .. }) if offset == start)
        );
    }
}
