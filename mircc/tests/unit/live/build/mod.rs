use mirui_live::wire::WireColorFormat;

use super::*;

#[test]
fn wire_color_format_maps_all_variants_to_valid_icu_tokens() {
    assert_eq!(
        wire_color_format_icu_name(WireColorFormat::Rgba8888),
        "rgba8888"
    );
    assert_eq!(
        wire_color_format_icu_name(WireColorFormat::Bgra8888),
        "bgra8888"
    );
    assert_eq!(
        wire_color_format_icu_name(WireColorFormat::Rgb888),
        "rgb888"
    );
    assert_eq!(
        wire_color_format_icu_name(WireColorFormat::Rgb565),
        "rgb565"
    );
    assert_eq!(
        wire_color_format_icu_name(WireColorFormat::Rgb565Swapped),
        "rgb565-swapped"
    );
}

#[test]
fn safe_filename_neutralizes_traversal_and_empty_inputs() {
    assert_eq!(safe_filename("demo_ext-1"), "demo_ext-1");
    assert_eq!(safe_filename("../etc/passwd"), "___etc_passwd");
    assert_eq!(safe_filename(""), "extension");
}
