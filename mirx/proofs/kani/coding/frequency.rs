use super::{
    Cursor, Emitter, block_grid, emit_varint, forward_1d, inverse_1d, read_varint, unzigzag, zigzag,
};

#[kani::proof]
fn proof_frequency_empty_tall_zero_spin() {
    let dim: u32 = kani::any();
    assert_eq!(block_grid(0, dim), (0, 0));
    assert_eq!(block_grid(dim, 0), (0, 0));
    if dim > 0 {
        let (bx, by) = block_grid(dim, 1);
        assert!(bx >= 1 && by == 1);
        assert!(u64::from(bx - 1) * 8 + 7 <= u64::from(u32::MAX));
    }
}

#[kani::proof]
#[kani::unwind(7)]
fn proof_frequency_varint_and_zigzag_roundtrip() {
    let value: i32 = kani::any();
    let encoded_u32 = zigzag(value);
    assert_eq!(unzigzag(encoded_u32), value);

    let mut buf = [0u8; 5];
    let mut emitter = Emitter {
        output: Some(&mut buf),
        position: 0,
    };
    emit_varint(encoded_u32, &mut emitter).unwrap();
    let written = emitter.position;
    assert!(written >= 1 && written <= 5);

    let mut cursor = Cursor::new(&buf[..written]);
    let decoded = read_varint(&mut cursor).unwrap();
    assert_eq!(decoded, encoded_u32);
    assert_eq!(unzigzag(decoded), value);
    assert!(cursor.is_empty());
}

#[kani::proof]
#[kani::unwind(7)]
fn proof_frequency_untrusted_varint_never_panics() {
    let raw: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());
    let mut cursor = Cursor::new(&raw[..len]);
    if let Ok(value) = read_varint(&mut cursor) {
        assert!(cursor.position >= 1 && cursor.position <= 5);
        assert!(cursor.position <= len);
        // Canonicality: re-encoding must produce the exact same bytes.
        let mut reencoded = [0u8; 5];
        let mut emitter = Emitter {
            output: Some(&mut reencoded),
            position: 0,
        };
        emit_varint(value, &mut emitter).unwrap();
        assert_eq!(emitter.position, cursor.position);
        let check: usize = kani::any();
        kani::assume(check < cursor.position);
        assert_eq!(reencoded[check], raw[check]);
    }
}

#[kani::proof]
#[kani::unwind(9)]
fn proof_frequency_lifting_1d_roundtrip() {
    let mut values: [i64; 8] = kani::any();
    for v in &values {
        kani::assume(*v >= -1024 && *v <= 1024);
    }
    let expected = values;
    forward_1d(&mut values);
    inverse_1d(&mut values);
    let check: usize = kani::any();
    kani::assume(check < 8);
    assert_eq!(values[check], expected[check]);
}
