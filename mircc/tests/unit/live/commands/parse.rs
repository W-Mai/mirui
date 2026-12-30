use super::*;

#[test]
fn parses_hex_colors_tokens_and_state_targets() {
    assert_eq!(
        parse_hex_color("#112233").unwrap(),
        [0x11, 0x22, 0x33, 0xFF]
    );
    assert_eq!(
        parse_hex_color("#11223380").unwrap(),
        [0x11, 0x22, 0x33, 0x80]
    );
    assert_eq!(parse_hex_color("abcdef").unwrap(), [0xAB, 0xCD, 0xEF, 0xFF]);
    assert!(parse_hex_color("#12345").is_err());
    assert!(parse_hex_color("#zzzzzz").is_err());
    assert!(parse_hex_color("你好").is_err());

    assert_eq!(
        parse_token_override("Primary=#6f82ff").unwrap(),
        ("Primary".into(), [0x6F, 0x82, 0xFF, 0xFF])
    );
    assert!(parse_token_override("=112233").is_err());

    assert_eq!(parse_state_target("42.3").unwrap(), (42, 3));
    assert_eq!(
        parse_duration_secs(Some(0.5)).unwrap(),
        Some(Duration::from_millis(500))
    );
    assert!(parse_duration_secs(Some(-1.0)).is_err());
    assert!(parse_duration_secs(Some(f64::NAN)).is_err());
    assert!(parse_duration_secs(Some(f64::INFINITY)).is_err());
    assert!(parse_duration_secs(Some(1e20)).is_err());
    assert!(parse_duration_secs(Some(1e300)).is_err());
    assert!(parse_duration_secs(Some(f64::MAX)).is_err());
    assert!(parse_state_target("42").is_err());
    assert!(parse_state_target("abc.1").is_err());
}

#[test]
fn caps_names_includes_delta_transfer_and_pin() {
    let caps = Caps::HOT_RELOAD
        .union(Caps::NATIVE_MANIFEST)
        .union(Caps::PIN_MODULE)
        .union(Caps::DELTA_TRANSFER);
    let names = caps_names(caps);
    assert!(names.contains(&"hot_reload"));
    assert!(names.contains(&"native_manifest"));
    assert!(names.contains(&"pin_module"));
    assert!(names.contains(&"delta_transfer"));
}
