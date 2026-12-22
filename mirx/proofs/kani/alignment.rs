use super::{ByteAlignment, InvalidByteAlignment};

#[kani::proof]
fn proof_byte_alignment_new_contract() {
    let bytes: u32 = kani::any();
    match ByteAlignment::new(bytes) {
        Ok(alignment) => {
            assert!(bytes != 0);
            assert!(bytes.is_power_of_two());
            assert_eq!(alignment.get(), bytes);
            let exp = alignment.log2();
            assert!(exp < 32);
            assert_eq!(1u32 << exp, bytes);
        }
        Err(InvalidByteAlignment::Zero) => {
            assert_eq!(bytes, 0);
        }
        Err(InvalidByteAlignment::NotPowerOfTwo { bytes: reported }) => {
            assert_eq!(reported, bytes);
            assert!(bytes != 0);
            assert!(!bytes.is_power_of_two());
        }
    }
}

#[kani::proof]
fn proof_byte_alignment_max_order_and_symmetry() {
    let a_raw: u32 = kani::any();
    let b_raw: u32 = kani::any();
    let (Ok(a), Ok(b)) = (ByteAlignment::new(a_raw), ByteAlignment::new(b_raw)) else {
        return;
    };

    let m = a.max(b);
    assert_eq!(m, b.max(a));
    assert!(m == a || m == b);
    assert!(m.get() >= a.get() && m.get() >= b.get());
    assert!(m.get().is_power_of_two());
}
