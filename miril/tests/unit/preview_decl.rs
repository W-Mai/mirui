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
}
