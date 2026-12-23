use super::UnitIndex;
use crate::ByteAlignment;

#[kani::proof]
#[kani::unwind(2)]
fn proof_unit_index_fixed_aligned_and_bounded() {
    let count: u32 = kani::any();
    let unit_bytes: u32 = kani::any();
    kani::assume(count <= 16 && unit_bytes <= 16);
    let shift: u8 = kani::any();
    kani::assume(shift <= 4);
    let align_bytes = 1u32 << shift;
    let alignment = ByteAlignment::new(align_bytes).unwrap();

    let index = UnitIndex::fixed(count, unit_bytes, alignment).unwrap();
    assert_eq!(index.len(), count as usize);
    if count > 0 {
        let i: u32 = kani::any();
        kani::assume(i < count);
        let range = index.get(i as usize).unwrap();
        assert_eq!(range.end - range.start, unit_bytes);
        assert!(range.end <= index.byte_len());
        if count > 1 {
            assert_eq!(range.start & (align_bytes - 1), 0);
        }
    }
    assert_eq!(index.get(count as usize), None);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_unit_index_fixed_overflow_boundaries() {
    let pick: u8 = kani::any();
    kani::assume(pick < 3);
    let (count, unit_bytes) = match pick {
        0 => (u32::MAX, 2u32),
        1 => (2u32, u32::MAX),
        _ => (u32::MAX, 0u32),
    };
    let alignment = if kani::any() {
        ByteAlignment::B1
    } else {
        ByteAlignment::B64
    };
    if let Ok(index) = UnitIndex::fixed(count, unit_bytes, alignment) {
        assert_eq!(index.len(), count as usize);
        if count > 0 {
            let last = index.get((count - 1) as usize).unwrap();
            assert_eq!(last.end, index.byte_len());
        }
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_unit_index_offsets_untrusted() {
    let raw: [u8; 16] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());

    if let Ok(index) = UnitIndex::offsets(&raw[..len]) {
        assert_eq!(index.len(), len / 4 - 1);
        if !index.is_empty() {
            let i: usize = kani::any();
            kani::assume(i < index.len());
            let r = index.get(i).unwrap();
            assert!(r.start <= r.end);
            assert!(r.end <= index.byte_len());
        }
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_unit_index_lengths16_untrusted() {
    let count: u32 = kani::any();
    kani::assume(count <= 2);
    let align_bytes = if kani::any() { 1u32 } else { 16u32 };
    let alignment = ByteAlignment::new(align_bytes).unwrap();
    let raw: [u8; 8] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());

    if let Ok(index) = UnitIndex::lengths16(count, &raw[..len], alignment) {
        assert_eq!(index.len(), count as usize);
        if count > 0 {
            let i: usize = kani::any();
            kani::assume(i < index.len());
            let r = index.get(i).unwrap();
            assert_eq!(r.start & (align_bytes - 1), 0);
            assert!(r.end <= index.byte_len());
        }
    }
}
