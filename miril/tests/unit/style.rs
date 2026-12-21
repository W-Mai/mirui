use super::*;
use quote::{ToTokens, quote};

#[test]
fn parses_static_presence_and_rejects_duplicate_and_bound_values() {
    let style = parse_style(quote!(enter: SNAPPY.slide_px(0, 12), exit: SNAPPY.fade())).unwrap();
    assert_eq!(
        style.enter.unwrap().into_token_stream().to_string(),
        quote!(SNAPPY.slide_px(0, 12)).to_string()
    );
    assert_eq!(
        style.exit.unwrap().into_token_stream().to_string(),
        quote!(SNAPPY.fade()).to_string()
    );
    for (input, diagnostic) in [
        (quote!(enter: a, enter: b), "duplicate `enter`"),
        (quote!(exit: a, exit: b), "duplicate `exit`"),
        (
            quote!(enter: ${ a }),
            "`enter` requires a static Rust expression",
        ),
        (
            quote!(exit: @height { height }),
            "`exit` requires a static Rust expression",
        ),
    ] {
        let error = parse_style(input).err().unwrap().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[test]
fn parses_shorthands_and_absolute_position_inference() {
    let ir = parse_style(quote!(frame: (120, 40), gap: 8, left: 10, bg_color: ColorToken::Surface))
        .unwrap();
    assert_eq!(ir.common.len(), 4);
    assert!(ir.implies_absolute_position);
    assert!(!ir.paragraph.is_present());
    assert!(ir.button.is_empty());
}

#[test]
fn rejects_mixed_text_and_button_fields() {
    let err = parse_style(quote!(line_height: 14, normal_color: ColorToken::Primary))
        .err()
        .unwrap();
    assert!(err.to_string().contains("same widget type"));
}
