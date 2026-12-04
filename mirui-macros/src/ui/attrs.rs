use super::*;
use crate::style::StyleFieldCodegen as _;
use miril::resolve::{Class, Inferred, Kind, WidgetDefault, resolve};
use miril::ui_rules::{AttributeRules, check_animate_declaration, is_capacity_attr};
use mirui_schema::widget::DefaultDirection;

impl MiruiRune {
    pub(crate) fn parse_attrs(
        &self,
        attrs: &[DsAttr],
        widget_name: &str,
        widget_kind: WidgetKind,
        has_handlers: bool,
        var: &syn::Ident,
    ) -> ParsedAttrs {
        let formatted = miril::ui::formatted_text_attrs(widget_name, attrs);
        let attrs = formatted.as_deref().unwrap_or(attrs);
        let mut builder_calls = Vec::new();
        let mut layout_preludes = Vec::new();
        let mut layout_fields = Vec::new();
        let mut preset = None;
        let mut classes = None;
        let mut errors = Vec::new();
        let mut id_lookups: Vec<(syn::Ident, String)> = Vec::new();
        let presence = match miril::anim::parse_presence(attrs) {
            Ok((mut enter, mut exit)) => {
                for value in enter.iter_mut().chain(exit.iter_mut()) {
                    syn::visit_mut::VisitMut::visit_expr_mut(
                        &mut crate::visit_id::IdRewriter {
                            captured: &mut id_lookups,
                        },
                        value,
                    );
                }
                style::presence_array(enter.as_ref(), exit.as_ref())
            }
            Err(error) => {
                errors.push(error.to_compile_error());
                None
            }
        };
        let mut transitions = None;
        let mut custom_transitions = std::collections::BTreeMap::new();
        let mut seen_animate = false;
        for attr in attrs
            .iter()
            .filter(|attr| attr.name.as_ref().is_some_and(|name| name == "animate"))
        {
            let result = check_animate_declaration(seen_animate, attr).and_then(|()| {
                let mut value = attr.value.clone();
                syn::visit_mut::VisitMut::visit_expr_mut(
                    &mut crate::visit_id::IdRewriter {
                        captured: &mut id_lookups,
                    },
                    &mut value,
                );
                miril::anim::parse_transitions(&value, widget_kind == WidgetKind::Component)
            });
            seen_animate = true;
            match result {
                Ok(entries) => {
                    let (builtin, custom): (Vec<_>, Vec<_>) = entries
                        .into_iter()
                        .partition(|entry| !entry.slots.is_empty());
                    if !builtin.is_empty() {
                        transitions = Some(
                            style::transition_array(&builtin).expect("built-in animation slots"),
                        );
                    }
                    custom_transitions.extend(
                        custom
                            .into_iter()
                            .map(|entry| (entry.key.to_string(), entry)),
                    );
                }
                Err(error) => errors.push(error.to_compile_error()),
            }
        }
        let is_builtin_widget = mirui_schema::widget::widget_by_name(widget_name).is_some();
        let plan = resolve(widget_name, attrs, has_handlers);
        let mut static_border_color: Option<proc_macro2::TokenStream> = None;
        if is_builtin_widget && let Err(error) = miril::anim::validate_transform_attributes(attrs) {
            errors.push(error.to_compile_error());
        }
        let mut component_inserts = Vec::new();
        match miril::ui::parse_container(attrs) {
            Ok(true) => component_inserts.push(quote! { ::mirui::ui::LayoutContainer }),
            Ok(false) => {}
            Err(error) => errors.push(error.to_compile_error()),
        }
        let mut component_fields = Vec::new();
        let mut field_bindings = Vec::new();
        let mut component_field_names = std::collections::BTreeSet::new();
        let mut text_tuple_value: Option<proc_macro2::TokenStream> = None;
        let mut capacity: Option<proc_macro2::TokenStream> = None;
        let mut preedit_capacity: Option<proc_macro2::TokenStream> = None;
        let mut text_paragraph_value: Option<proc_macro2::TokenStream> = None;
        let mut text_align: Option<proc_macro2::TokenStream> = None;
        let mut text_wrap: Option<proc_macro2::TokenStream> = None;
        let mut text_overflow: Option<proc_macro2::TokenStream> = None;
        let mut text_max_lines: Option<proc_macro2::TokenStream> = None;
        let mut text_line_height: Option<proc_macro2::TokenStream> = None;
        let mut id = None;
        let mut reactive_binds: Vec<ReactiveBind> = Vec::new();
        let mut property_values = Vec::new();
        let mut layout_binds = Vec::new();

        let is_text_widget = widget_name == "Text";
        let is_button_widget = widget_name == "Button";

        let mut rules = AttributeRules::new(widget_name);
        for attr in attrs {
            if attr.name.as_ref().is_some_and(|name| {
                name == "animate" || name == "enter" || name == "exit" || name == "container"
            }) {
                continue;
            }
            let mut rewritten = attr.value.clone();
            syn::visit_mut::VisitMut::visit_expr_mut(
                &mut crate::visit_id::IdRewriter {
                    captured: &mut id_lookups,
                },
                &mut rewritten,
            );
            let value = &rewritten;
            let normalized;
            let value = if attr.reactive {
                normalized = compose_input::normalize(value, &self.props);
                &normalized
            } else {
                value
            };

            let name = match rules.name(attr) {
                Ok(name) => name,
                Err(error) => {
                    errors.push(error.to_compile_error());
                    continue;
                }
            };
            let attr_span = AttributeRules::span(attr);
            if let Err(error) = rules.check(&name, attr) {
                errors.push(error.to_compile_error());
                continue;
            }

            let channels = if is_builtin_widget {
                miril::anim::transform_fields(&name)
            } else {
                &[]
            };
            if !channels.is_empty() {
                let property = match name.as_str() {
                    "scale" => "Scale",
                    "translate" => "Translate",
                    "rotate" => "RotateDeg",
                    "origin" => "Origin",
                    _ => reactive_property(widget_name, &name).expect("transform property"),
                };
                let property = syn::Ident::new(property, attr_span);
                let tokens = quote!(#value);
                if attr.reactive {
                    reactive_binds.push(ReactiveBind {
                        property,
                        expr: reactive_read(value),
                        format_expr: value.clone(),
                        static_input: compose_input::direct_prop(&attr.value, &self.props).cloned(),
                    });
                } else {
                    property_values.push((property, tokens));
                }
                continue;
            }

            if matches!(name.as_str(), "style" | "class") {
                let target = if name == "style" {
                    &mut preset
                } else {
                    &mut classes
                };
                let next = StyleAttr {
                    value: value.clone(),
                    reactive: attr.reactive,
                    static_input: compose_input::direct_prop(&attr.value, &self.props).cloned(),
                };
                *target = Some(next);
                continue;
            }
            if name == "frame" {
                match value {
                    syn::Expr::Tuple(tuple) => {
                        let w = &tuple.elems[0];
                        let h = &tuple.elems[1];
                        layout_fields.push(quote! { width: ::mirui::types::Dimension::from(#w) });
                        layout_fields.push(quote! { height: ::mirui::types::Dimension::from(#h) });
                    }
                    other => {
                        let local =
                            syn::Ident::new("__mirui_frame", proc_macro2::Span::mixed_site());
                        layout_preludes
                            .push(quote! { let #local = ::mirui::types::Dimension::from(#other); });
                        layout_fields.push(quote! { width: #local });
                        layout_fields.push(quote! { height: #local });
                    }
                }
                continue;
            }
            if name == "border" {
                let syn::Expr::Tuple(tuple) = value else {
                    unreachable!("the attribute rules require a two-element tuple");
                };
                let color = &tuple.elems[0];
                let width = &tuple.elems[1];
                builder_calls.push(quote! { .border(#color, #width) });
                continue;
            }
            if is_capacity_attr(widget_name, &name) {
                let slot = if name == "capacity" {
                    &mut capacity
                } else {
                    &mut preedit_capacity
                };
                *slot = Some(quote! { #value });
                continue;
            }

            if crate::layout_reactive::is_layout_placeholder(&attr.value) {
                match responsive_property(widget_name, &name) {
                    Some(property) => {
                        match crate::layout_reactive::LayoutValue::parse_expr(&attr.value) {
                            Ok(Some(value)) => layout_binds.push(LayoutBind {
                                property: syn::Ident::new(property, attr_span),
                                value,
                            }),
                            Ok(None) => unreachable!("layout placeholder already checked"),
                            Err(error) => errors.push(error.to_compile_error()),
                        }
                    }
                    None => errors.push(
                        syn::Error::new(
                            attr_span,
                            format!("`{name}` does not support layout-responsive `@` binding"),
                        )
                        .to_compile_error(),
                    ),
                }
                continue;
            }

            if !attr.reactive
                && (name == "scroll_offset"
                    || (name == "transform"
                        && mirui_schema::widget::widget_by_name(widget_name).is_some()))
            {
                let property = syn::Ident::new(
                    reactive_property(widget_name, &name).expect("built-in property"),
                    attr_span,
                );
                property_values.push((property, quote! { #value }));
                continue;
            }

            // Must run before the Text / Component `text` routes below, or a
            // reactive `text` gets frozen as static content instead of bound.
            if attr.reactive {
                if widget_kind == WidgetKind::Component
                    && ((name == "text" && !is_text_widget && !is_button_widget)
                        || reactive_property(widget_name, &name).is_none())
                {
                    let field = syn::Ident::new(&name, attr_span);
                    if !component_field_names.insert(name.clone()) {
                        errors.push(
                            syn::Error::new(
                                attr_span,
                                format!("duplicate component property `{field}`"),
                            )
                            .to_compile_error(),
                        );
                        continue;
                    }
                    let marker = quote::format_ident!("__mirui_property_{field}");
                    let install = quote::format_ident!(
                        "__mirui_install_{field}",
                        span = proc_macro2::Span::mixed_site()
                    );
                    let value_name =
                        syn::Ident::new("__mirui_value", proc_macro2::Span::mixed_site());
                    let read = reactive_read(value);
                    let once = compose_input::direct_prop(&attr.value, &self.props)
                        .map_or_else(|| quote!(false), |input| quote!(#input.__mirui_is_static()));
                    let transition = custom_transitions.remove(&name).map(|entry| {
                        let value = entry.value;
                        quote!(.with_transition(#value))
                    });
                    component_fields.push(quote! {
                        let #install = {
                            // An inherent field declaration selects a typed property. Components
                            // without one keep the existing forwarded Prop conversion.
                            #[allow(dead_code)]
                            trait ForwardInput {
                                fn #marker(&self) -> ::mirui::__macro_support::ForwardProp {
                                    ::mirui::__macro_support::ForwardProp
                                }
                            }
                            impl<T> ForwardInput for T {}
                            __c.#marker() #transition .__mirui_prepare_field(&mut __c.#field, #once, move || {
                                let #value_name = #read;
                                ::core::convert::Into::into(#value_name)
                            })
                        };
                    });
                    field_bindings.push(install);
                    continue;
                }
                match reactive_property(widget_name, &name) {
                    Some(property) => {
                        reactive_binds.push(ReactiveBind {
                            property: syn::Ident::new(property, attr_span),
                            expr: reactive_read(value),
                            format_expr: value.clone(),
                            static_input: compose_input::direct_prop(&attr.value, &self.props)
                                .cloned(),
                        });
                        continue;
                    }
                    None => {
                        errors.push(
                            syn::Error::new(
                                attr_span,
                                format!("`{name}` does not support reactive `$` binding"),
                            )
                            .to_compile_error(),
                        );
                        continue;
                    }
                }
            }

            if (is_text_widget || is_button_widget) && name == "text" {
                text_tuple_value = Some(quote! { #value });
                continue;
            }

            if (is_text_widget || is_button_widget) && name == "paragraph" {
                text_paragraph_value = Some(quote! { #value });
                continue;
            }

            if (is_text_widget || is_button_widget)
                && matches!(
                    name.as_str(),
                    "text_align" | "text_wrap" | "overflow" | "max_lines" | "line_height"
                )
            {
                let slot = match name.as_str() {
                    "text_align" => &mut text_align,
                    "text_wrap" => &mut text_wrap,
                    "overflow" => &mut text_overflow,
                    "max_lines" => &mut text_max_lines,
                    "line_height" => &mut text_line_height,
                    _ => unreachable!(),
                };
                if slot.replace(quote! { #value }).is_some() {
                    errors.push(
                        syn::Error::new(attr_span, format!("duplicate `{name}` attribute"))
                            .to_compile_error(),
                    );
                }
                continue;
            }

            if is_text_widget && name == "path" {
                builder_calls.push(quote! { .text_path(#value) });
                continue;
            }

            if is_component_style_field(widget_name, name.as_str()) {
                let method = syn::Ident::new(&format!("with_{name}"), attr_span);
                component_fields.push(quote! { .#method(#value) });
                continue;
            }

            if widget_kind == WidgetKind::Component && name == "text" {
                let field_ident = syn::Ident::new(&name, attr_span);
                let shared = compose_input::share(value, &self.props);
                component_fields.push(Self::field_init_tokens(
                    &field_ident,
                    &shared,
                    &mut component_field_names,
                ));
                continue;
            }

            let mut is_layout = false;
            for field in style::fields(&name).filter(|field| field.target == style::Target::Layout)
            {
                let key = quote::format_ident!("{}", field.key);
                let value = if name == "padding" {
                    match style::padding(value) {
                        Ok(expr) => expr,
                        Err(error) => {
                            errors.push(error.to_compile_error());
                            is_layout = true;
                            continue;
                        }
                    }
                } else {
                    field.layout_value(value, false)
                };
                layout_fields.push(quote! { #key: #value });
                is_layout = true;
            }
            if is_layout {
                continue;
            }

            if style::fields(&name).any(|field| field.target == style::Target::Common) {
                if name == "border_color" {
                    static_border_color = Some(quote! { #value });
                } else {
                    let name = quote::format_ident!("{name}");
                    builder_calls.push(quote! { .#name(#value) });
                }
                continue;
            }

            match name.as_str() {
                "text" => builder_calls.push(quote! { .text(#value) }),
                "image" => builder_calls.push(quote! { .image(#value) }),
                "id" => match Self::extract_id_str(value) {
                    Some(s) => id = Some(s),
                    None => errors.push(
                        syn::Error::new_spanned(
                            value,
                            "id attribute must be a string literal, e.g. `id: \"submit\"`",
                        )
                        .to_compile_error(),
                    ),
                },
                unknown => match widget_kind {
                    WidgetKind::Component => {
                        let field_ident = syn::Ident::new(unknown, attr_span);
                        let shared = compose_input::share(value, &self.props);
                        component_fields.push(Self::field_init_tokens(
                            &field_ident,
                            &shared,
                            &mut component_field_names,
                        ));
                    }
                    WidgetKind::Layout | WidgetKind::IllegalLowercase => {
                        let mut msg = format!("unknown widget attribute `{unknown}`");
                        let candidates = style::common_names()
                            .chain(["frame", "border", "text", "image", "id", "style", "class"]);
                        if let Some(hint) = crate::diag::closest(unknown, candidates, 2) {
                            msg.push_str(&format!(". did you mean `{hint}`?"));
                        }
                        errors.push(syn::Error::new(attr_span, msg).to_compile_error());
                    }
                },
            }
        }
        let mut implied_border_width = None;
        let mut default_direction = None;
        let mut construction = Vec::new();
        let world = &self.world_expr;
        for entry in &plan.entries {
            match entry.kind {
                // Authored values are translated by the attribute loop above.
                Kind::Authored(authored) => match authored.class {
                    Class::LayoutField(_) | Class::VisualField(_) | Class::TransformChannel(_) => {}
                },
                Kind::Inferred(Inferred::AbsolutePosition) => {
                    layout_fields.push(quote! { position: ::mirui::ui::layout::Position::Absolute })
                }
                Kind::Inferred(Inferred::BorderWidth { px }) => {
                    implied_border_width = Some(proc_macro2::Literal::i32_unsuffixed(px));
                }
                Kind::Default(default) => match default {
                    WidgetDefault::Direction(direction) => {
                        let direction = direction_ident(direction);
                        default_direction = Some(
                            quote! { direction: mirui::ui::layout::FlexDirection::#direction },
                        );
                    }
                    WidgetDefault::Grow => {
                        layout_fields.push(quote! { grow: mirui::types::Fixed::ONE });
                    }
                    WidgetDefault::ZeroMinWidth => {
                        layout_fields.push(quote! { min_width: mirui::types::Dimension::ZERO });
                    }
                    WidgetDefault::ZeroMinHeight => {
                        layout_fields.push(quote! { min_height: mirui::types::Dimension::ZERO });
                    }
                    WidgetDefault::ClipChildren => construction.push(quote! {
                        if let Some(__style) = (#world).get_mut::<mirui::ui::Style>(#var) {
                            __style.clip_children = true;
                        }
                    }),
                    WidgetDefault::HitTestTransparent => {
                        component_inserts.push(quote! { ::mirui::ui::IgnoreHitTest });
                    }
                    WidgetDefault::ScrollContainer => construction.push(quote! {
                        ::mirui::__macro_support::init_scroll_container(#world, #var);
                    }),
                },
            }
        }
        if let Some(default_direction) = default_direction {
            layout_fields.insert(0, default_direction);
        }
        if let Some(color) = static_border_color {
            builder_calls.push(match implied_border_width {
                Some(width) => quote! { .border(#color, #width) },
                None => quote! { .border_color(#color) },
            });
        }
        if text_align.is_some()
            || text_wrap.is_some()
            || text_overflow.is_some()
            || text_max_lines.is_some()
            || text_line_height.is_some()
        {
            let mut paragraph = text_paragraph_value.unwrap_or_else(|| {
                if is_button_widget {
                    quote! { ::mirui::ui::widgets::ParagraphStyle::label() }
                } else {
                    quote! { ::mirui::ui::widgets::ParagraphStyle::new() }
                }
            });
            if let Some(align) = text_align {
                paragraph = quote! { (#paragraph).with_align(#align) };
            }
            if let Some(wrap) = text_wrap {
                paragraph = quote! { (#paragraph).with_wrap(#wrap) };
            }
            if let Some(overflow) = text_overflow {
                paragraph = quote! { (#paragraph).with_overflow(#overflow) };
            }
            if let Some(max_lines) = text_max_lines {
                paragraph = quote! { (#paragraph).with_max_lines(#max_lines) };
            }
            if let Some(line_height) = text_line_height {
                paragraph = quote! { (#paragraph).with_line_height(#line_height) };
            }
            text_paragraph_value = Some(paragraph);
        }
        if is_text_widget {
            // Text is built from its content and paragraph alone, so any other
            // field would be dropped without a word.
            for field in &component_field_names {
                errors.push(
                    syn::Error::new(
                        proc_macro2::Span::call_site(),
                        format!("Text has no attribute `{field}`"),
                    )
                    .to_compile_error(),
                );
            }
        }
        for entry in custom_transitions.into_values() {
            let key = &entry.key;
            errors.push(syn::Error::new(key.span(),
                format!("animation key `{key}` requires a reactive field binding `{key}: ${{ ... }}` on this component")
            ).to_compile_error());
        }
        ParsedAttrs {
            builder_calls,
            layout_preludes,
            layout_fields,
            preset,
            classes,
            presence,
            transitions,
            style_fields: plan.explicit_fields(),
            construction,
            errors,
            component_inserts,
            component_fields,
            field_bindings,
            text_tuple_value,
            capacity,
            preedit_capacity,
            text_paragraph_value,
            id,
            id_lookups,
            reactive_binds,
            property_values,
            layout_binds,
        }
    }

    fn extract_id_str(expr: &syn::Expr) -> Option<syn::LitStr> {
        if let syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) = expr
        {
            Some(s.clone())
        } else {
            None
        }
    }

    fn field_init_tokens(
        field_ident: &syn::Ident,
        value: &syn::Expr,
        names: &mut std::collections::BTreeSet<String>,
    ) -> proc_macro2::TokenStream {
        if !names.insert(field_ident.to_string()) {
            return syn::Error::new(
                field_ident.span(),
                format!("duplicate component property `{field_ident}`"),
            )
            .to_compile_error();
        }
        let is_float_literal = matches!(
            value,
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Float(_),
                ..
            })
        );
        if is_float_literal {
            quote! { __c.#field_ident = #value; }
        } else {
            quote! { __c.#field_ident = (#value).into(); }
        }
    }
}

/// The `FlexDirection` variant, spelled as the schema variant.
pub(super) fn direction_ident(direction: DefaultDirection) -> proc_macro2::Ident {
    proc_macro2::Ident::new(&format!("{direction:?}"), proc_macro2::Span::call_site())
}
