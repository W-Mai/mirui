use super::*;
use crate::resolve::Class;
use mirui_schema::prop::PropId;
use quote::{ToTokens, quote};

#[test]
fn container_requires_a_single_static_true() {
    let tree = parse_ui(quote!(View(container: true))).unwrap();
    let UiNodeIr::Widget(view) = &tree.nodes[0] else {
        panic!("expected a View");
    };
    assert!(view.is_container);
    assert!(view.resolve().entries.is_empty());
    for input in [
        quote!(View(container: false)),
        quote!(View(container: ${ true })),
        quote!(View(container: @width { true })),
    ] {
        let error = parse_ui(input).err().unwrap().to_string();
        assert!(error.contains("only accepts static"), "{error}");
    }
    let error = parse_ui(quote!(View(container: true, container: true)))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("duplicate `container`"), "{error}");
}

#[test]
fn parses_static_widget_presence_and_rejects_duplicate_and_bound_values() {
    let ir = parse_ui(quote!(View(enter: SNAPPY.fade(), exit: SNAPPY.slide_px(0, 12)))).unwrap();
    let UiNodeIr::Widget(view) = &ir.nodes[0] else {
        panic!("expected a View");
    };
    assert_eq!(
        view.enter.as_ref().unwrap().to_token_stream().to_string(),
        quote!(SNAPPY.fade()).to_string()
    );
    assert_eq!(
        view.exit.as_ref().unwrap().to_token_stream().to_string(),
        quote!(SNAPPY.slide_px(0, 12)).to_string()
    );
    assert!(view.resolve().entries.is_empty());
    for (input, diagnostic) in [
        (quote!(View(enter: a, enter: b)), "duplicate `enter`"),
        (quote!(View(exit: a, exit: b)), "duplicate `exit`"),
        (
            quote!(View(exit: ${ a })),
            "`exit` requires a static Rust expression",
        ),
        (
            quote!(View(enter: @width { width })),
            "`enter` requires a static Rust expression",
        ),
    ] {
        let error = parse_ui(input).err().unwrap().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[test]
fn parses_nested_widgets_reactive_props_layout_and_events() {
    let ir = parse_ui(quote! {
        Column (padding: 12, gap: 8, width: @width { width / 2 }) {
            Text (text: ${ format_args!("Count: {}", count) }, capacity: 16)
            Button ("+1", id: "inc") on Tap { inc(); }
            if ${ active } {
                View (frame: (20, 20), bg_color: ColorToken::Primary)
            }
        }
    })
    .unwrap();
    assert_eq!(ir.nodes.len(), 1);
    let UiNodeIr::Widget(col) = &ir.nodes[0] else {
        panic!("expected root Column widget");
    };
    assert_eq!(col.widget_id, Some(WidgetId::Column));
    assert_eq!(col.children.len(), 3);
    assert!(col.resolve().authored().any(|(authored, _)| matches!(
        &authored.class,
        Class::Responsive(prop, _) if prop.id == PropId::Width
    )));
}
