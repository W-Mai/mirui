use super::*;
use quote::quote;

#[test]
fn parses_bare_and_full_preview_attrs() {
    let bare = parse_preview_attr(&TokenStream::new()).unwrap();
    assert_eq!(bare.width, DEFAULT_PREVIEW_WIDTH);
    assert_eq!(bare.height, DEFAULT_PREVIEW_HEIGHT);
    assert!(bare.name.is_none());

    let full = parse_preview_attr(&quote! {
        name = "Counter · Dark",
        size = (240, 160),
        theme = "dark",
        locale = "zh-CN",
        install = setup_preview,
    })
    .unwrap();
    assert_eq!(full.name.as_deref(), Some("Counter · Dark"));
    assert_eq!((full.width, full.height), (240, 160));
    assert_eq!(full.theme.as_deref(), Some("dark"));
    assert_eq!(full.locale.as_deref(), Some("zh-CN"));
    assert!(full.install.is_some());
}

#[test]
fn extracts_stacked_preview_attributes() {
    let mut func: ItemFn = syn::parse_quote! {
        #[preview(name = "Dark", size = (400, 200), theme = "dark")]
        #[allow(dead_code)]
        fn card() -> Entity { todo!() }
    };
    let specs = extract_preview_attrs(
        &quote!(name = "Light", size = (240, 160), theme = "light"),
        &mut func.attrs,
    )
    .unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].name.as_deref(), Some("Light"));
    assert_eq!(specs[1].name.as_deref(), Some("Dark"));
    assert_eq!(func.attrs.len(), 1);
}

#[test]
fn rejects_zero_size_and_unknown_option() {
    assert!(parse_preview_attr(&quote!(size = (0, 100))).is_err());
    assert!(parse_preview_attr(&quote!(bogus = 1)).is_err());
    assert!(parse_preview_attr(&quote!(dpr = 0.0)).is_err());
    assert!(parse_preview_attr(&quote!(dpr = 12.0)).is_err());
    assert!(parse_preview_attr(&quote!(format = "yuv420")).is_err());
    assert!(parse_preview_attr(&quote!(screen_insets = (1, 2, 3))).is_err());
}

#[test]
fn parses_physical_display_preview_options() {
    let full = parse_preview_attr(&quote! {
        name = "Compact Dial",
        size = (240, 240),
        dpr = 2.0,
        radius = 34,
        screen_insets = 1,
        safe_insets = (12, 10),
        format = "rgb565-swapped",
        theme = "dark",
    })
    .unwrap();
    assert_eq!(full.scale_q8, 512);
    assert_eq!(full.screen_radius, 34);
    assert_eq!(full.screen_insets, [1, 1, 1, 1]);
    assert_eq!(full.safe_insets, Some([12, 10, 12, 10]));
    assert_eq!(full.format, Some(PreviewFormat::Rgb565Swapped));

    let quad = parse_preview_attr(&quote! {
        dpr = 1.5,
        screen_insets = (2, 3, 4, 5),
        safe_insets = (10, 11, 12, 13),
        format = "rgb888",
    })
    .unwrap();
    assert_eq!(quad.scale_q8, 384);
    assert_eq!(quad.screen_insets, [2, 3, 4, 5]);
    assert_eq!(quad.safe_insets, Some([10, 11, 12, 13]));
    assert_eq!(quad.format, Some(PreviewFormat::Rgb888));
}
