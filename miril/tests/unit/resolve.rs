use super::*;
use quote::quote;

fn plan(widget: &str, attrs: proc_macro2::TokenStream, check: impl FnOnce(WidgetPlan<'_>)) {
    let input = crate::layout::preprocess(quote!((#attrs))).unwrap();
    let attrs: xrune::ds_node::ds_attr::DsAttrs = syn::parse2(input).unwrap();
    check(resolve(widget, Span::call_site(), &attrs.attrs));
}

fn derived(plan: &WidgetPlan<'_>) -> (Vec<Inferred>, Vec<WidgetDefault>) {
    let mut inferred = Vec::new();
    let mut defaults = Vec::new();
    for entry in &plan.entries {
        match entry.kind {
            Kind::Inferred(value) => inferred.push(value),
            Kind::Default(value) => defaults.push(value),
            Kind::Authored(_) => {}
        }
    }
    (inferred, defaults)
}

#[test]
fn offsets_and_a_bare_border_color_imply_values() {
    plan("View", quote!(left: 4, border_color: accent), |plan| {
        assert_eq!(
            derived(&plan).0,
            [Inferred::AbsolutePosition, Inferred::BorderWidth { px: 1 }]
        );
        assert_eq!(
            Vec::from_iter(plan.explicit_fields()),
            ["border_color", "left", "position"]
        );
    });
    plan(
        "View",
        quote!(top: 4, position: Position::Relative, border: (accent, 2)),
        |plan| assert!(derived(&plan).0.is_empty()),
    );
    plan(
        "View",
        quote!(border_color: ${ accent }, border_width: 2),
        |plan| assert!(derived(&plan).0.is_empty()),
    );
}

#[test]
fn only_data_defaults_require_explicit_construction_steps() {
    plan("Scroll", quote!(), |p| {
        assert_eq!(derived(&p).1, [WidgetDefault::ScrollContainer])
    });
    plan("Spacer", quote!(), |p| assert!(derived(&p).1.is_empty()));
}

#[test]
fn shorthands_borrow_their_parts() {
    plan("View", quote!(frame: (w, h), gap: g), |plan| {
        let text = |expr: &Expr| quote::ToTokens::to_token_stream(expr).to_string();
        let entries: Vec<_> = plan.authored().collect();
        let Class::Frame {
            width,
            height,
            shared: false,
        } = entries[0].0.class
        else {
            panic!("expected a frame pair");
        };
        assert_eq!((text(width), text(height)), ("w".into(), "h".into()));
        assert!(matches!(entries[1].0.class, Class::Gap));
        assert_eq!(
            Vec::from_iter(plan.explicit_fields()),
            ["column_gap", "height", "row_gap", "width"]
        );
    });
}

#[test]
fn one_name_means_different_things_by_widget_and_binding() {
    let class = |widget: &str, attrs: proc_macro2::TokenStream| {
        let mut found = String::new();
        plan(widget, attrs, |plan| {
            found = match plan.authored().next().map(|(authored, _)| &authored.class) {
                Some(Class::PrimaryText) => "primary",
                Some(Class::LayoutText) => "layout",
                Some(Class::Field) => "field",
                Some(Class::BoundField) => "bound field",
                Some(Class::Bound(_)) => "bound",
                Some(Class::Transform(_)) => "transform",
                Some(Class::Style(_)) => "style",
                Some(_) => "other",
                None => "rejected",
            }
            .into();
        });
        found
    };
    assert_eq!(class("Button", quote!(text: t)), "primary");
    assert_eq!(class("View", quote!(text: t)), "layout");
    assert_eq!(class("Custom", quote!(text: t)), "field");
    assert_eq!(class("Custom", quote!(text: ${ t })), "bound field");
    assert_eq!(class("Text", quote!(text: ${ t })), "bound");
    assert_eq!(class("View", quote!(opacity: o)), "transform");
    assert_eq!(class("Custom", quote!(opacity: o)), "field");
    assert_eq!(class("Button", quote!(normal_color: c)), "style");
    assert_eq!(class("Image", quote!(normal_color: c)), "field");
    assert_eq!(class("View", quote!(bogus: ${ b })), "rejected");
}

#[test]
fn rejected_attributes_have_no_entry() {
    for (widget, attrs, message) in [
        ("Custom", quote!(a: 1, a: 2), "duplicate component property"),
        ("View", quote!(id: "a", id: "b"), "duplicate `id` attribute"),
        (
            "Text",
            quote!(paragraph: a, paragraph: b),
            "duplicate `paragraph` attribute",
        ),
        (
            "Button",
            quote!(paragraph: a, paragraph: ${ b }),
            "duplicate `paragraph` attribute",
        ),
        (
            "Button",
            quote!(overflow: a, overflow: b),
            "duplicate `overflow` attribute",
        ),
        ("Text", quote!(other: 1), "Text has no attribute `other`"),
        (
            "TextInput",
            quote!(lines: ${ n }),
            "`lines` does not support reactive `$` binding",
        ),
    ] {
        plan(widget, attrs, |plan| {
            assert_eq!(plan.errors.len(), 1);
            assert!(plan.errors[0].to_string().contains(message), "{message}");
        });
    }
}

#[test]
fn outline_attributes_resolve_on_builtin_and_custom_widgets_and_reject_conflicts() {
    for widget in ["View", "Custom"] {
        plan(widget, quote!(outline: (accent, 2)), |p| {
            assert!(p.errors.is_empty(), "{widget}: {:?}", p.errors);
            assert!(derived(&p).0.is_empty());
            let entries: Vec<_> = p.authored().collect();
            assert!(matches!(entries[0].0.class, Class::OutlineShorthand { .. }));
            assert_eq!(
                Vec::from_iter(p.explicit_fields()),
                ["outline_color", "outline_width"]
            );
            assert_eq!(p.explicit_mask(), style_bits("outline"));
        });
        plan(widget, quote!(outline_color: accent), |p| {
            assert!(p.errors.is_empty(), "{widget}: {:?}", p.errors);
            assert!(derived(&p).0.is_empty());
            let entries: Vec<_> = p.authored().collect();
            assert!(matches!(
                entries[0].0.class,
                Class::Outline(OutlineAttr::Color)
            ));
            assert_eq!(Vec::from_iter(p.explicit_fields()), ["outline_color"]);
            assert_eq!(p.explicit_mask(), style_bits("outline_color"));
        });
        plan(
            widget,
            quote!(outline_color: ${ c }, outline_width: ${ w }),
            |p| {
                assert!(p.errors.is_empty(), "{widget}: {:?}", p.errors);
                let entries: Vec<_> = p.authored().collect();
                assert!(matches!(entries[0].0.class, Class::Bound(_)));
                assert!(matches!(entries[1].0.class, Class::Bound(_)));
                assert_eq!(
                    Vec::from_iter(p.explicit_fields()),
                    ["outline_color", "outline_width"]
                );
                assert_eq!(p.explicit_mask(), style_bits("outline"));
            },
        );
    }

    for (widget, attrs, message) in [
        (
            "View",
            quote!(outline: (accent, 2), outline_width: 4),
            "already set by `outline`",
        ),
        (
            "View",
            quote!(outline_width: 4, outline: (accent, 2)),
            "conflicts with `outline`",
        ),
        (
            "View",
            quote!(outline: ${ (accent, 2) }),
            "`outline` does not support reactive `$` binding",
        ),
        (
            "View",
            quote!(outline: accent),
            "`outline` must be a two-element tuple",
        ),
        (
            "View",
            quote!(outline_width: @width { width }),
            "`outline_width` does not support layout-responsive `@` binding",
        ),
        (
            "View",
            quote!(outline: @width { (accent, width) }),
            "`outline` does not support layout-responsive `@` binding",
        ),
    ] {
        plan(widget, attrs, |p| {
            assert!(!p.errors.is_empty(), "expected error `{message}`");
            assert!(
                p.errors[0].to_string().contains(message),
                "got: {}",
                p.errors[0]
            );
        });
    }
}
