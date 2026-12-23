use super::{Lz4, Lz4Error};

#[kani::proof]
#[kani::unwind(3)]
fn proof_lz4_untrusted_plan_and_decode() {
    let raw: [u8; 2] = kani::any();
    let input_len: usize = kani::any();
    kani::assume(input_len <= raw.len());
    let decoded_len: usize = kani::any();
    kani::assume(decoded_len <= 2);
    let out_len: usize = kani::any();
    kani::assume(out_len <= 2);

    let Ok(plan) = Lz4::new().plan(&raw[..input_len], decoded_len) else {
        return;
    };
    assert_eq!(plan.decoded_len(), decoded_len);

    let mut out = [0u8; 2];
    match plan.decode_into(&mut out[..out_len]) {
        Ok(written) => {
            assert_eq!(written, decoded_len);
            assert!(out_len >= decoded_len);
        }
        Err(Lz4Error::OutputTooSmall { needed, available }) => {
            assert_eq!(needed, decoded_len);
            assert_eq!(available, out_len);
            assert!(out_len < decoded_len);
        }
        Err(_) => unreachable!("validated LZ4 plan only fails decode_into on undersized output"),
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_lz4_untrusted_match_distance_and_tail_guards() {
    let token: u8 = kani::any();
    kani::assume((token >> 4) < 15 && (token & 15) < 15);
    let d0: u8 = kani::any();
    let d1: u8 = kani::any();
    let raw = [token, d0, d1];
    let decoded_len: usize = kani::any();
    kani::assume(decoded_len <= 32);
    // A 3-byte block with a non-extended token either is a 2-byte literal block (token == 0x20)
    // or must fail preflight (truncated, invalid offset, invalid block end, or size mismatch).
    if let Ok(plan) = Lz4::new().plan(&raw, decoded_len) {
        assert_eq!(token, 0x20);
        assert_eq!(plan.decoded_len(), 2);
        let mut out = [0u8; 2];
        assert_eq!(plan.decode_into(&mut out), Ok(2));
        assert_eq!(out, [d0, d1]);
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_lz4_literal_block_roundtrip() {
    // Any 1..=3 byte literal block roundtrips through plan + decode_into.
    let len: usize = kani::any();
    kani::assume(len >= 1 && len <= 3);
    let b0: u8 = kani::any();
    let b1: u8 = kani::any();
    let b2: u8 = kani::any();
    let block = [(len as u8) << 4, b0, b1, b2];
    let plan = Lz4::new().plan(&block[..1 + len], len).unwrap();
    let mut out = [0u8; 3];
    assert_eq!(plan.decode_into(&mut out[..len]), Ok(len));
    let check: usize = kani::any();
    kani::assume(check < len);
    assert_eq!(out[check], block[1 + check]);
}
