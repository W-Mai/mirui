use super::*;
use crate::style::StyleFieldCodegen as _;
use miril::resolve::{
    Authored, Binding, Class, Inferred, Kind, OutlineAttr, PARAGRAPH_OVERRIDES, TransformAttr,
    WidgetDefault, resolve,
};
use mirui_schema::style::StyleFieldId;
use mirui_schema::text::ParagraphBase;
use mirui_schema::widget::WidgetDescriptor;

/// What the authored attributes of one widget turn into.
struct Translation {
    builder_calls: Vec<proc_macro2::TokenStream>,
    layout_preludes: Vec<proc_macro2::TokenStream>,
    layout_fields: Vec<proc_macro2::TokenStream>,
    preset: Option<StyleAttr>,
    classes: Option<StyleAttr>,
    component_fields: Vec<proc_macro2::TokenStream>,
    field_bindings: Vec<syn::Ident>,
    text_tuple_value: Option<proc_macro2::TokenStream>,
    capacity: Option<proc_macro2::TokenStream>,
    preedit_capacity: Option<proc_macro2::TokenStream>,
    text_paragraph_value: Option<proc_macro2::TokenStream>,
    /// Ordered like [`PARAGRAPH_OVERRIDES`].
    paragraph_overrides: [Option<proc_macro2::TokenStream>; 5],
    static_border_color: Option<proc_macro2::TokenStream>,
    id: Option<syn::Expr>,
    reactive_binds: Vec<ReactiveBind>,
    property_values: Vec<(syn::Ident, proc_macro2::TokenStream)>,
    layout_binds: Vec<LayoutBind>,
}

impl MiruiRune {
    pub(crate) fn parse_attrs(
        &self,
        attrs: &[DsAttr],
        widget: &syn::Ident,
        widget_kind: WidgetKind,
        var: &syn::Ident,
    ) -> ParsedAttrs {
        let widget_name = &*widget.to_string();
        let formatted = miril::ui::formatted_text_attrs(widget_name, attrs);
        let attrs = formatted.as_deref().unwrap_or(attrs);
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
        let (mut declared, rejected) =
            miril::anim::parse_animate(attrs, widget_kind == WidgetKind::Component);
        errors.extend(rejected.iter().map(syn::Error::to_compile_error));
        for entry in &mut declared {
            syn::visit_mut::VisitMut::visit_expr_mut(
                &mut crate::visit_id::IdRewriter {
                    captured: &mut id_lookups,
                },
                &mut entry.value,
            );
        }
        let (builtin, custom): (Vec<_>, Vec<_>) = declared
            .into_iter()
            .partition(|entry| !entry.slots.is_empty());
        if !builtin.is_empty() {
            transitions =
                Some(style::transition_array(&builtin).expect("built-in animation slots"));
        }
        custom_transitions.extend(
            custom
                .into_iter()
                .map(|entry| (entry.key.to_string(), entry)),
        );
        let plan = resolve(widget_name, widget.span(), attrs);
        errors.extend(plan.errors.iter().map(syn::Error::to_compile_error));
        let component_inserts = Vec::new();
        let mut translation = Translation {
            builder_calls: Vec::new(),
            layout_preludes: Vec::new(),
            layout_fields: Vec::new(),
            preset: None,
            classes: None,
            component_fields: Vec::new(),
            field_bindings: Vec::new(),
            text_tuple_value: None,
            capacity: None,
            preedit_capacity: None,
            text_paragraph_value: None,
            paragraph_overrides: Default::default(),
            static_border_color: None,
            id: None,
            reactive_binds: Vec::new(),
            property_values: Vec::new(),
            layout_binds: Vec::new(),
        };
        let mut constructor = None;
        let desc = mirui_schema::widget::widget_by_name(widget_name);
        let mut implied_border_width = None;
        let mut construction = Vec::new();
        let world = &self.world_expr;
        for entry in &plan.entries {
            match &entry.kind {
                Kind::Authored(a)
                    if desc.and_then(WidgetDescriptor::required_input) == Some(a.name.as_str()) =>
                {
                    let mut value = a.value.clone();
                    syn::visit_mut::VisitMut::visit_expr_mut(
                        &mut crate::visit_id::IdRewriter {
                            captured: &mut id_lookups,
                        },
                        &mut value,
                    );
                    constructor = Some(quote!(#value));
                }
                Kind::Authored(authored) => {
                    if desc.is_none() && matches!(authored.class, Class::Field) {
                        let marker = quote::format_ident!(
                            "__mirui_property_{}",
                            authored.name,
                            span = entry.span
                        );
                        translation
                            .component_fields
                            .push(quote! { let _ = __c.#marker(); });
                    }
                    self.translate_authored(
                        authored,
                        entry.span,
                        desc.is_some_and(WidgetDescriptor::uses_builder_init),
                        &mut translation,
                        &mut custom_transitions,
                        &mut id_lookups,
                        &mut errors,
                    )
                }
                Kind::Inferred(Inferred::AbsolutePosition) => translation
                    .layout_fields
                    .push(quote! { position: ::mirui::ui::layout::Position::Absolute }),
                Kind::Inferred(Inferred::BorderWidth { px }) => {
                    implied_border_width = Some(proc_macro2::Literal::i32_unsuffixed(*px));
                }
                Kind::Default(default) => match *default {
                    WidgetDefault::ScrollContainer => construction.push(quote! {
                        ::mirui::__macro_support::init_scroll_container(#world, #var);
                    }),
                    WidgetDefault::GridContainer => construction.push(quote! {
                        ::mirui::__macro_support::init_grid_container(#world, #var);
                    }),
                },
            }
        }
        let Translation {
            mut builder_calls,
            layout_preludes,
            layout_fields,
            preset,
            classes,
            component_fields,
            field_bindings,
            text_tuple_value,
            capacity,
            preedit_capacity,
            mut text_paragraph_value,
            paragraph_overrides,
            static_border_color,
            id,
            reactive_binds,
            property_values,
            layout_binds,
        } = translation;
        let inferred_border = implied_border_width.is_some();
        if let Some(color) = static_border_color {
            builder_calls.push(match implied_border_width {
                Some(width) => quote! { .border(#color, #width) },
                None => quote! { .border_color(#color) },
            });
        }
        if paragraph_overrides.iter().any(Option::is_some) {
            let label = mirui_schema::widget::widget_by_name(widget_name)
                .and_then(WidgetDescriptor::default_paragraph)
                == Some(ParagraphBase::Label);
            let mut paragraph = text_paragraph_value.unwrap_or_else(|| {
                if label {
                    quote! { ::mirui::ui::widgets::ParagraphStyle::label() }
                } else {
                    quote! { ::mirui::ui::widgets::ParagraphStyle::new() }
                }
            });
            for ((_, key), value) in PARAGRAPH_OVERRIDES.iter().zip(paragraph_overrides) {
                if let Some(value) = value {
                    let method = syn::Ident::new(key.method(), proc_macro2::Span::call_site());
                    paragraph = quote! { (#paragraph).#method(#value) };
                }
            }
            text_paragraph_value = Some(paragraph);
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
            constructor,
            style_fields: plan.explicit_fields(),
            inferred_border,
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

    /// Emit the tokens one authored attribute stands for.
    #[allow(clippy::too_many_arguments)]
    fn translate_authored(
        &self,
        authored: &Authored<'_>,
        span: proc_macro2::Span,
        uses_builder_init: bool,
        out: &mut Translation,
        custom_transitions: &mut std::collections::BTreeMap<String, miril::anim::TransitionIr>,
        id_lookups: &mut Vec<(syn::Ident, String)>,
        errors: &mut Vec<proc_macro2::TokenStream>,
    ) {
        let name = authored.name.as_str();
        let reactive = authored.binding == Binding::Reactive;
        let mut rewritten = authored.value.clone();
        syn::visit_mut::VisitMut::visit_expr_mut(
            &mut crate::visit_id::IdRewriter {
                captured: id_lookups,
            },
            &mut rewritten,
        );
        let value = &rewritten;
        let normalized;
        let value = if reactive {
            normalized = compose_input::normalize(value, &self.props);
            &normalized
        } else {
            value
        };
        let static_input = || compose_input::direct_prop(authored.value, &self.props).cloned();
        let reactive_bind = |property: syn::Ident| ReactiveBind {
            property,
            expr: reactive_read(value),
            format_expr: value.clone(),
            static_input: static_input(),
        };
        let property_ident = |property: &str| syn::Ident::new(property, span);
        let field_init = || {
            let field = syn::Ident::new(name, span);
            let shared = compose_input::share(value, &self.props);
            Self::field_init_tokens(&field, &shared)
        };

        match &authored.class {
            Class::Id => {
                if let syn::Expr::Lit(literal) = value
                    && !matches!(literal.lit, syn::Lit::Str(_))
                {
                    errors.push(
                        syn::Error::new_spanned(value, "widget id must be a string")
                            .to_compile_error(),
                    );
                } else {
                    out.id = Some(compose_input::normalize(value, &self.props));
                }
            }
            Class::Preset | Class::Classes => {
                let style = StyleAttr {
                    value: value.clone(),
                    reactive,
                    static_input: static_input(),
                };
                if matches!(authored.class, Class::Preset) {
                    out.preset = Some(style);
                } else {
                    out.classes = Some(style);
                }
            }
            Class::ResponsivePreset(layout) => out.layout_binds.push(LayoutBind {
                kind: LayoutBindKind::Style,
                span,
                value: (**layout).clone(),
            }),
            Class::ResponsiveClasses(layout) => out.layout_binds.push(LayoutBind {
                kind: LayoutBindKind::Class,
                span,
                value: (**layout).clone(),
            }),
            Class::Capacity { preedit } => {
                let slot = if *preedit {
                    &mut out.preedit_capacity
                } else {
                    &mut out.capacity
                };
                *slot = Some(quote! { #value });
            }
            Class::Frame { shared, .. } => match value {
                syn::Expr::Tuple(tuple) if !shared => {
                    let w = miril::style_expand::dimension_runtime(&tuple.elems[0]);
                    let h = miril::style_expand::dimension_runtime(&tuple.elems[1]);
                    out.layout_fields.push(quote! { width: #w });
                    out.layout_fields.push(quote! { height: #h });
                }
                other => {
                    let local = syn::Ident::new("__mirui_frame", proc_macro2::Span::mixed_site());
                    let dim = miril::style_expand::dimension_runtime(other);
                    out.layout_preludes.push(quote! { let #local = #dim; });
                    out.layout_fields.push(quote! { width: #local });
                    out.layout_fields.push(quote! { height: #local });
                }
            },
            Class::Inset { shared, .. } => match value {
                syn::Expr::Tuple(tuple) if !shared => {
                    let h_local =
                        syn::Ident::new("__mirui_inset_h", proc_macro2::Span::mixed_site());
                    let v_local =
                        syn::Ident::new("__mirui_inset_v", proc_macro2::Span::mixed_site());
                    let h = miril::style_expand::dimension_runtime(&tuple.elems[0]);
                    let v = miril::style_expand::dimension_runtime(&tuple.elems[1]);
                    out.layout_preludes
                        .push(quote! { let #h_local = #h; let #v_local = #v; });
                    out.layout_fields.push(quote! { left: #h_local });
                    out.layout_fields.push(quote! { right: #h_local });
                    out.layout_fields.push(quote! { top: #v_local });
                    out.layout_fields.push(quote! { bottom: #v_local });
                }
                other => {
                    let local = syn::Ident::new("__mirui_inset", proc_macro2::Span::mixed_site());
                    let dim = miril::style_expand::dimension_runtime(other);
                    out.layout_preludes.push(quote! { let #local = #dim; });
                    out.layout_fields.push(quote! { left: #local });
                    out.layout_fields.push(quote! { right: #local });
                    out.layout_fields.push(quote! { top: #local });
                    out.layout_fields.push(quote! { bottom: #local });
                }
            },
            Class::AspectRatio => {
                out.builder_calls.push(quote! { .aspect_ratio(#value) });
            }
            Class::GridColumns => {
                out.builder_calls.push(quote! { .columns(#value) });
            }
            Class::GridRowHeight => {
                let dim = miril::style_expand::dimension_runtime(value);
                out.builder_calls.push(quote! { .row_height(#dim) });
            }
            Class::ColSpan => {
                out.builder_calls.push(quote! { .col_span(#value) });
            }
            Class::Border { .. } => {
                let syn::Expr::Tuple(tuple) = value else {
                    unreachable!("the rewritten value keeps its shape");
                };
                let color = &tuple.elems[0];
                let width = &tuple.elems[1];
                out.builder_calls.push(quote! { .border(#color, #width) });
            }
            Class::OutlineShorthand { .. } => {
                let syn::Expr::Tuple(tuple) = value else {
                    unreachable!("the rewritten value keeps its shape");
                };
                let color = &tuple.elems[0];
                let width = &tuple.elems[1];
                out.builder_calls.push(quote! { .outline(#color, #width) });
            }
            Class::Outline(attr) => {
                let call = match attr {
                    OutlineAttr::Color => quote! { .outline_color(#value) },
                    OutlineAttr::Width => quote! { .outline_width(#value) },
                };
                out.builder_calls.push(call);
            }
            Class::Responsive(prop, layout) => out.layout_binds.push(LayoutBind {
                kind: LayoutBindKind::Prop(property_ident(prop.rust_name)),
                span,
                value: (**layout).clone(),
            }),
            Class::Property(prop) => out
                .property_values
                .push((property_ident(prop.rust_name), quote! { #value })),
            Class::Transform(transform) => {
                let property = property_ident(match transform {
                    TransformAttr::Translate => "Translate",
                    TransformAttr::Scale => "Scale",
                    TransformAttr::Rotate => "RotateDeg",
                    TransformAttr::Origin => "Origin",
                    TransformAttr::Channel(prop) => prop.rust_name,
                });
                if reactive {
                    out.reactive_binds.push(reactive_bind(property));
                } else {
                    out.property_values.push((property, quote!(#value)));
                }
            }
            Class::Bound(prop) => out
                .reactive_binds
                .push(reactive_bind(property_ident(prop.rust_name))),
            Class::BoundField => {
                let field = syn::Ident::new(name, span);
                let marker = quote::format_ident!("__mirui_property_{field}");
                let install = quote::format_ident!(
                    "__mirui_install_{field}",
                    span = proc_macro2::Span::mixed_site()
                );
                let value_name = syn::Ident::new("__mirui_value", proc_macro2::Span::mixed_site());
                let read = reactive_read(value);
                let once = static_input()
                    .map_or_else(|| quote!(false), |input| quote!(#input.__mirui_is_static()));
                let transition = custom_transitions.remove(name).map(|entry| {
                    let value = entry.value;
                    quote!(.with_transition(#value))
                });
                out.component_fields.push(quote! {
                    let #install = {
                        // Only an explicit conversion from Prop<V> can take this route.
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
                out.field_bindings.push(install);
            }
            Class::PrimaryText => out.text_tuple_value = Some(quote! { #value }),
            Class::Paragraph => out.text_paragraph_value = Some(quote! { #value }),
            Class::ParagraphPart(key) => {
                let slot = PARAGRAPH_OVERRIDES
                    .iter()
                    .position(|(_, other)| other == key)
                    .expect("a paragraph override");
                out.paragraph_overrides[slot] = Some(quote! { #value });
            }
            Class::TextPath => out.builder_calls.push(quote! { .text_path(#value) }),
            Class::ComponentSetter => {
                let method = syn::Ident::new(&format!("with_{name}"), span);
                out.component_fields.push(quote! { .#method(#value) });
            }
            Class::Style(spec) => match spec.target {
                style::Target::Layout => {
                    let key = quote::format_ident!("{}", spec.key);
                    if spec.id == StyleFieldId::Padding {
                        match style::padding(value) {
                            Ok(value) => out.layout_fields.push(quote! { #key: #value }),
                            Err(error) => errors.push(error.to_compile_error()),
                        }
                    } else {
                        let value = spec.layout_value(value, false);
                        out.layout_fields.push(quote! { #key: #value });
                    }
                }
                style::Target::Common => {
                    // Waits for the width the plan may imply.
                    if spec.id == StyleFieldId::BorderColor {
                        out.static_border_color = Some(quote! { #value });
                    } else {
                        let method = quote::format_ident!("{name}");
                        out.builder_calls.push(quote! { .#method(#value) });
                    }
                }
                style::Target::Text | style::Target::Button => {
                    out.component_fields.push(field_init());
                }
            },
            Class::Gap => {
                for field in style::fields(name) {
                    let key = quote::format_ident!("{}", field.key);
                    let value = field.layout_value(value, false);
                    out.layout_fields.push(quote! { #key: #value });
                }
            }
            Class::LayoutText => out.builder_calls.push(quote! { .text(#value) }),
            Class::Image => out.builder_calls.push(quote! { .image(#value) }),
            Class::Field if uses_builder_init => {
                let method = syn::Ident::new(name, span);
                let shared = compose_input::share(value, &self.props);
                out.component_fields.push(quote! { .#method(#shared) });
            }
            Class::Field => out.component_fields.push(field_init()),
            Class::Unknown => {
                let mut message = format!("unknown widget attribute `{name}`");
                let candidates = miril::resolve::attribute_names();
                if let Some(hint) = crate::diag::closest(name, candidates, 2) {
                    message.push_str(&format!(". did you mean `{hint}`?"));
                }
                errors.push(syn::Error::new(span, message).to_compile_error());
            }
        }
    }

    fn field_init_tokens(field_ident: &syn::Ident, value: &syn::Expr) -> proc_macro2::TokenStream {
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
