use super::{read_u16_le, read_u32_le, slice, write_u16_le, write_u32_le};

#[kani::proof]
fn proof_wire_slice_unconstrained_usize() {
    let buf: [u8; 8] = kani::any();
    let buf_len: usize = kani::any();
    kani::assume(buf_len <= buf.len());
    let offset: usize = kani::any();
    let len: usize = kani::any();

    match slice(&buf[..buf_len], offset, len) {
        Some(sub) => {
            assert_eq!(sub.len(), len);
            assert!(offset <= buf_len);
            assert!(len <= buf_len - offset);
            if len > 0 {
                let i: usize = kani::any();
                kani::assume(i < len);
                assert_eq!(sub[i], buf[offset + i]);
            }
        }
        None => {
            assert!(offset.checked_add(len).is_none_or(|end| end > buf_len));
        }
    }
}

#[kani::proof]
fn proof_wire_le_roundtrip_preserves_neighbors() {
    let mut buf: [u8; 8] = kani::any();
    let orig = buf;
    let offset16: usize = kani::any();
    let v16: u16 = kani::any();
    if offset16 <= 6 {
        write_u16_le(&mut buf, offset16, v16);
        assert_eq!(read_u16_le(&buf, offset16), Some(v16));
        let check: usize = kani::any();
        kani::assume(check < 8 && (check < offset16 || check >= offset16 + 2));
        assert_eq!(buf[check], orig[check]);
    } else {
        assert_eq!(read_u16_le(&buf, offset16), None);
    }

    let mut buf32 = orig;
    let offset32: usize = kani::any();
    let v32: u32 = kani::any();
    if offset32 <= 4 {
        write_u32_le(&mut buf32, offset32, v32);
        assert_eq!(read_u32_le(&buf32, offset32), Some(v32));
        let check: usize = kani::any();
        kani::assume(check < 8 && (check < offset32 || check >= offset32 + 4));
        assert_eq!(buf32[check], orig[check]);
    } else {
        assert_eq!(read_u32_le(&buf32, offset32), None);
    }
}
