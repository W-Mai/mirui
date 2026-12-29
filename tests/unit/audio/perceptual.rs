use super::*;

#[test]
fn perceptual_gain_follows_stevens_half_loudness_curve() {
    assert_eq!(perceptual_volume_gain(0), 0);
    assert_eq!(perceptual_volume_gain(100), 255);
    assert_eq!(perceptual_volume_gain(200), 255);
    // 50% perceptual loudness ~= -10 dB ~= 31.6% linear amplitude (~81/255).
    assert_eq!(perceptual_volume_gain(50), 81);
    // 25% perceptual loudness ~= -20 dB ~= 10% linear amplitude (~26/255).
    assert_eq!(perceptual_volume_gain(25), 26);

    for p in 1..=100u8 {
        assert!(
            perceptual_volume_gain(p) >= perceptual_volume_gain(p - 1),
            "non-monotone at {p}%"
        );
        assert!(
            perceptual_volume_gain(p) >= 1,
            "nonzero percent must stay audible"
        );
    }
}

#[test]
fn perceptual_db_half_maps_codec_range_cleanly() {
    assert_eq!(perceptual_volume_db_half(0, 112, 196), None);
    assert_eq!(perceptual_volume_db_half(100, 112, 196), Some(196));
    assert_eq!(perceptual_volume_db_half(150, 112, 196), Some(196));
    // Exact 84 half-dB span: 50% is -19 half-dB (-9.5 dB) below max.
    assert_eq!(perceptual_volume_db_half(50, 112, 196), Some(196 - 19));
    assert_eq!(perceptual_volume_db_half(1, 112, 196), Some(112));

    let mut prev = 0i16;
    for p in 1..=100u8 {
        let cur = perceptual_volume_db_half(p, 112, 196).expect("nonzero volume");
        assert!(cur >= prev, "non-monotone codec reg at {p}%");
        prev = cur;
    }
}

#[test]
fn perceptual_db_half_rescales_non_default_and_extreme_spans_without_overflow() {
    // Narrower 20 dB (40 half-dB) and wider 60 dB (120 half-dB) spans stay monotone & exact at ends.
    for (floor, max) in [(100i16, 140i16), (40, 160), (-200, 20)] {
        assert_eq!(perceptual_volume_db_half(0, floor, max), None);
        assert_eq!(perceptual_volume_db_half(1, floor, max), Some(floor));
        assert_eq!(perceptual_volume_db_half(100, floor, max), Some(max));
        let mut prev = floor;
        for p in 1..=100u8 {
            let cur = perceptual_volume_db_half(p, floor, max).unwrap();
            assert!(
                cur >= prev && cur <= max,
                "span ({floor}..={max}) out of order at {p}%: prev={prev} cur={cur}"
            );
            prev = cur;
        }
    }

    // Degenerate (floor >= max) collapses cleanly to max_db_half for nonzero percent.
    assert_eq!(perceptual_volume_db_half(50, 100, 100), Some(100));
    assert_eq!(perceptual_volume_db_half(50, 200, 100), Some(100));
    assert_eq!(perceptual_volume_db_half(0, 200, 100), None);

    // Extreme i16 spans must never overflow i16 subtraction or addition.
    assert_eq!(
        perceptual_volume_db_half(1, i16::MIN, i16::MAX),
        Some(i16::MIN)
    );
    assert_eq!(
        perceptual_volume_db_half(100, i16::MIN, i16::MAX),
        Some(i16::MAX)
    );
    let mid = perceptual_volume_db_half(50, i16::MIN, i16::MAX).unwrap();
    assert!(mid > 0 && mid < i16::MAX, "extreme mid={mid}");
    assert_eq!(
        perceptual_volume_db_half(50, i16::MAX, i16::MIN),
        Some(i16::MIN)
    );
}
