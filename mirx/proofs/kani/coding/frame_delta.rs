use super::{FrameDelta, FrameDeltaError, FrameDeltaKernel, ScalarFrameDelta};

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_delta_untrusted_plan_and_decode() {
    let raw: [u8; 3] = kani::any();
    let input_len: usize = kani::any();
    kani::assume(input_len <= raw.len());
    let decoded_len: usize = kani::any();
    kani::assume(decoded_len <= 2);
    let out_len: usize = kani::any();
    kani::assume(out_len <= 2);

    let Ok(plan) = FrameDelta::new().plan(&raw[..input_len], decoded_len) else {
        return;
    };
    assert_eq!(plan.decoded_len(), decoded_len);

    let mut out: [u8; 2] = kani::any();
    match plan.apply_with(&mut out[..out_len], &mut ScalarFrameDelta) {
        Ok(written) => {
            assert_eq!(written, decoded_len);
            assert!(out_len >= decoded_len);
        }
        Err(FrameDeltaError::OutputTooSmall { needed, available }) => {
            assert_eq!(needed, decoded_len);
            assert_eq!(available, out_len);
            assert!(out_len < decoded_len);
        }
        Err(_) => {
            unreachable!("validated FrameDelta plan only fails apply_with on undersized output")
        }
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_delta_literal_residual_roundtrip() {
    let reference: [u8; 2] = kani::any();
    let current: [u8; 2] = kani::any();
    let r0 = crate::coding::math::frame_delta_residual(reference[0], current[0]);
    let r1 = crate::coding::math::frame_delta_residual(reference[1], current[1]);
    let encoded = [super::LITERAL | 1, r0, r1];

    let plan = FrameDelta::new().plan(&encoded, 2).unwrap();
    let mut decoded = reference;
    let out_written = plan
        .apply_with(&mut decoded, &mut ScalarFrameDelta)
        .unwrap();
    assert_eq!(out_written, 2);
    let check: usize = kani::any();
    kani::assume(check < 2);
    assert_eq!(decoded[check], current[check]);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_frame_delta_kernel_edge_safety() {
    let mut out: [u8; 4] = kani::any();
    let orig = out;
    let out_len: usize = kani::any();
    kani::assume(out_len <= 4);
    let res: [u8; 4] = kani::any();
    let res_len: usize = kani::any();
    kani::assume(res_len <= 4);

    ScalarFrameDelta.add_pattern(&mut out[..out_len], &[]);
    if out_len > 0 {
        let check: usize = kani::any();
        kani::assume(check < out_len);
        assert_eq!(out[check], orig[check]);
    }

    let mut lit_scalar = orig;
    ScalarFrameDelta.add_literals(&mut lit_scalar[..out_len], &res[..res_len]);

    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "wasm32"
    ))]
    {
        let mut pat_portable = orig;
        super::PortableFrameDelta.add_pattern(&mut pat_portable[..out_len], &[]);
        let mut lit_portable = orig;
        super::PortableFrameDelta.add_literals(&mut lit_portable[..out_len], &res[..res_len]);
        if out_len > 0 {
            let check: usize = kani::any();
            kani::assume(check < out_len);
            assert_eq!(pat_portable[check], orig[check]);
            assert_eq!(lit_portable[check], lit_scalar[check]);
        }
    }
}
