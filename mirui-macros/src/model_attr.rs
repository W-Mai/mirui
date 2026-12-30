use crate::function_attrs::cfg_attrs;
use miril::model_decl::{
    ModelMethodRole, ModelOptions, model_impl_target, parse_export_marker, parse_model_method,
    parse_model_options, parse_observe_marker, reject_model_impl_options,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::punctuated::Punctuated;
use syn::{Attribute, ImplItem, Item, Type, parse_quote};

mod methods;
mod owned;
mod persistence;

struct ObservedValue {
    name: syn::Ident,
    ty: Type,
    visibility: syn::Visibility,
    attrs: Vec<Attribute>,
    cfg_attrs: Vec<Attribute>,
}

struct EffectExtractor {
    name: syn::Ident,
    event: Type,
    array: Type,
    single: bool,
    cfg_attrs: Vec<Attribute>,
}

fn may_be_cfg_removed(attrs: &[Attribute]) -> bool {
    fn meta_removes_item(meta: &syn::Meta) -> bool {
        if meta.path().is_ident("cfg") {
            return true;
        }
        if !meta.path().is_ident("cfg_attr") {
            return false;
        }
        let syn::Meta::List(list) = meta else {
            return true;
        };
        list.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
            .map(|nested| nested.iter().skip(1).any(meta_removes_item))
            .unwrap_or(true)
    }

    attrs.iter().any(|attr| meta_removes_item(&attr.meta))
}

fn accessor_attrs(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs
        .iter()
        .filter(|attr| {
            attr.path().is_ident("cfg")
                || attr.path().is_ident("cfg_attr")
                || attr.path().is_ident("doc")
                || attr.path().is_ident("deprecated")
        })
        .cloned()
        .collect()
}

fn is_canonical_result(ty: &Type) -> bool {
    let ty = match ty {
        Type::Group(group) => return is_canonical_result(&group.elem),
        Type::Paren(paren) => return is_canonical_result(&paren.elem),
        other => other,
    };
    let Type::Path(path) = ty else {
        return false;
    };
    if path.qself.is_some() {
        return false;
    }
    let segments: Vec<_> = path.path.segments.iter().collect();
    let result = match segments.as_slice() {
        [result] if result.ident == "Result" => *result,
        [root, module, result]
            if (root.ident == "core" || root.ident == "std")
                && module.ident == "result"
                && result.ident == "Result" =>
        {
            *result
        }
        _ => return false,
    };
    let syn::PathArguments::AngleBracketed(arguments) = &result.arguments else {
        return false;
    };
    arguments.args.len() == 2
        && arguments
            .args
            .iter()
            .all(|argument| matches!(argument, syn::GenericArgument::Type(_)))
}

fn returns_canonical_result(output: &syn::ReturnType) -> bool {
    match output {
        syn::ReturnType::Default => false,
        syn::ReturnType::Type(_, ty) => is_canonical_result(ty),
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    match syn::parse2::<Item>(item)? {
        Item::Struct(item) => expand_struct(item, parse_model_options(attr)?),
        Item::Impl(item) => {
            reject_model_impl_options(&attr)?;
            expand_impl(item)
        }
        other => Err(syn::Error::new_spanned(
            other,
            "#[model] requires a struct or inherent impl",
        )),
    }
}

fn is_inspectable_scalar_type(ty: &Type) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    if tp.qself.is_some() {
        return false;
    }
    let Some(last) = tp.path.segments.last() else {
        return false;
    };
    if !matches!(last.arguments, syn::PathArguments::None) {
        return false;
    }
    matches!(
        last.ident.to_string().as_str(),
        "bool" | "i8" | "u8" | "i16" | "u16" | "i32" | "u32" | "Fixed" | "String" | "Color"
    )
}

fn expand_struct(mut item: syn::ItemStruct, options: ModelOptions) -> syn::Result<TokenStream> {
    let owned_fields = owned::lower_fields(&mut item)?;
    let persisted = persistence::take_fields(&mut item, options.persistence.is_some())?;
    let name = &item.ident;
    let handle = format_ident!("{}Handle", name);
    let owned_name = format_ident!("{}Owned", name);
    let snapshot = format_ident!("{}ObservedSnapshot", name);
    let visibility = &item.vis;
    let generics = &item.generics;
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let export_flag = options.export;
    let singleton_flag = options.singleton;
    let inspect_flag = options.inspect;
    let mut observed = Vec::new();
    let mut exported_fields: Vec<String> = Vec::new();
    let mut native_fields = Vec::new();
    let mut inspect_fields: Vec<(syn::Ident, String, Type)> = Vec::new();
    for field in &mut item.fields {
        let export_skipped = parse_export_marker(field)?;
        field.attrs.retain(|attr| !attr.path().is_ident("export"));
        let is_observed = parse_observe_marker(field)?;
        let observed_index = if is_observed {
            Some(observed.len())
        } else {
            None
        };
        if !export_skipped && let Some(ident) = &field.ident {
            exported_fields.push(ident.to_string());
            let has_cfg = field.attrs.iter().any(|attr| attr.path().is_ident("cfg"));
            if !has_cfg {
                if let Some(owned) = owned_fields.iter().find(|owned| &owned.name == ident) {
                    native_fields.push(crate::native_attr::NativeModelField::OwnedChild {
                        name: ident.to_string(),
                        child_ty: owned.ty.clone(),
                    });
                } else {
                    if inspect_flag && is_inspectable_scalar_type(&field.ty) {
                        inspect_fields.push((ident.clone(), ident.to_string(), field.ty.clone()));
                    }
                    native_fields.push(crate::native_attr::NativeModelField::Value {
                        name: ident.to_string(),
                        ty: field.ty.clone(),
                        observed_index,
                    });
                }
            }
        }
        if !is_observed {
            continue;
        }
        let field_name = field.ident.as_ref().expect("observed fields are named");
        field.attrs.retain(|attr| !attr.path().is_ident("observe"));
        observed.push(ObservedValue {
            name: field_name.clone(),
            ty: field.ty.clone(),
            visibility: field.vis.clone(),
            attrs: accessor_attrs(&field.attrs),
            cfg_attrs: cfg_attrs(&field.attrs),
        });
    }
    let observed_names: Vec<_> = observed.iter().map(|value| &value.name).collect();
    for (name, _) in &options.watches {
        let getter = format_ident!("{}_revision", name);
        if observed_names.contains(&&getter) {
            return Err(syn::Error::new_spanned(
                name,
                "watch revision getter conflicts with an observed field",
            ));
        }
    }
    let source_count = observed.len();
    let mut model_generics = generics.clone();
    model_generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(#name #type_generics: 'static));
    model_generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(#name #type_generics: ::mirui::core::model::ModelMethods));
    for ty in observed
        .iter()
        .filter(|value| !may_be_cfg_removed(&value.cfg_attrs))
        .map(|value| &value.ty)
    {
        model_generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(#ty: Clone + Eq + 'static));
    }
    let (_, _, model_where) = model_generics.split_for_impl();

    let mut snapshot_generics = generics.clone();
    for ty in observed
        .iter()
        .filter(|value| !may_be_cfg_removed(&value.cfg_attrs))
        .map(|value| &value.ty)
    {
        snapshot_generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(#ty: Clone + Eq + 'static));
    }
    let (_, _, snapshot_where) = snapshot_generics.split_for_impl();
    let snapshot_definition = if observed.is_empty() {
        quote!()
    } else {
        let fields = observed.iter().map(|value| {
            let name = &value.name;
            let ty = &value.ty;
            let attrs = &value.cfg_attrs;
            quote!(#(#attrs)* #name: #ty,)
        });
        quote! {
            #visibility struct #snapshot #snapshot_generics #snapshot_where {
                #(#fields)*
                __mirui_marker: ::core::marker::PhantomData<#name #type_generics>,
            }
        }
    };
    let snapshot_type = if observed.is_empty() {
        quote!(())
    } else {
        quote!(#snapshot #type_generics)
    };
    let snapshot_value = if observed.is_empty() {
        quote!()
    } else {
        let fields = observed.iter().map(|value| {
            let name = &value.name;
            let attrs = &value.cfg_attrs;
            quote!(#(#attrs)* #name: ::core::clone::Clone::clone(&self.#name),)
        });
        quote!(#snapshot {
            #(#fields)*
            __mirui_marker: ::core::marker::PhantomData,
        })
    };
    let comparisons = observed.iter().enumerate().map(|(index, value)| {
        let index = syn::Index::from(index);
        let name = &value.name;
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            if snapshot.#name != self.#name {
                changes[#index] = true;
                ::core::clone::Clone::clone_from(&mut snapshot.#name, &self.#name);
            }
        }
    });
    let publish = observed.iter().enumerate().map(|(index, value)| {
        let index = syn::Index::from(index);
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            if changes[#index] {
                sources[#index].notify();
            }
        }
    });
    let publish_body = if observed.is_empty() {
        quote!(let _ = (sources, changes);)
    } else {
        quote!(#(#publish)*)
    };
    let accessors = observed.iter().enumerate().map(|(index, value)| {
        let field = &value.name;
        let ty = &value.ty;
        let vis = &value.visibility;
        let attrs = &value.attrs;
        quote! {
            #(#attrs)*
            #vis fn #field(&self) -> #ty {
                ::mirui::core::model::ModelHandle::read_observed(self, #index, |data| ::core::clone::Clone::clone(&data.#field))
            }
        }
    });
    let owned_accessors = observed.iter().map(|value| {
        let field = &value.name;
        let ty = &value.ty;
        let vis = &value.visibility;
        let attrs = &value.attrs;
        quote! {
            #(#attrs)*
            #vis fn #field(&self) -> #ty {
                ::mirui::core::model::OwnedModel::read(self, |data| ::core::clone::Clone::clone(&data.#field))
            }
        }
    });
    let subscriptions = observed.iter().enumerate().map(|(index, value)| {
        let subscribe = format_ident!("__mirui_subscribe_{}", value.name);
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            #[doc(hidden)]
            pub fn #subscribe(
                &self,
                world: &::mirui::ecs::World,
                entity: ::mirui::ecs::Entity,
                invalidation: ::mirui::core::model::ModelInvalidation,
            ) -> ::mirui::core::model::ModelSubscription {
                ::mirui::core::model::ModelHandle::subscribe_observed(
                    self,
                    #index,
                    world,
                    entity,
                    invalidation,
                )
            }
        }
    });
    let change_type = options
        .change
        .as_ref()
        .map_or_else(|| quote!(()), |change| quote!(#change));
    let watch_count = options.watches.len();
    let watch_getters = options
        .watches
        .iter()
        .enumerate()
        .map(|(index, (name, _))| {
            let getter = format_ident!("{}_revision", name);
            quote! {
                #visibility fn #getter(&self) -> u64 {
                    ::mirui::core::model::ModelHandle::watch_revision(self, #index)
                }
            }
        });
    let watch_subscriptions = options
        .watches
        .iter()
        .enumerate()
        .map(|(index, (name, _))| {
            let subscribe = format_ident!("__mirui_subscribe_{}_revision", name);
            quote! {
                #[doc(hidden)]
                pub fn #subscribe(
                    &self,
                    world: &::mirui::ecs::World,
                    entity: ::mirui::ecs::Entity,
                    invalidation: ::mirui::core::model::ModelInvalidation,
                ) -> ::mirui::core::model::ModelSubscription {
                    ::mirui::core::model::ModelHandle::subscribe_watch(
                        self,
                        #index,
                        world,
                        entity,
                        invalidation,
                    )
                }
            }
        });
    let watch_publish = options
        .watches
        .iter()
        .enumerate()
        .map(|(index, (_, mask))| {
            quote! {
                if change.contains(#mask) {
                    pending[#index] = true;
                }
            }
        });
    let watch_publish_body = if options.watches.is_empty() {
        quote!(let _ = (pending, change);)
    } else {
        quote!(#(#watch_publish)*)
    };

    let owned_definition = owned::expand(&item, &owned_fields, &model_generics);
    let children_type = owned::children_type(&item, &owned_fields);
    let persistence_state = if options.persistence.is_some() {
        quote!(::mirui::__mirui_persistence!(state;);)
    } else {
        quote!(
            type Persistence = ();
        )
    };
    let persistence = options
        .persistence
        .as_ref()
        .map(|options| persistence::expand(&item, &model_generics, &persisted, options));

    let native = (export_flag && generics.params.is_empty()).then(|| {
        crate::native_attr::model_export(
            name,
            &handle,
            singleton_flag,
            options.namespace.as_deref(),
            &native_fields,
        )
    });
    let allow_dead_code = export_flag.then(|| quote!(#[allow(dead_code)]));
    if export_flag {
        item.attrs.push(syn::parse_quote!(#[allow(dead_code)]));
    }

    let inspect_impl = if inspect_flag {
        let type_name_str = name.to_string();
        let field_count = inspect_fields.len() as u16;
        let allow_writes = options.change.is_none();
        let info_arms = inspect_fields
            .iter()
            .enumerate()
            .map(|(i, (_, fname, fty))| {
                let idx = i as u16;
                quote! {
                    #idx => ::core::option::Option::Some(::mirui::core::model::InspectFieldInfo {
                        name: #fname,
                        kind: <#fty as ::mirui::core::model::inspect::InspectFieldValue>::KIND,
                        writable: #allow_writes,
                    }),
                }
            });
        let read_body = if inspect_fields.is_empty() {
            quote! {
                let _ = (idx, scratch);
                ::core::option::Option::None
            }
        } else {
            let read_arms = inspect_fields.iter().enumerate().map(|(i, (fident, _, _))| {
                let idx = i as u16;
                quote! {
                    #idx => ::core::option::Option::Some(
                        ::mirui::core::model::inspect::InspectFieldValue::read_inspect(&m.#fident, scratch)
                    ),
                }
            });
            quote! {
                if !::mirui::core::model::ModelHandle::ready(self, false) {
                    return ::core::option::Option::None;
                }
                ::mirui::core::model::ModelHandle::read(self, |m| match idx {
                    #(#read_arms)*
                    _ => ::core::option::Option::None,
                })
            }
        };
        let write_body = if inspect_fields.is_empty() {
            quote! {
                let _ = (idx, val);
                ::core::result::Result::Err(::mirui::core::model::InspectError::NotFound)
            }
        } else if !allow_writes {
            quote! {
                let _ = val;
                if idx < #field_count {
                    ::core::result::Result::Err(::mirui::core::model::InspectError::ReadOnly)
                } else {
                    ::core::result::Result::Err(::mirui::core::model::InspectError::NotFound)
                }
            }
        } else {
            let write_arms = inspect_fields.iter().enumerate().map(|(i, (fident, _, _))| {
                let idx = i as u16;
                quote! {
                    #idx => {
                        ::mirui::core::model::inspect::InspectFieldValue::write_inspect(&mut m.#fident, val)?;
                        ::core::result::Result::Ok(())
                    }
                }
            });
            quote! {
                if !::mirui::core::model::ModelHandle::ready(self, true) {
                    return ::core::result::Result::Err(::mirui::core::model::InspectError::Unavailable);
                }
                ::mirui::core::model::ModelHandle::try_update(self, |m| match idx {
                    #(#write_arms)*
                    _ => ::core::result::Result::Err(::mirui::core::model::InspectError::NotFound),
                })
                .map(|_| ())
            }
        };
        quote! {
            impl #impl_generics ::mirui::core::model::InspectModel for #handle #type_generics #model_where {
                fn type_name(&self) -> &'static str {
                    #type_name_str
                }

                fn field_count(&self) -> u16 {
                    #field_count
                }

                fn field_info(&self, idx: u16) -> ::core::option::Option<::mirui::core::model::InspectFieldInfo> {
                    match idx {
                        #(#info_arms)*
                        _ => ::core::option::Option::None,
                    }
                }

                fn read_field<'a>(
                    &self,
                    idx: u16,
                    scratch: &'a mut ::mirui::core::model::inspect::InspectString,
                ) -> ::core::option::Option<::mirui::core::model::InspectVal<'a>> {
                    #read_body
                }

                fn write_field(
                    &self,
                    idx: u16,
                    val: ::mirui::core::model::InspectVal<'_>,
                ) -> ::core::result::Result<(), ::mirui::core::model::InspectError> {
                    #write_body
                }
            }
        }
    } else {
        quote!()
    };

    Ok(quote! {
        #item

        #native

        #snapshot_definition

        #allow_dead_code
        #owned_definition

        #persistence

        #inspect_impl

        #allow_dead_code
        #visibility struct #handle #generics #where_clause {
            access: ::mirui::core::model::ModelRef<#name #type_generics>,
        }

        impl #impl_generics ::core::clone::Clone for #handle #type_generics #where_clause {
            fn clone(&self) -> Self {
                Self { access: self.access.clone() }
            }
        }

        impl #impl_generics ::mirui::core::model::Model for #name #type_generics #model_where {
            #persistence_state
            const IS_SINGLETON: bool = #singleton_flag;
            type Handle = #handle #type_generics;
            type Owned = #owned_name #type_generics;
            type Children = #children_type;
            type Snapshot = #snapshot_type;
            type ObservationChanges = [bool; #source_count];
            type Sources = [::mirui::core::reactive::ModelSource; #source_count];
            type Change = #change_type;
            type Watches = [::mirui::core::model::ModelWatch; #watch_count];
            type PendingWatches = [bool; #watch_count];

            fn handle(
                access: ::mirui::core::model::ModelRef<Self>,
            ) -> Self::Handle {
                #handle { access }
            }

            fn snapshot(&self) -> Self::Snapshot {
                #snapshot_value
            }

            fn compare_observed(&self, snapshot: &mut Self::Snapshot) -> Self::ObservationChanges {
                let mut changes = Self::unchanged_observed();
                let _ = (&snapshot, &mut changes);
                #(#comparisons)*
                changes
            }

            fn unchanged_observed() -> Self::ObservationChanges {
                [false; #source_count]
            }

            fn sources() -> Self::Sources {
                ::core::array::from_fn(|_| ::mirui::core::reactive::ModelSource::new())
            }

            fn publish(sources: &Self::Sources, changes: Self::ObservationChanges) {
                #publish_body
            }

            fn watches() -> Self::Watches {
                ::core::array::from_fn(|_| ::mirui::core::model::ModelWatch::new())
            }

            fn pending_watches() -> Self::PendingWatches {
                [false; #watch_count]
            }

            fn record_change(pending: &mut Self::PendingWatches, change: Self::Change) {
                #watch_publish_body
            }
        }

        impl #impl_generics ::mirui::core::model::ModelHandle for #handle #type_generics #model_where {
            type Data = #name #type_generics;

            fn access(&self) -> &::mirui::core::model::ModelRef<Self::Data> {
                &self.access
            }
        }

        #allow_dead_code
        impl #impl_generics #handle #type_generics #model_where {
            /// Register one borrowed effect consumer on this Model instance.
            pub fn on_effect<__MiruiEffect>(
                &self,
                handler: impl ::core::ops::Fn(&__MiruiEffect) + 'static,
            ) -> ::core::result::Result<(), ::mirui::core::model::EffectRegistrationError>
            where
                #name #type_generics: ::mirui::core::model::Produces<__MiruiEffect>,
            {
                ::mirui::core::model::ModelHandle::on_effect(self, handler)
            }
        }

        impl #impl_generics ::mirui::core::model::BindType for #name #type_generics #model_where {
            type Shared = #handle #type_generics;
        }

        impl #impl_generics ::mirui::core::model::BindType for #handle #type_generics #model_where {
            type Shared = Self;
        }

        impl #impl_generics ::mirui::core::model::SharedValue for #handle #type_generics #model_where {
            fn callback_ready(&self) -> bool {
                ::mirui::core::model::ModelHandle::callback_ready(self)
            }
            fn binding_owner(&self) -> ::mirui::core::model::BindingOwner {
                ::mirui::core::model::BindingOwner::registered(self)
            }
        }

        #allow_dead_code
        impl #impl_generics #handle #type_generics #model_where {
            #(#accessors)*
            #(#watch_getters)*
            #(#subscriptions)*
            #(#watch_subscriptions)*
        }

        #allow_dead_code
        impl #impl_generics #owned_name #type_generics #model_where {
            #(#owned_accessors)*
        }

        #allow_dead_code
        impl #impl_generics #name #type_generics #model_where {
            #[doc(hidden)]
            pub const __MIRUI_EXPORTED_MODEL: bool = #export_flag;
            #[doc(hidden)]
            pub const __MIRUI_EXPORTED_FIELDS: &'static [&'static str] = &[#(#exported_fields),*];
            #[doc(hidden)]
            pub const __MIRUI_SOURCE_FILE: &'static str = ::core::file!();
        }
    })
}

fn expand_impl(mut item: syn::ItemImpl) -> syn::Result<TokenStream> {
    let self_type = model_impl_target(&item)?.clone();
    let self_type = &self_type;
    let target = self_type.path.segments.last().expect("checked target path");
    let name = target.ident.clone();
    let handle = format_ident!("{}Handle", name);
    let mut handle_path = self_type.path.clone();
    handle_path.segments.last_mut().unwrap().ident = handle.clone();
    let mut owned_path = self_type.path.clone();
    owned_path.segments.last_mut().unwrap().ident = format_ident!("{}Owned", name);
    let snapshot = format_ident!("{}DerivedSnapshot", name);
    let generics = methods::lower_generics(&item.generics, self_type);
    let (_, _, impl_where) = generics.split_for_impl();
    let type_args = target.arguments.clone();
    let mut forwards = Vec::new();
    let mut owned_forwards = Vec::new();
    let mut observed = Vec::new();
    let mut effects = Vec::new();
    let mut native_methods = Vec::new();
    for member in &mut item.items {
        let ImplItem::Fn(method) = member else {
            continue;
        };
        let role = parse_model_method(method)?;
        let native_args = crate::native_attr::take_method_args(&mut method.attrs)?;
        // Associated functions are candidate framework model constructors.
        let associated = matches!(role, ModelMethodRole::Local) && method.sig.receiver().is_none();
        if associated
            || matches!(
                role,
                ModelMethodRole::Forwarded | ModelMethodRole::Observed { .. }
            )
        {
            native_methods.push((method.clone(), native_args));
        }
        method.attrs.retain(|attr| {
            !attr.path().is_ident("model")
                && !attr.path().is_ident("observe")
                && !attr.path().is_ident("effects")
                && !attr.path().is_ident("export")
        });
        if matches!(role, ModelMethodRole::Local) {
            continue;
        }
        let method_cfg_attrs = cfg_attrs(&method.attrs);
        if let ModelMethodRole::Observed { value } = &role {
            observed.push(ObservedValue {
                name: method.sig.ident.clone(),
                ty: methods::lower_type(value, self_type),
                visibility: method.vis.clone(),
                attrs: accessor_attrs(&method.attrs),
                cfg_attrs: method_cfg_attrs,
            });
            owned_forwards.push(methods::method(method, self_type, methods::Facade::Owned)?);
            continue;
        }
        if let ModelMethodRole::Effects { event, single } = role {
            let event = methods::lower_type(&event, self_type);
            if effects.iter().any(|existing: &EffectExtractor| {
                let existing_event = &existing.event;
                existing.cfg_attrs.len() == method_cfg_attrs.len()
                    && existing
                        .cfg_attrs
                        .iter()
                        .zip(&method_cfg_attrs)
                        .all(|(left, right)| {
                            quote!(#left).to_string() == quote!(#right).to_string()
                        })
                    && quote!(#event).to_string() == quote!(#existing_event).to_string()
            }) {
                return Err(syn::Error::new_spanned(event, "duplicate effect type"));
            }
            let syn::ReturnType::Type(_, array) = &method.sig.output else {
                unreachable!();
            };
            let array = if single {
                parse_quote!([::core::option::Option<#event>; 1])
            } else {
                methods::lower_type(array, self_type)
            };
            effects.push(EffectExtractor {
                name: method.sig.ident.clone(),
                event,
                array,
                single,
                cfg_attrs: method_cfg_attrs,
            });
            continue;
        }
        forwards.push(methods::method(
            method,
            self_type,
            methods::Facade::Registered,
        )?);
        owned_forwards.push(methods::method(method, self_type, methods::Facade::Owned)?);
    }
    let source_count = observed.len();
    let mut derived_generics = generics.clone();
    for ty in observed
        .iter()
        .filter(|value| !may_be_cfg_removed(&value.cfg_attrs))
        .map(|value| &value.ty)
    {
        derived_generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(#ty: Clone + Eq + 'static));
    }
    let (derived_impl_generics, _, derived_where) = derived_generics.split_for_impl();
    let snapshot_definition = if observed.is_empty() {
        quote!()
    } else {
        let fields = observed.iter().map(|value| {
            let name = &value.name;
            let ty = &value.ty;
            let attrs = &value.cfg_attrs;
            quote!(#(#attrs)* #name: #ty,)
        });
        quote! {
            pub struct #snapshot #derived_generics #derived_where {
                #(#fields)*
                __mirui_marker: ::core::marker::PhantomData<#self_type>,
            }
        }
    };
    let snapshot_type = if observed.is_empty() {
        quote!(())
    } else {
        quote!(#snapshot #type_args)
    };
    let snapshot_value = if observed.is_empty() {
        quote!()
    } else {
        let fields = observed.iter().map(|value| {
            let name = &value.name;
            let attrs = &value.cfg_attrs;
            quote!(#(#attrs)* #name: self.#name(),)
        });
        quote!(#snapshot {
            #(#fields)*
            __mirui_marker: ::core::marker::PhantomData,
        })
    };
    let comparisons = observed.iter().enumerate().map(|(index, value)| {
        let index = syn::Index::from(index);
        let name = &value.name;
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            { changes[#index] = before.#name != self.#name(); }
        }
    });
    let publish = observed.iter().enumerate().map(|(index, value)| {
        let index = syn::Index::from(index);
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            if changes[#index] {
                sources[#index].notify();
            }
        }
    });
    let publish_body = if observed.is_empty() {
        quote!(let _ = (sources, changes);)
    } else {
        quote!(#(#publish)*)
    };
    let accessors = observed.iter().enumerate().map(|(index, value)| {
        let method = &value.name;
        let ty = &value.ty;
        let vis = &value.visibility;
        let attrs = &value.attrs;
        quote! {
            #(#attrs)*
            #vis fn #method(&self) -> #ty {
                ::mirui::core::model::ModelHandle::read_derived(self, #index, |data| data.#method())
            }
        }
    });
    let subscriptions = observed.iter().enumerate().map(|(index, value)| {
        let subscribe = format_ident!("__mirui_subscribe_{}", value.name);
        let attrs = &value.cfg_attrs;
        quote! {
            #(#attrs)*
            #[doc(hidden)]
            pub fn #subscribe(
                &self,
                world: &::mirui::ecs::World,
                entity: ::mirui::ecs::Entity,
                invalidation: ::mirui::core::model::ModelInvalidation,
            ) -> ::mirui::core::model::ModelSubscription {
                ::mirui::core::model::ModelHandle::subscribe_derived(
                    self,
                    #index,
                    world,
                    entity,
                    invalidation,
                )
            }
        }
    });
    let event_batch = format_ident!("{}EffectBatch", name);
    let route_store = format_ident!("{}EffectRoutes", name);
    let item_route_store = format_ident!("{}ItemEffectRoutes", name);
    let effect_storage = if effects.is_empty() {
        quote!()
    } else {
        let event_fields = effects.iter().map(|effect| {
            let name = &effect.name;
            let array = &effect.array;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* #name: #array,)
        });
        let route_fields = effects.iter().map(|effect| {
            let name = &effect.name;
            let event = &effect.event;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* #name: ::mirui::core::model::EffectRoute<#event>,)
        });
        let item_route_fields = effects.iter().map(|effect| {
            let name = &effect.name;
            let event = &effect.event;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* #name: ::mirui::core::model::EffectRoute<::mirui::core::model::ModelItemEffect<#event>>,)
        });
        quote! {
            pub struct #event_batch #generics #impl_where {
                #(#event_fields)*
                __mirui_marker: ::core::marker::PhantomData<#self_type>,
            }

            pub struct #route_store #generics #impl_where {
                #(#route_fields)*
                __mirui_marker: ::core::marker::PhantomData<#self_type>,
            }

            pub struct #item_route_store #generics #impl_where {
                #(#item_route_fields)*
                __mirui_marker: ::core::marker::PhantomData<#self_type>,
            }
        }
    };
    let (
        events_type,
        routes_type,
        item_routes_type,
        take_body,
        routes_body,
        item_routes_body,
        deliver_body,
    ) = if effects.is_empty() {
        (
            quote!(()),
            quote!(()),
            quote!(()),
            quote!(),
            quote!(),
            quote!(),
            quote!(let _ = (routes, events, item);),
        )
    } else {
        let dispatches = effects.iter().map(|effect| {
            let name = &effect.name;
            let attrs = &effect.cfg_attrs;
            quote! {
                #(#attrs)*
                for event in events.#name.into_iter().flatten() {
                    if let ::core::option::Option::Some((id, item_routes)) = item {
                        let effect = ::mirui::core::model::ModelItemEffect { id, event };
                        routes.#name.deliver(&effect.event);
                        item_routes.#name.deliver(&effect);
                    } else {
                        routes.#name.deliver(&event);
                    }
                }
            }
        });
        let take_fields = effects.iter().map(|effect| {
            let name = &effect.name;
            let attrs = &effect.cfg_attrs;
            let value = if effect.single {
                quote!([self.#name()])
            } else {
                quote!(self.#name())
            };
            quote!(#(#attrs)* #name: #value,)
        });
        let route_values = effects.iter().map(|effect| {
            let name = &effect.name;
            let event = &effect.event;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* #name: ::mirui::core::model::EffectRoute::<#event>::new(),)
        });
        let item_route_values = effects.iter().map(|effect| {
            let name = &effect.name;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* #name: ::mirui::core::model::EffectRoute::new(),)
        });
        (
            quote!(#event_batch #type_args),
            quote!(#route_store #type_args),
            quote!(#item_route_store #type_args),
            quote!(#event_batch {
                #(#take_fields)*
                __mirui_marker: ::core::marker::PhantomData,
            }),
            quote!(#route_store {
                #(#route_values)*
                __mirui_marker: ::core::marker::PhantomData,
            }),
            quote!(#item_route_store {
                #(#item_route_values)*
                __mirui_marker: ::core::marker::PhantomData,
            }),
            quote!(#(#dispatches)*),
        )
    };
    let retire_routes: Vec<_> = effects
        .iter()
        .map(|effect| {
            let name = &effect.name;
            let attrs = &effect.cfg_attrs;
            quote!(#(#attrs)* routes.#name.retire();)
        })
        .collect();
    let effect_traits = effects.iter().map(|effect| {
        let event = &effect.event;
        let name = &effect.name;
        let attrs = &effect.cfg_attrs;
        quote! {
            #(#attrs)*
            impl #derived_impl_generics ::mirui::core::model::Produces<#event>
                for #self_type #derived_where
            {
                fn route(metadata: &::mirui::core::model::ModelMetadata<Self>) -> &::mirui::core::model::EffectRoute<#event> {
                    &metadata.routes().#name
                }
            }

            #(#attrs)*
            impl #derived_impl_generics ::mirui::core::model::ItemEffectSource<#event>
                for #self_type #derived_where
            {
                fn item_route(routes: &Self::ItemRoutes) -> &::mirui::core::model::EffectRoute<::mirui::core::model::ModelItemEffect<#event>> {
                    &routes.#name
                }
            }
        }
    });
    let native = (target.arguments.is_empty() && item.generics.params.is_empty()).then(|| {
        let raw = syn::Type::Path(self_type.clone());
        let handle_ty: syn::Type = syn::Type::Path(syn::TypePath {
            qself: None,
            path: handle_path.clone(),
        });
        crate::native_attr::model_methods(&name, &raw, &handle_ty, &native_methods)
    });
    Ok(quote! {
        #item
        #native

        #snapshot_definition
        #effect_storage

        impl #derived_impl_generics ::mirui::core::model::ModelMethods for #self_type #derived_where {
            type DerivedSnapshot = #snapshot_type;
            type DerivedChanges = [bool; #source_count];
            type DerivedSources = [::mirui::core::reactive::ModelSource; #source_count];
            type Events = #events_type;
            type Routes = #routes_type;
            type ItemRoutes = #item_routes_type;

            fn derived_snapshot(&self) -> Self::DerivedSnapshot {
                #snapshot_value
            }

            fn compare_derived(&self, before: &Self::DerivedSnapshot) -> Self::DerivedChanges {
                let mut changes = Self::unchanged_derived();
                let _ = (&before, &mut changes);
                #(#comparisons)*
                changes
            }

            fn unchanged_derived() -> Self::DerivedChanges {
                [false; #source_count]
            }

            fn derived_sources() -> Self::DerivedSources {
                ::core::array::from_fn::<_, #source_count, _>(|_| ::mirui::core::reactive::ModelSource::new())
            }

            fn publish_derived(
                sources: &Self::DerivedSources,
                changes: Self::DerivedChanges,
            ) {
                #publish_body
            }

            fn take_events(&mut self) -> Self::Events {
                #take_body
            }

            fn routes() -> Self::Routes {
                #routes_body
            }

            fn retire_routes(routes: &Self::Routes) {
                let _ = routes;
                #(#retire_routes)*
            }

            fn item_routes() -> Self::ItemRoutes {
                #item_routes_body
            }

            fn retire_item_routes(routes: &Self::ItemRoutes) {
                let _ = routes;
                #(#retire_routes)*
            }

            fn deliver_events(
                routes: &Self::Routes,
                events: Self::Events,
                item: ::core::option::Option<(::mirui::core::model::ModelItemId, &Self::ItemRoutes)>,
            ) {
                #deliver_body
            }
        }

        #(#effect_traits)*

        impl #derived_impl_generics #handle_path #derived_where {
            #(#forwards)*
            #(#accessors)*
            #(#subscriptions)*
        }

        impl #derived_impl_generics #owned_path #derived_where {
            #(#owned_forwards)*
        }
    })
}

#[cfg(test)]
#[path = "../tests/unit/model_attr/tests.rs"]
mod tests;
