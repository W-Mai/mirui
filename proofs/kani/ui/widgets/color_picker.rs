use super::{Color, ColorPicker, Hsva, format_hex_bytes, hsv_to_rgb, parse_hex_bytes, rgb_to_hsv};

#[kani::proof]
fn proof_hsv_to_rgb_arbitrary_f32_panic_free_and_endpoints() {
    let h: f32 = kani::any();
    let s: f32 = kani::any();
    let v: f32 = kani::any();

    let (r, g, b) = hsv_to_rgb(h, s, v);
    if v == 0.0 {
        assert_eq!((r, g, b), (0, 0, 0));
    }
    if s == 0.0 && v == 1.0 {
        assert_eq!((r, g, b), (255, 255, 255));
    }
}

#[kani::proof]
fn proof_color_picker_set_hsva_sanitizes_arbitrary_f32() {
    let h: f32 = kani::any();
    let s: f32 = kani::any();
    let v: f32 = kani::any();
    let a: u8 = kani::any();
    let show_alpha: bool = kani::any();

    let mut picker = ColorPicker::new(Color::rgb(0, 0, 0)).with_alpha(show_alpha);
    let _ = picker.set_hsva(Hsva::new(h, s, v, a));

    assert!(picker.hsva.h.is_finite());
    assert!(picker.hsva.h >= 0.0 && picker.hsva.h < 360.0);
    assert!(picker.hsva.s.is_finite());
    assert!(picker.hsva.s >= 0.0 && picker.hsva.s <= 1.0);
    assert!(picker.hsva.v.is_finite());
    assert!(picker.hsva.v >= 0.0 && picker.hsva.v <= 1.0);
    if !show_alpha {
        assert_eq!(picker.hsva.a, 255);
        assert_eq!(picker.color.a, 255);
    }
}

#[kani::proof]
fn proof_rgb_to_hsv_all_u8_finite_and_in_range() {
    let r: u8 = kani::any();
    let g: u8 = kani::any();
    let b: u8 = kani::any();

    let (h, s, v) = rgb_to_hsv(r, g, b);
    assert!(h.is_finite() && h >= 0.0 && h < 360.0);
    assert!(s.is_finite() && s >= 0.0 && s <= 1.0);
    assert!(v.is_finite() && v >= 0.0 && v <= 1.0);
    if r == 0 && g == 0 && b == 0 {
        assert_eq!((h, s, v), (0.0, 0.0, 0.0));
    }
}

#[kani::proof]
fn proof_format_hex_and_parse_hex_roundtrip_all_rgba() {
    let r: u8 = kani::any();
    let g: u8 = kani::any();
    let b: u8 = kani::any();
    let a: u8 = kani::any();
    let include_alpha: bool = kani::any();

    let color = Color::rgba(r, g, b, a);
    let mut buf = [0u8; 9];
    let len = format_hex_bytes(color, include_alpha, &mut buf);
    assert_eq!(len, if include_alpha { 9 } else { 7 });
    assert_eq!(buf[0], b'#');

    let parsed = parse_hex_bytes(&buf[..len]).expect("formatted hex bytes always parse back");
    let expected = if include_alpha {
        color
    } else {
        Color::rgb(r, g, b)
    };
    assert_eq!(parsed, expected);
}
