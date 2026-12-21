use super::*;
use quote::ToTokens;

#[test]
fn invocation_plan_keeps_order_and_scope_across_factory_emission() {
    fn assert_access(expression: &Expr, operation: &str, ty: Type) {
        let Expr::Call(call) = expression else {
            panic!("access metadata must be a constructor call");
        };
        assert!(call.args.is_empty());
        let Expr::Path(function) = &*call.func else {
            panic!("access metadata must call a static constructor");
        };
        assert!(function.path.leading_colon.is_some());
        let segments: Vec<_> = function
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        assert_eq!(
            segments,
            ["mirui", "__macro_support", "SystemAccess", operation]
        );
        let syn::PathArguments::AngleBracketed(arguments) =
            &function.path.segments.last().unwrap().arguments
        else {
            panic!("access metadata must declare its accessed type");
        };
        assert_eq!(arguments.args.len(), 1);
        let syn::GenericArgument::Type(actual) = &arguments.args[0] else {
            panic!("access metadata must declare a type argument");
        };
        assert_eq!(
            actual.to_token_stream().to_string(),
            ty.to_token_stream().to_string()
        );
    }

    let function: ItemFn = syn::parse_quote! {
        fn moved(
            clock: res!(self::Clock), left: model!(self::Counter),
            input: event!(self::DragMove), amount: u16,
            rows: query!(mut super::Position), node: entity!(),
            right: model!(super::Counter), commands: commands!(),
        ) {}
    };
    let parameters = function
        .sig
        .inputs
        .iter()
        .map(|input| {
            let FnArg::Typed(parameter) = input else {
                unreachable!();
            };
            let Pat::Ident(pattern) = &*parameter.pat else {
                unreachable!();
            };
            let name = pattern.ident.clone();
            match BindingSpec::parse_event_parameter(name.clone(), &parameter.ty).unwrap() {
                Some(binding) => EventParameter::Binding(Box::new(binding)),
                None => EventParameter::Value {
                    name,
                    ty: parameter.ty.clone(),
                },
            }
        })
        .collect();
    let plan = InvocationPlan::new(parameters).unwrap();
    let names: Vec<_> = plan
        .parameters
        .iter()
        .map(|parameter| parameter.name.to_string())
        .collect();
    assert_eq!(
        names,
        [
            "clock", "left", "input", "amount", "rows", "node", "right", "commands"
        ]
    );
    assert_eq!(
        plan.payload().unwrap().to_token_stream().to_string(),
        quote!(self::DragMove).to_string()
    );
    let fetches: Vec<_> = plan.fetches().collect();
    assert_eq!(fetches[0].0, "clock");
    assert_eq!(
        fetches[0].1.to_token_stream().to_string(),
        quote!(::mirui::__macro_support::Res<self::Clock>).to_string()
    );
    assert_access(
        &fetches[0].2[0],
        "read_resource",
        syn::parse_quote!(self::Clock),
    );
    assert_eq!(fetches[1].0, "rows");
    assert!(
        fetches[1]
            .1
            .to_token_stream()
            .to_string()
            .contains(&quote!(Write<super::Position>).to_string())
    );
    assert_access(
        &fetches[1].2[0],
        "write_component",
        syn::parse_quote!(super::Position),
    );
    assert!(plan.has_entity());
    assert!(plan.has_commands());

    let output: syn::File = syn::parse2(lower_callback(function, plan).unwrap()).unwrap();
    let syn::Item::Fn(helper) = &output.items[0] else {
        unreachable!();
    };
    let helper_parameters = helper.sig.inputs.to_token_stream().to_string();
    assert!(helper_parameters.contains(&quote!(ResourceRef<'_, self::Clock>).to_string()));
    assert!(helper_parameters.contains(&quote!(&self::DragMove).to_string()));
    assert!(helper_parameters.contains(&quote!(Write<super::Position>).to_string()));
    let syn::Item::Mod(factory_module) = &output.items[1] else {
        unreachable!();
    };
    let factory = factory_module
        .content
        .as_ref()
        .unwrap()
        .1
        .iter()
        .find_map(|item| match item {
            syn::Item::Fn(function) if function.sig.ident == "callback" => Some(function),
            _ => None,
        })
        .unwrap();
    let inputs: Vec<_> = factory
        .sig
        .inputs
        .iter()
        .map(|input| {
            let FnArg::Typed(parameter) = input else {
                unreachable!();
            };
            parameter.pat.to_token_stream().to_string()
        })
        .collect();
    assert_eq!(inputs, ["left", "amount", "right"]);
    let factory_body = factory.block.to_token_stream().to_string();
    assert!(factory_body.contains("deferred_event_callback"));
    assert!(factory_body.contains(&quote!(Res<super::Clock>).to_string()));
    assert!(factory_body.contains(&quote!(Write<super::super::Position>).to_string()));
    assert!(factory_body.contains("require_binding (& left)"));
    assert!(factory_body.contains("require_binding (& right)"));
}

#[test]
fn named_callback_lowers_shared_roles_and_installation_values() {
    let output = expand(
        TokenStream::new(),
        quote! {
            pub fn moved(
                game: model!(Game), amount: u16, input: event!(DragMove), node: entity!(),
                clock: res!(Clock), rows: query!(mut Position), commands: commands!(),
            ) -> bool {
                game.move_by(amount, input.dx);
                commands.remove::<Position>(node);
                true
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(output.contains("pub fn callback < __MiruiContext >"));
    assert!(output.contains(
        "game : < Game as :: mirui :: core :: model :: BindType > :: Shared , amount : u16"
    ));
    assert!(output.contains("Target = :: mirui :: ecs :: Entity"));
    assert!(output.contains("Res < Clock >"));
    assert!(output.contains("Write < Position >"));
    assert!(output.contains("write_component :: < Position >"));
    assert!(output.contains("deferred_event_callback"));
    assert!(output.contains("require_binding (& game)"));
    assert!(!output.contains("World"));
    assert!(!output.contains("event !"));
    assert!(!output.contains("query !"));
}

#[test]
fn named_callback_without_payload_keeps_binding_time_event_inference() {
    let output = expand(
        TokenStream::new(),
        quote!(
            fn tick(count: res!(mut Count)) {
                count.0 += 1;
            }
        ),
    )
    .unwrap()
    .to_string();
    assert!(output.contains("callback < __MiruiEvent , __MiruiContext >"));
    assert!(output.contains("pub fn callback < __MiruiEvent , __MiruiContext > ()"));
    assert!(output.contains("event_callback :: < __MiruiEvent"));
    assert!(!output.contains("deferred_event_callback"));
}

#[test]
fn named_callback_rejects_duplicate_capabilities_and_unsupported_signatures() {
    for item in [
        quote!(
            fn invalid(a: event!(Tap), b: event!(Tap)) {}
        ),
        quote!(
            fn invalid(a: entity!(), b: entity!()) {}
        ),
        quote!(
            fn invalid(a: commands!(), b: commands!()) {}
        ),
        quote!(
            fn invalid(a: paint!()) {}
        ),
        quote!(
            fn invalid(a: event!()) {}
        ),
        quote!(
            fn invalid(a: model!(optional Game)) {}
        ),
        quote!(
            async fn invalid() {}
        ),
        quote!(
            fn invalid<T>() {}
        ),
    ] {
        assert!(expand(TokenStream::new(), item).is_err());
    }
    assert!(
        expand(
            quote!(Tap),
            quote!(
                fn invalid() {}
            )
        )
        .is_err()
    );
}

#[test]
fn event_command_expressions_share_the_deferred_capability() {
    let body: syn::Block = syn::parse_quote!({
        commands!().insert(event.target, Marker(1));
        foreign::commands!();
    });
    let commands: Ident = syn::parse_quote!(__commands);
    let (lowered, deferred) = lower_body(&body, &commands, Vec::new()).unwrap();
    let lowered = lowered.into_token_stream().to_string();
    assert!(deferred);
    assert!(lowered.contains("& mut __commands"));
    assert!(lowered.contains("foreign :: commands ! ()"));
}

#[test]
fn event_expression_lowering_leaves_unrelated_macros_untouched() {
    let body: syn::Block = syn::parse_quote!({
        foreign::capability!(event.target);
    });
    let (lowered, deferred) =
        lower_body(&body, &syn::parse_quote!(__commands), Vec::new()).unwrap();
    assert!(!deferred);
    assert_eq!(quote!(#lowered).to_string(), quote!(#body).to_string());
}

#[test]
fn inline_role_closures_share_the_named_invocation_plan_without_child_scope_relocation() {
    let expression =
        syn::parse_quote!(|input: event!(super::Hit),
                           count: res!(mut Stats),
                           rows: query!(Entity, mut Position),
                           node: entity!(),
                           pending: commands!()| {
            pending.insert(node, Position(1));
            count.0 += input.value;
            game.increment();
            for (_, position) in rows {
                position.0 += 1;
            }
        });
    let output = lower_inline_callback(
        &expression,
        &syn::parse_quote!(__mirui_event_key),
        &syn::parse_quote!("inline"),
    )
    .unwrap()
    .to_string();
    assert!(output.contains("__bind_params_deferred"));
    assert!(output.contains("ResMut < Stats >"));
    assert!(output.contains("game . increment"));
    assert!(output.contains("& super :: Hit"));
    assert!(!output.contains("super :: super :: Hit"));
    assert!(!output.contains("World"));
    assert!(!output.contains("event !"));
    assert!(!output.contains("query !"));
    assert!(syn::parse2::<syn::Expr>(output.parse().unwrap()).is_ok());
}

#[test]
fn literal_payload_closures_keep_the_direct_expected_type_anchor() {
    let expression = syn::parse_quote!(|input| input.x > Fixed::ZERO);
    let output = lower_inline_callback(
        &expression,
        &syn::parse_quote!(__mirui_event_key),
        &syn::parse_quote!("plain"),
    )
    .unwrap()
    .to_string();
    assert!(output.contains("__bind_plain"));
    assert!(output.contains("move | input , cx |"));
    assert!(!output.contains("__bind_params"));
    let grouped = syn::parse_quote!((|input| input.x > Fixed::ZERO));
    let grouped = lower_inline_callback(
        &grouped,
        &syn::parse_quote!(__mirui_event_key),
        &syn::parse_quote!("grouped"),
    )
    .unwrap()
    .to_string();
    assert!(grouped.contains("__bind_plain"));
    for value in [
        syn::parse_quote!(handler::callback(game.clone())),
        syn::parse_quote!(fire),
    ] {
        assert_eq!(
            lower_inline_callback(
                &value,
                &syn::parse_quote!(__mirui_event_key),
                &syn::parse_quote!("value")
            )
            .unwrap()
            .to_string(),
            quote!(__mirui_event_key.__bind_callback("value", #value)).to_string()
        );
    }
}

#[test]
fn inline_roles_reject_partial_ordinary_and_guessed_model_parameter_lists() {
    for expression in [
        syn::parse_quote!(|input, state: res!(State)| {}),
        syn::parse_quote!(|value: u32, state: res!(State)| {}),
        syn::parse_quote!(|game: model!(Game)| {}),
        syn::parse_quote!(|first: event!(Hit), second: event!(Hit)| {}),
    ] {
        assert!(
            lower_inline_callback(
                &expression,
                &syn::parse_quote!(__mirui_event_key),
                &syn::parse_quote!("invalid")
            )
            .is_err()
        );
    }
}

#[test]
fn inline_roles_share_parameter_attributes_and_fetch_arity_validation() {
    let expression: syn::Expr = syn::parse_quote!(|#[allow(unused)] input: event!(Hit)| {});
    assert!(
        lower_inline_callback(
            &expression,
            &syn::parse_quote!(__mirui_event_key),
            &syn::parse_quote!("invalid")
        )
        .unwrap_err()
        .to_string()
        .contains("do not accept attributes")
    );
    let parameters: Vec<_> = (0..9)
        .map(|index| {
            let name = format_ident!("value_{index}");
            quote!(#name: res!(Clock))
        })
        .collect();
    let expression = syn::parse2(quote!(|#(#parameters),*| {})).unwrap();
    assert!(
        lower_inline_callback(
            &expression,
            &syn::parse_quote!(__mirui_event_key),
            &syn::parse_quote!("invalid")
        )
        .unwrap_err()
        .to_string()
        .contains("at most 8")
    );
}
