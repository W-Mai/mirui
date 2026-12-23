use super::{SampleAxis, dda_step};
use crate::types::Fixed;

#[kani::proof]
fn proof_dda_step_in_bounds_and_non_decreasing() {
    // Full u16 × i32 domain is proven unboundedly by Verus (`lemma_dda_step_in_bounds`);
    // bounded 8-bit CBMC checks the exact production `dda_step` entry point rapidly.
    let samples: u8 = kani::any();
    let extent: u8 = kani::any();
    kani::assume(samples >= 1 && extent >= 1);
    let step = dda_step(u16::from(samples), i32::from(extent));

    let k: u8 = kani::any();
    kani::assume(k < extent);
    let acc = u32::from(k) * step;
    let idx = (acc >> 16) as u16;
    assert!(idx < u16::from(samples));

    if k + 1 < extent {
        let next_acc = u32::from(k + 1) * step;
        let next_idx = (next_acc >> 16) as u16;
        assert!(next_idx >= idx && next_idx < u16::from(samples));
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_sample_axis_at_next_and_next_run_exact_agreement() {
    let first_pixel: i8 = kani::any();
    kani::assume((-8..=8).contains(&first_pixel));
    let origin_q: i8 = kani::any();
    kani::assume((-16..=16).contains(&origin_q));
    let origin = Fixed::from_bits(i32::from(origin_q) * 64); // quarter-pixel resolution

    // Cover shrinking, 1:1 fast-path, fractional magnification, and integer magnification
    // while keeping CBMC's 64-bit divisor constant-folded.
    let extent = match kani::any::<u8>() % 8 {
        0 => Fixed::from_bits(128),  // 0.5
        1 => Fixed::from_bits(192),  // 0.75
        2 => Fixed::from_int(1),     // 1.0
        3 => Fixed::from_bits(384),  // 1.5
        4 => Fixed::from_int(2),     // 2.0
        5 => Fixed::from_bits(832),  // 3.25
        6 => Fixed::from_int(4),     // 4.0
        _ => Fixed::from_bits(1920), // 7.5
    };
    let samples: i32 = match kani::any::<u8>() % 5 {
        0 => 1,
        1 => 2,
        2 => 3,
        3 => 4,
        _ => 7,
    };

    let mut stepped = SampleAxis::new(i32::from(first_pixel), origin, extent, samples);
    let mut batched = stepped;

    let single = SampleAxis::at(i32::from(first_pixel), origin, extent, samples);
    let first_next = stepped.next(samples);
    assert_eq!(single, first_next);
    assert!(first_next >= 0 && first_next < samples);

    let limit: u32 = kani::any();
    kani::assume(limit >= 1 && limit <= 4);
    let (run_sample, count) = batched.next_run(samples, limit);
    assert!(count >= 1 && count <= limit);
    assert_eq!(run_sample, first_next);
    for _ in 1..count {
        let s = stepped.next(samples);
        assert_eq!(s, run_sample);
    }
    assert_eq!(batched.next(samples), stepped.next(samples));
}
