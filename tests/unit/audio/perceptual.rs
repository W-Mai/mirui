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
