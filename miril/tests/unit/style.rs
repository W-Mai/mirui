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

#[test]
fn folds_dimension_ext_literals_for_const_style() {
    let expanded = crate::style_expand::expand(quote!(
        width: 100.pct(),
        height: 24.px(),
        padding: (1.em(), 0.5.em()),
        left: (-8).px(),
    ))
    .unwrap()
    .to_string();
    assert!(
        expanded.contains("Dimension :: percent (100)"),
        "expected percent const fold: {expanded}"
    );
    assert!(
        expanded.contains("Dimension :: px (24)"),
        "expected px const fold: {expanded}"
    );
    assert!(
        expanded.contains("Dimension :: em (1)"),
        "expected em const fold: {expanded}"
    );
    assert!(
        expanded.contains("Fixed :: from_f32 (0.5)"),
        "expected float em const fold: {expanded}"
    );
    assert!(
        expanded.contains("Dimension :: px (- (8))"),
        "expected negated px const fold: {expanded}"
    );
    assert!(
        !expanded.contains(". pct ()")
            && !expanded.contains(". px ()")
            && !expanded.contains(". em ()"),
        "const style expansion must not emit trait calls: {expanded}"
    );
}

#[test]
fn parses_inset_shorthand_align_self_and_aspect_ratio_in_style() {
    let ir = parse_style(quote!(
        inset: (12.px(), 8.px()),
        align_self: AlignItems::Center,
        aspect_ratio: 1.5,
    ))
    .unwrap();
    assert!(ir.implies_absolute_position);
    assert!(ir.aspect_ratio.is_some());

    let expanded = crate::style_expand::expand(quote!(
        inset: 10.px(),
        align_self: AlignItems::FlexEnd,
        aspect_ratio: AspectRatio::SQUARE,
    ))
    .unwrap()
    .to_string();
    assert!(expanded.contains("left : Some"), "{expanded}");
    assert!(expanded.contains("right : Some"), "{expanded}");
    assert!(expanded.contains("top : Some"), "{expanded}");
    assert!(expanded.contains("bottom : Some"), "{expanded}");
    assert!(
        expanded.contains("align_self : Some (Some (AlignItems :: FlexEnd))"),
        "{expanded}"
    );
    assert!(
        expanded.contains("aspect_ratio : Some ((AspectRatio :: SQUARE) . value ())"),
        "{expanded}"
    );
}
