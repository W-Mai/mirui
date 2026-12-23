use super::{Rle, RleError};

fn check_roundtrip_fixed<const N: usize>(elem: u8) {
    let input: [u8; N] = kani::any();

    let codec = Rle::new().with_element_size(elem).unwrap();
    let bound = codec.encoded_bound(N).unwrap();

    let mut encoded = [0u8; 8];
    let written = codec.encode_into(&input, &mut encoded).unwrap();
    assert!(written <= bound);

    let plan = codec.plan(&encoded[..written], N).unwrap();
    assert_eq!(plan.decoded_len(), N);

    let mut decoded = [0u8; N];
    let decoded_written = plan.decode_into(&mut decoded).unwrap();
    assert_eq!(decoded_written, N);
    let idx: usize = kani::any();
    kani::assume(idx < N);
    assert_eq!(decoded[idx], input[idx]);
}

fn check_untrusted_plan_and_decode<const MAX_RAW: usize, const MAX_OUT: usize>(elem: u8) {
    let raw: [u8; MAX_RAW] = kani::any();
    let input_len: usize = kani::any();
    kani::assume(input_len <= MAX_RAW);

    let decoded_len: usize = kani::any();
    kani::assume(decoded_len <= MAX_OUT);

    let out_len: usize = kani::any();
    kani::assume(out_len <= MAX_OUT);

    let codec = Rle::new().with_element_size(elem).unwrap();
    let Ok(plan) = codec.plan(&raw[..input_len], decoded_len) else {
        return;
    };

    assert_eq!(plan.decoded_len(), decoded_len);
    assert_eq!(decoded_len % usize::from(elem), 0);

    let mut out = [0u8; MAX_OUT];
    match plan.decode_into(&mut out[..out_len]) {
        Ok(written) => {
            assert_eq!(written, decoded_len);
            assert!(out_len >= decoded_len);
        }
        Err(RleError::OutputTooSmall { needed, available }) => {
            assert_eq!(needed, decoded_len);
            assert_eq!(available, out_len);
            assert!(out_len < decoded_len);
        }
        Err(_) => unreachable!("validated plan only fails decode_into on undersized output"),
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_rle_roundtrip_elem1() {
    check_roundtrip_fixed::<2>(1);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_rle_roundtrip_elem2() {
    check_roundtrip_fixed::<4>(2);
}

#[kani::proof]
#[kani::unwind(7)]
fn proof_rle_untrusted_plan_and_decode_elem1() {
    check_untrusted_plan_and_decode::<4, 6>(1);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_rle_untrusted_plan_and_decode_elem2() {
    check_untrusted_plan_and_decode::<5, 8>(2);
}
