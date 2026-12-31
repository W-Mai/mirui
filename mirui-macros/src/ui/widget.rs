use super::*;
use crate::event_attr;
use crate::layout_reactive::{DependencyCodegen as _, LayoutValueCodegen as _};
use mirui_schema::widget::{WidgetDescriptor, widget_by_name};

impl MiruiRune {
    fn emit_on_dispatch(
        widget_name: &str,
        handlers: &[&EventHandlerIr],
        widget_var: &syn::Ident,
        world: &proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        let mut tokens = proc_macro2::TokenStream::new();
        for handler in handlers {
            let event = &handler.name;
            let host = match &handler.qualifier {
                Some(qualifier) => quote!(#qualifier),
                None if RESERVED_LAYOUT_NAMES.contains(&widget_name) => quote!(::mirui::ui::Widget),
                None => {
                    let component = syn::Ident::new(widget_name, proc_macro2::Span::call_site());
                    if widget_by_name(widget_name).is_some() {
                        quote!(::mirui::ui::widgets::#component)
                    } else {
                        quote!(#component)
                    }
                }
            };
            let key = syn::Ident::new("__mirui_event_key", proc_macro2::Span::mixed_site());
            let callback_name = syn::LitStr::new(&format!("on {event}"), handler.name.span());
            let callback =
                match event_attr::lower_inline_callback(&handler.callback, &key, &callback_name) {
                    Ok(callback) => callback,
                    Err(error) => {
                        tokens.extend(error.to_compile_error());
                        continue;
                    }
                };
            let install = quote! {
                let __mirui_callback: ::mirui::__macro_support::EventCallback<
                    _, ::mirui::__macro_support::NodeContext,
                > = #callback;
                ::mirui::__macro_support::install_entity_event(
                    #world, #widget_var, #key, __mirui_callback,
                );
            };
            let selector = if handler.qualifier.is_none()
                && !RESERVED_LAYOUT_NAMES.contains(&widget_name)
                && !widget_by_name(widget_name)
                    .is_some_and(|desc| desc.uses_direct_event_selector())
            {
                let kind = quote::format_ident!("{widget_var}_kind");
                quote!(::mirui::__macro_support::component_event(#kind, #host::#event))
            } else {
                quote!(#host::#event)
            };
            let resolved_selector = quote! {
                {
                    #[allow(unused_imports)]
                    use ::mirui::input::event::drag_drop::DropSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::focus::FocusSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::gesture::GestureSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::hover::HoverSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::input::InputSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::layout::LayoutSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::press::PressSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::input::event::scroll::ScrollSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::ui::clipboard::ClipboardSelectors as _;
                    #[allow(unused_imports)]
                    use ::mirui::ui::selection::SelectionSelectors as _;
                    #selector
                }
            };
            let options = &handler.options;
            let binding = if options.is_empty() {
                quote! {
                    let #key = #resolved_selector;
                    #install
                }
            } else {
                quote! {
                    match (#resolved_selector).configure((#(#options,)*)) {
                        ::core::result::Result::Ok(#key) => { #install }
                        ::core::result::Result::Err(error) => {
                            ::mirui::warn!(
                                target: "mirui::event::install",
                                "skipping event binding: {:?}",
                                error,
                            );
                        }
                    }
                }
            };
            tokens.extend(quote! {
                {
                    #binding
                }
            });
        }
        tokens
    }
    // Type inference links the witnesses to the actual insertions. None of
    // the attachment expressions run before their normal evaluation point.
    pub(super) fn preflight(cmd: &WidgetCmd) -> proc_macro2::TokenStream {
        let mut checks = proc_macro2::TokenStream::new();
        if cmd.enchants.is_empty() {
            return checks;
        }
        let var = &cmd.var;
        let host = quote::format_ident!("{var}_primary");
        let styles = quote::format_ident!("{var}_inline");
        let initial = usize::from(
            cmd.preset.is_some()
                || cmd
                    .layout_binds
                    .iter()
                    .any(|b| matches!(b.kind, LayoutBindKind::Style)),
        );
        checks.extend(quote!(let mut #styles=#initial;));
        if cmd.kind == WidgetKind::Component {
            checks.extend(quote!(let #host=::core::marker::PhantomData::<fn()->_>;));
        }
        for i in 0..cmd.enchants.len() {
            let w = quote::format_ident!("{var}_probe_{i}");
            let unique = (cmd.kind == WidgetKind::Component).then(|| {
                quote!(
                    assert!(__key(#w)!=__key(#host),"duplicate primary component");
                )
            });
            checks.extend(quote!{
                let #w=::core::marker::PhantomData::<fn()->_>;
                {
                    fn __key<T:'static>(_: ::core::marker::PhantomData<fn()->T>)->::core::any::TypeId{::core::any::TypeId::of::<T>()}
                    #unique
                    if __key(#w)==::core::any::TypeId::of::<::mirui::ui::Style>(){#styles+=1;}
                }
            });
        }
        checks.extend(quote!(assert!(#styles<=1,"one inline style per node");));
        checks
    }
    pub(super) fn emit_widget(
        cmd: &WidgetCmd,
        world: &proc_macro2::TokenStream,
        parent_var: &proc_macro2::TokenStream,
        reserved: Option<&syn::Ident>,
    ) -> proc_macro2::TokenStream {
        let var = &cmd.var;
        let attrs = &cmd.attrs;
        let layout_preludes = &cmd.layout_preludes;
        let layout_fields = &cmd.layout_fields;
        let errors = &cmd.errors;

        let mut tokens = proc_macro2::TokenStream::new();
        let mut inserted = Vec::new();

        for e in errors {
            tokens.extend(e.clone());
        }

        for (ident, key) in &cmd.id_lookups {
            tokens.extend(quote! {
                let #ident = ::mirui::__macro_support::ReservedWidget::resolve(&*(#world), #key)
                    .expect(concat!("ui!: id '", #key, "' not found in IdMap"));
            });
        }

        let on_handlers: Vec<&EventHandlerIr> = cmd.on_handlers.iter().collect();
        let layout_call = if layout_fields.is_empty() {
            quote! {}
        } else if layout_preludes.is_empty() {
            quote! { .layout(mirui::ui::layout::LayoutStyle { #(#layout_fields,)* ..Default::default() }) }
        } else {
            quote! {
                .layout({
                    #(#layout_preludes)*
                    mirui::ui::layout::LayoutStyle { #(#layout_fields,)* ..Default::default() }
                })
            }
        };

        let builder = match reserved {
            Some(reserved) => quote! { #reserved.build(#world) },
            None => quote! { mirui::__macro_support::WidgetBuilder::new(#world) },
        };
        tokens.extend(quote! {
            let #var = #builder
                #(#attrs)*
                #layout_call
                .id();
        });

        // Must precede the reactive-bind injection: an effect's first run writes
        // into the component, so seeding it after would clobber that value.
        let desc = widget_by_name(&cmd.name.to_string());
        let holds_text = desc.is_some_and(|desc| desc.default_paragraph().is_some());
        let has_label = desc.is_some_and(WidgetDescriptor::has_label);
        if cmd.kind == WidgetKind::Component {
            let name = &cmd.name;
            let comp_name = if desc.is_some() {
                quote!(::mirui::ui::widgets::#name)
            } else {
                quote!(#name)
            };
            if desc.is_some_and(WidgetDescriptor::is_content_widget) {
                // The construction steps typed code calls.
                let steps = quote!(::mirui::__macro_support::widget);
                let insert = if let Some(capacity) = &cmd.capacity {
                    let paragraph = match &cmd.text_paragraph_value {
                        Some(value) => quote!(::core::option::Option::Some(#value)),
                        None => quote!(::core::option::Option::None),
                    };
                    quote! {
                        #steps::insert_bounded_text(#world, #var, (#capacity) as u32, #paragraph)
                            .expect("Text capacity could not be reserved");
                    }
                } else {
                    match (&cmd.text_tuple_value, &cmd.text_paragraph_value) {
                        (Some(text_value), Some(paragraph_value)) => quote! {
                            #steps::TextValue::insert_text_paragraph(
                                #text_value, #world, #var, #paragraph_value,
                            );
                        },
                        (Some(text_value), None) => quote! {
                            #steps::TextValue::insert_text(#text_value, #world, #var);
                        },
                        (None, Some(paragraph_value)) => quote! {
                            #steps::insert_text_paragraph(
                                #world, #var, ::core::convert::Into::into(""), #paragraph_value,
                            );
                        },
                        (None, None) => quote! {
                            #steps::insert_text(#world, #var, ::core::convert::Into::into(""));
                        },
                    }
                };
                // The authored name still resolves to the widget's type.
                tokens.extend(quote! { let _ = ::core::marker::PhantomData::<#comp_name>; });
                tokens.extend(insert);
            } else if desc.is_some_and(WidgetDescriptor::is_text_editing_widget) {
                let setters = &cmd.component_fields;
                let capacity = cmd.capacity.as_ref().map(|capacity| quote! {
                    .with_capacity(#capacity).expect("TextEditing capacity could not be reserved")
                });
                let preedit_capacity = cmd.preedit_capacity.as_ref().map(|capacity| quote! {
                    .with_preedit_capacity(#capacity).expect("TextEditing preedit capacity could not be reserved")
                });
                let editing =
                    (cmd.capacity.is_some() || cmd.preedit_capacity.is_some()).then(|| {
                        quote! {
                            ::mirui::ui::view::insert_component(#world,#var,
                                ::mirui::ui::widgets::TextEditing::default()
                                    #capacity #preedit_capacity
                            );
                        }
                    });
                let pending = quote::format_ident!("{var}_inserted");
                inserted.push(pending.clone());
                tokens.extend(quote! {
                    let #pending = ::mirui::ui::view::insert_component(#world,#var, #comp_name::new() #(#setters)*);
                    #editing
                });
            } else if desc.is_some_and(WidgetDescriptor::is_page_widget) {
                // The insert step typed code calls, at the route type the
                // widget's bindings and events infer; authored fields are
                // written into the inserted component.
                let comp_fields = &cmd.component_fields;
                let field_bindings = &cmd.field_bindings;
                let kind = quote::format_ident!("{var}_kind");
                tokens.extend(quote! {
                    let (#kind, #(#field_bindings,)*) = {
                        #[allow(unused_mut, unused_variables)]
                        let mut __c = ::mirui::__macro_support::insert_page_widget::<#comp_name<_>>(
                            #world, #var,
                        );
                        #(#comp_fields)*
                        let __kind = ::mirui::__macro_support::component_type(&*__c);
                        (__kind, #(#field_bindings,)*)
                    };
                });
            } else if desc.is_some_and(WidgetDescriptor::uses_builder_init) {
                let setters = &cmd.component_fields;
                let kind = quote::format_ident!("{var}_kind");
                inserted.push(kind.clone());
                tokens.extend(quote! {
                    let #kind = {
                        let __c = #comp_name::build() #(#setters)* .into_component();
                        let __kind = ::mirui::__macro_support::component_type(&__c);
                        ::mirui::ui::view::insert_component(#world, #var, __c);
                        __kind
                    };
                });
            } else {
                let comp_fields = &cmd.component_fields;
                let field_bindings = &cmd.field_bindings;
                let kind = quote::format_ident!("{var}_kind");
                inserted.push(kind.clone());
                let initial = if let Some(arg) = &cmd.constructor {
                    quote!(#comp_name::new(#arg))
                } else if desc.and_then(WidgetDescriptor::required_input).is_some() {
                    quote!(::core::unreachable!())
                } else {
                    quote!(#comp_name::default())
                };
                tokens.extend(quote! {
                    let (#kind, #(#field_bindings,)*) = {
                        #[allow(unused_mut, clippy::field_reassign_with_default)]
                        let mut __c = #initial;
                        #(#comp_fields)*
                        let __kind = ::mirui::__macro_support::component_type(&__c);
                        ::mirui::ui::view::insert_component(#world,#var, __c);
                        (__kind, #(#field_bindings,)*)
                    };
                });
                if has_label {
                    let steps = quote!(::mirui::__macro_support::widget);
                    if let Some(capacity) = &cmd.capacity {
                        let paragraph = match &cmd.text_paragraph_value {
                            Some(value) => quote!(::core::option::Option::Some(#value)),
                            None => quote!(::core::option::Option::None),
                        };
                        tokens.extend(quote! {
                            #steps::insert_bounded_label(#world, #var, (#capacity) as u32, #paragraph)
                                .expect("Button capacity could not be reserved");
                        });
                    } else if let Some(text_value) = &cmd.text_tuple_value {
                        tokens.extend(match &cmd.text_paragraph_value {
                            Some(paragraph) => quote! {
                                #steps::TextValue::insert_text_paragraph(
                                    #text_value, #world, #var, #paragraph,
                                );
                            },
                            None => quote! {
                                #steps::TextValue::insert_label(#text_value, #world, #var);
                            },
                        });
                    } else if let Some(paragraph) = &cmd.text_paragraph_value {
                        // A reactive label fills this Text in on its first run.
                        tokens.extend(quote! {
                            #steps::insert_text_paragraph(
                                #world, #var, ::core::convert::Into::into(""), #paragraph,
                            );
                        });
                    }
                }
            }
        }

        if let Some(capacity) = &cmd.capacity
            && holds_text
            && !cmd
                .reactive_binds
                .iter()
                .any(|binding| binding.property == "TextContent")
        {
            let value = cmd
                .text_tuple_value
                .as_ref()
                .map(|value| quote! { #value })
                .unwrap_or_else(|| quote! { "" });
            let apply = syn::parse2::<syn::Expr>(value.clone())
                .ok()
                .and_then(|value| direct_format_args_call(&value, &quote! { #var }, capacity))
                .unwrap_or_else(|| {
                    quote! {
                        mirui::ui::property::apply_bounded_text::<{ #capacity }>(
                            #var,
                            ::core::format_args!("{}", #value),
                        );
                    }
                });
            tokens.extend(quote! {
                mirui::__macro_support::with_world_scope(#world, || {
                    #apply
                });
            });
        }

        let layout_fields = cmd
            .style_fields
            .iter()
            .map(|key| quote::format_ident!("{key}"));
        let explicit = quote! { (0u64 #(| ::mirui::ui::style::StyleField::#layout_fields.bit())*) };
        let rule = if let Some(d) = desc {
            let id = quote::format_ident!("{}", format!("{:?}", d.default_style));
            quote!(::mirui::__macro_support::DefaultStyle::#id)
        } else if cmd.kind != WidgetKind::Component {
            quote!(::mirui::__macro_support::DefaultStyle::Plain)
        } else {
            let kind_var = quote::format_ident!("{var}_kind");
            quote!(::mirui::__macro_support::component_rule(#kind_var))
        };
        let kind = &cmd.name;
        let widget = if holds_text {
            quote!(::mirui::ui::widgets::#kind)
        } else {
            quote!(())
        };
        let static_preset = cmd.preset.as_ref().filter(|preset| !preset.reactive);
        let preset_value =
            syn::Ident::new("__mirui_static_preset", proc_macro2::Span::mixed_site());
        let applied = if let Some(preset) = static_preset {
            let preset = &preset.value;
            tokens.extend(quote!(let #preset_value = #preset;));
            quote! {
                ::mirui::ui::style::apply_preset::<#widget, _>(#world, #var, #preset_value, #explicit)
            }
        } else {
            explicit.clone()
        };
        let fields = syn::Ident::new(
            "__mirui_authored_style_fields",
            proc_macro2::Span::mixed_site(),
        );
        if let Some(presence) = &cmd.presence {
            tokens.extend(quote! {
                ::mirui::__macro_support::install_ui_presence(#world, #var, &#presence);
            });
        }
        if let Some(transitions) = &cmd.transitions {
            tokens.extend(quote! {
                ::mirui::ui::style::install_ui_transitions(#world, #var, &#transitions);
            });
        }

        let has_responsive_class = cmd
            .layout_binds
            .iter()
            .any(|b| matches!(b.kind, LayoutBindKind::Class));
        let class_installation = if let Some(classes) = cmd.classes.as_ref() {
            if !classes.reactive {
                let names = &classes.value;
                Some(quote! {
                    ::mirui::ui::style::install_classes(#world, #var, #names, #fields);
                })
            } else {
                let run = syn::Ident::new("__mirui_class_binding", proc_macro2::Span::mixed_site());
                let once = syn::Ident::new("__mirui_class_once", proc_macro2::Span::mixed_site());
                let static_input = classes
                    .static_input
                    .as_ref()
                    .map_or_else(|| quote!(false), |prop| quote!(#prop.__mirui_is_static()));
                let read = reactive_read(&classes.value);
                tokens.extend(quote! {
                    let #once = #static_input;
                    let #run = ::mirui::ui::style::prepare_class_binding(#var, move || #read);
                });
                Some(quote! {
                    ::mirui::ui::style::install_classes(
                        #world, #var, ::mirui::ui::ClassList::default(), #fields,
                    );
                    #run(#world, #once);
                })
            }
        } else if has_responsive_class {
            Some(quote! {
                ::mirui::ui::style::install_classes(
                    #world, #var, ::mirui::ui::ClassList::default(), #fields,
                );
            })
        } else {
            None
        };

        let preset_binding = cmd
            .preset
            .as_ref()
            .filter(|preset| preset.reactive)
            .map(|preset| {
                let name =
                    syn::Ident::new("__mirui_style_binding", proc_macro2::Span::mixed_site());
                let once = syn::Ident::new("__mirui_style_once", proc_macro2::Span::mixed_site());
                let static_input = preset
                    .static_input
                    .as_ref()
                    .map_or_else(|| quote!(false), |prop| quote!(#prop.__mirui_is_static()));
                let read = reactive_read(&preset.value);
                tokens.extend(quote! {
                    let #once = #static_input;
                    let #name = ::mirui::ui::style::prepare_style_binding::<#widget, _>(
                        #var, #explicit, move || #read,
                    );
                });
                (name, once)
            });

        // Capture bindings before attachments may move their declared Models.
        let mut prepared_bindings = Vec::new();
        for (index, binding) in cmd.reactive_binds.iter().enumerate() {
            let prepared = syn::Ident::new(
                &format!("{var}_binding_{index}"),
                proc_macro2::Span::mixed_site(),
            );
            let property = &binding.property;
            let once = binding.static_input.as_ref().map(|input| {
                let flag = quote::format_ident!("{prepared}_once");
                tokens.extend(quote! { let #flag = #input.__mirui_is_static(); });
                flag
            });
            let role = binding_role(property);
            let expr = &binding.expr;
            let mounted = quote::format_ident!("{prepared}_mounted");
            let body = if property == "Page" || property == "PageTransition" {
                // The setters typed code calls, for the widget's route type.
                let kind = quote::format_ident!("{var}_kind");
                let setter = if property == "Page" {
                    quote!(set_page_of)
                } else {
                    quote!(set_transition_of)
                };
                quote! {
                    let __value = #expr;
                    ::mirui::__macro_support::#setter(
                        #kind, #var, ::core::convert::Into::into(__value),
                    );
                }
            } else if property == "TextContent"
                && holds_text
                && let Some(capacity) = &cmd.capacity
            {
                direct_format_args_call(&binding.format_expr, &quote! { #var }, capacity)
                    .unwrap_or_else(|| {
                        quote! {
                            mirui::ui::property::apply_bounded_text::<{ #capacity }>(
                                #var,
                                ::core::format_args!("{}", #expr),
                            );
                        }
                    })
            } else if property == "TextContent" {
                // The same text update typed code calls.
                // Formatted before the World is borrowed: a `Display` impl
                // may read it. A `match` keeps `format_args!` temporaries.
                let text = super::into_text_read(&binding.format_expr);
                quote! {
                    match #text {
                        __v => {
                            mirui::__macro_support::with_world(|__world| {
                                mirui::ui::property::apply_text_str(__world, #var, &__v);
                            });
                        }
                    }
                }
            } else {
                let value = quote! { ::core::convert::Into::into(__v) };
                let single = once
                    .as_ref()
                    .map_or_else(|| quote!(false), |flag| quote!(#flag));
                quote! {
                    let __v = #expr;
                    mirui::ui::property::apply_binding::<mirui::ui::property::prop::#property>(
                        #var, #value, &#mounted, #single,
                    );
                }
            };
            let mount_state = if property == "Page"
                || property == "PageTransition"
                || property == "TextContent"
            {
                quote!()
            } else {
                quote!(let #mounted = ::core::cell::Cell::new(false);)
            };
            tokens.extend(quote! {
                #mount_state
                let #prepared = mirui::__macro_support::prepare_widget_effect(#var, #role, move || {
                    #body
                });
            });
            prepared_bindings.push((prepared, once));
        }

        if !cmd.enchants.is_empty() {
            if cmd.kind == WidgetKind::Component {
                let host = quote::format_ident!("{var}_primary");
                let kind = quote::format_ident!("{var}_kind");
                let ty = &cmd.name;
                if desc.is_some_and(WidgetDescriptor::uses_direct_event_selector) {
                    tokens.extend(quote! {let _=[#host,::core::marker::PhantomData::<fn()->::mirui::ui::widgets::#ty>];});
                } else {
                    tokens.extend(quote! {let _=[#host,#kind];});
                }
            }
            tokens.extend(quote! {::mirui::__macro_support::claim_fields(#world,#var,#explicit);});
        }
        for (i, enchant) in cmd.enchants.iter().enumerate() {
            let pending = quote::format_ident!("{var}_attachment_{i}");
            tokens.extend(quote! {
                let #pending = ::mirui::ui::view::insert_component(#world,#var, #enchant);
            });
            let witness = quote::format_ident!("{var}_probe_{i}");
            tokens.extend(quote! {let _=[#witness,#pending];});
            inserted.push(pending);
        }
        tokens.extend(cmd.construction.iter().cloned());
        let inferred = cmd.inferred_border;
        tokens.extend(quote! {
            let #fields = #applied;
            ::mirui::__macro_support::initialize(#world, #var, #rule, #explicit, #fields & !#explicit,#inferred);
        });

        if let Some(id) = &cmd.id {
            tokens.extend(quote! {
                (#world).insert(#var, mirui::ui::NamedId::new(#id));
            });
        }
        tokens.extend(quote! {
            #({
                use ::mirui::__macro_support::CompleteComponent as _;
                #inserted.__mirui_complete(#world, #var);
            })*
            let __widget_parent = #parent_var;
            ::mirui::__macro_support::finish_widget_static(#world, __widget_parent, #var);
        });
        tokens.extend(class_installation);
        if let Some((name, once)) = preset_binding {
            tokens.extend(quote! { #name(#world, #once); });
        }

        for (property, value) in &cmd.property_values {
            tokens.extend(quote! {
                ::mirui::ui::property::apply_to_world::<::mirui::ui::property::prop::#property>(
                    #world,
                    #var,
                    ::core::convert::Into::into(#value),
                );
            });
        }

        for (prepared, once) in prepared_bindings {
            if let Some(once) = once {
                tokens.extend(quote! {
                    if #once { #prepared.install_once(#world); } else { #prepared.install(#world); }
                });
            } else {
                tokens.extend(quote! { #prepared.install(#world); });
            }
        }
        for install in &cmd.field_bindings {
            tokens.extend(quote! { #install(#world, #var); });
        }

        tokens.extend(quote! { ::mirui::__macro_support::finish_properties(#world, #var); });

        if !cmd.layout_binds.is_empty() {
            let mut dependencies = Vec::new();
            for binding in &cmd.layout_binds {
                for dependency in &binding.value.dependencies {
                    if !dependencies
                        .iter()
                        .any(|candidate: &crate::layout_reactive::Dependency| {
                            candidate.same_source(dependency)
                        })
                    {
                        dependencies.push(dependency.clone());
                    }
                }
            }
            if dependencies.len() > 4 {
                tokens.extend(
                    syn::Error::new(
                        cmd.layout_binds[0].span,
                        "layout-responsive properties on one widget use more than four distinct dependencies",
                    )
                    .to_compile_error(),
                );
            } else {
                let emitted_dependencies = dependencies.iter().map(|dependency| dependency.emit());
                let mut applies = Vec::new();
                for binding in &cmd.layout_binds {
                    let mut value = binding.value.clone();
                    let result = match &binding.kind {
                        LayoutBindKind::Prop(property) => value.emit_apply(property, &dependencies),
                        LayoutBindKind::Style => {
                            value.emit_apply_style(&widget, &explicit, &dependencies)
                        }
                        LayoutBindKind::Class => value.emit_apply_class(&dependencies),
                    };
                    match result {
                        Ok(apply) => applies.push(apply),
                        Err(error) => tokens.extend(error.to_compile_error()),
                    }
                }
                tokens.extend(quote! {
                    (#world).insert(
                        #var,
                        ::mirui::__macro_support::LayoutBinding::from_closure(
                            const { &[#(#emitted_dependencies),*] },
                            move |__layout_world, __layout_target, __layout_values| {
                                let mut __layout_changed = false;
                                #(#applies)*
                                __layout_changed
                            },
                        ),
                    );
                });
            }
        }

        if !on_handlers.is_empty() {
            tokens.extend(Self::emit_on_dispatch(
                &cmd.name.to_string(),
                &on_handlers,
                &cmd.var,
                world,
            ));
        }

        let var_ts = quote! { #var };
        tokens.extend(
            Self::emit_siblings(&cmd.children, world, &var_ts)
                .collect::<proc_macro2::TokenStream>(),
        );

        tokens
    }
}
