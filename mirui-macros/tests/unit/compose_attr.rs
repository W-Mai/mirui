use super::expand;
use quote::quote;

fn contains_compile_error(tokens: &proc_macro2::TokenStream) -> bool {
    tokens.to_string().contains("compile_error")
}

fn execution_body(factory: &syn::ItemFn) -> &syn::ExprClosure {
    let syn::Stmt::Expr(syn::Expr::Closure(factory), _) = &factory.block.stmts[0] else {
        panic!("the factory must return a closure");
    };
    let syn::Expr::Call(call) = &*factory.body else {
        panic!("the factory must invoke its execution closure");
    };
    let syn::Expr::Paren(function) = &*call.func else {
        panic!("the execution closure must be parenthesized");
    };
    let syn::Expr::Closure(body) = &*function.expr else {
        panic!("the execution body must retain its lexical scope");
    };
    body
}

fn execution_block(factory: &syn::ItemFn) -> &syn::Block {
    let syn::Expr::Block(body) = &*execution_body(factory).body else {
        panic!("the execution body must be a block");
    };
    &body.block
}

#[test]
fn returns_a_stack_factory_with_execution_local_parameters() {
    let output = expand(
        quote! {},
        quote! {
            fn build<T, const N: usize>(
                _unused: T,
                (left, right): (u8, u8),
                mut total: u8,
                ref label: String,
                entered: &Cell<bool>,
            ) -> [u8; N] {
                entered.set(true);
                total += left + right;
                let _ = label;
                [total; N]
            }
        },
    );
    let factory: syn::ItemFn = syn::parse2(output).unwrap();
    assert_eq!(factory.sig.inputs.len(), 5);
    let body = execution_body(&factory);
    assert_eq!(body.inputs.len(), 6);
    let body = quote!(#body).to_string();
    assert!(body.contains("_unused : T"));
    assert!(body.contains("(left , right) : (u8 , u8)"));
    assert!(body.contains("mut total : u8"));
    assert!(body.contains("ref label : String"));
    assert_eq!(factory.sig.generics.params.len(), 2);
    let factory = quote!(#factory).to_string();
    assert!(factory.contains("impl :: core :: ops :: FnOnce"));
    assert!(factory.contains("move | cx |"));
    for index in 0..5 {
        assert_eq!(
            factory
                .matches(&format!("__mirui_compose_arg_{index}"))
                .count(),
            2,
        );
    }
}

#[test]
fn injects_cx_on_simple_function() {
    let output = expand(quote! {}, quote! { fn build() {} });
    let rendered = output.to_string();
    assert!(rendered.contains("cx") && rendered.contains("UiScope"));
    assert!(!contains_compile_error(&output));
}

#[test]
fn lowers_all_resource_operations_into_same_scope_receivers() {
    let output = expand(
        quote! {},
        quote! {
            fn build<T: 'static>(value: T) {
                let required = res!(T).with(|resource| resource.inspect());
                let optional = res!(optional T).with(|resource| resource.is_some());
                res!(mut T).with(|resource| resource.update());
                res!().insert(value);
                let removed = res!().remove::<T>();
            }
        },
    );
    let function: syn::ItemFn = syn::parse2(output).unwrap();
    let body = execution_block(&function);
    assert_eq!(
        quote!(#body).to_string(),
        quote!({
            let required = cx.__res_read::<T>().with(|resource| resource.inspect());
            let optional = cx.__res_optional::<T>().with(|resource| resource.is_some());
            cx.__res_write::<T>().with(|resource| resource.update());
            cx.__resources().insert(value);
            let removed = cx.__resources().remove::<T>();
        })
        .to_string(),
    );
    assert_eq!(function.sig.generics.params.len(), 1);
    assert_eq!(function.sig.inputs.len(), 1);
    assert_eq!(execution_body(&function).inputs.len(), 2);
}

#[test]
fn resource_operations_lower_through_blocks_and_synchronous_closures() {
    let output = expand(
        quote! {},
        quote! {
            fn build() {
                for value in values {
                    if value.ready() {
                        (res!()).insert(value);
                    }
                }
                let mut install = || res!().insert(Resource::new());
                install();
                let count = match present {
                    true => res!(optional Resource).with(|resource| resource.is_some()),
                    false => false,
                };
            }
        },
    );
    let rendered = output.to_string();
    assert_eq!(rendered.matches("cx . __resources ()").count(), 2);
    assert!(rendered.contains("(cx . __resources ()) . insert (value)"));
    assert!(rendered.contains("cx . __resources () . insert (Resource :: new ())"));
    assert!(rendered.contains("cx . __res_optional :: < Resource > () . with"));
    assert!(!rendered.contains("res !"));
    assert!(!contains_compile_error(&output));
}

#[test]
fn resource_lowering_leaves_nested_items_and_macro_tokens_to_their_contexts() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game)) {
                fn independent() {
                    res!().insert(Resource);
                }
                #[compose]
                fn child() {
                    res!(Resource).with(inspect);
                }
                let now = res!(Clock).with(now);
                ui! {
                    Button () on Tap(|resource: res!(mut Resource)| {
                        commands!().insert_resource(Resource);
                    })
                };
                foreign! { res!().insert(Resource) };
                ui!(child(game));
            }
        },
    );
    let function: syn::ItemFn = syn::parse2(output).unwrap();
    let first = &execution_block(&function).stmts[0];
    assert_eq!(
        quote!(#first).to_string(),
        quote!(cx.assert_binding(&game);).to_string()
    );
    let rendered = quote!(#function).to_string();
    assert_eq!(rendered.matches("cx . __res_read").count(), 1);
    assert!(!rendered.contains("cx . __resources"));
    assert!(rendered.contains("res ! () . insert (Resource)"));
    assert!(rendered.contains("res ! (Resource) . with (inspect)"));
    assert!(rendered.contains("resource : res ! (mut Resource)"));
    assert!(rendered.contains("commands ! () . insert_resource (Resource)"));
    assert_eq!(rendered.matches("__mirui_bind").count(), 1);
    assert_eq!(rendered.matches("SharedValue :: share").count(), 1);
}

#[test]
fn compose_resource_expressions_reject_unsupported_access_without_extending_parameters() {
    for role in [
        quote!(res!(optional mut Resource)),
        quote!(res!(mut optional Resource)),
        quote!(res!(Resource, Other)),
        quote!(res![Resource]),
    ] {
        let output = expand(quote! {}, quote!(fn build() { #role.with(inspect); }));
        assert!(contains_compile_error(&output));
    }
    let parameter = expand(
        quote! {},
        quote!(
            fn build(resource: res!(Resource)) {}
        ),
    );
    assert!(contains_compile_error(&parameter));
    assert!(parameter.to_string().contains("not available"));
}

#[test]
fn lowers_required_and_optional_model_roles_only() {
    let output = expand(
        quote! {},
        quote! {
            fn build(
                game: model!(Game),
                selection: model!(optional Selection),
                title: &str,
            ) {
                let _ = (game, selection, title);
            }
        },
    );
    let rendered = output.to_string();
    assert!(rendered.contains("Game as :: mirui :: core :: model :: BindType"));
    assert!(rendered.contains(
        ":: core :: option :: Option < < Selection as :: mirui :: core :: model :: BindType"
    ));
    assert!(rendered.contains("title : & str"));
    assert!(!contains_compile_error(&output));
}

#[test]
fn validates_every_model_role_before_the_authored_body() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game), other: model!(optional Other), plain: u8) {
                body(game, other, plain);
            }
        },
    );
    let function: syn::ItemFn = syn::parse2(output).unwrap();
    let block = execution_block(&function);
    assert_eq!(block.stmts.len(), 3);
    let checks = &block.stmts[..2];
    assert_eq!(
        quote!(#(#checks)*).to_string(),
        quote!(cx.assert_binding(&game); cx.assert_binding(&other);).to_string(),
    );
    let body = &block.stmts[2];
    assert_eq!(
        quote!(#body).to_string(),
        quote!(body(game, other, plain);).to_string()
    );
}

#[test]
fn marks_ui_trees_and_shares_direct_calls() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game)) {
                ui! {
                    Row () {
                        child (game)
                        child (game)
                    }
                };
                ui!(child(game));
            }
        },
    );
    let rendered = output.to_string();
    assert_eq!(rendered.matches("__mirui_bind").count(), 1);
    assert_eq!(rendered.matches("SharedValue :: share").count(), 1);
    assert!(
        rendered
            .contains("ui ! (child (:: mirui :: core :: model :: SharedValue :: share (& game)))")
    );
}

#[test]
fn only_bare_model_arguments_are_shared_in_direct_calls() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game), plain: String) {
                ui!(child(game, plain, game.clone(), &game));
            }
        },
    );
    let rendered = output.to_string();
    assert_eq!(rendered.matches("SharedValue :: share").count(), 1);
    assert!(rendered.contains("plain , game . clone () , & game"));
}

#[test]
fn niche_declarations_remain_niche_declarations() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game)) {
                ui!(compose Card { @@body });
            }
        },
    );
    let rendered = output.to_string();
    assert!(rendered.contains("__mirui_bind (game) ; compose Card"));
    assert!(!rendered.contains("SharedValue :: share"));
}

#[test]
fn recognizes_only_supported_qualified_ui_paths() {
    let output = expand(
        quote! {},
        quote! {
            fn build(game: model!(Game)) {
                ui! {
                    Button () on Tap { game.advance(); }
                };
                mirui::ui! {
                    Button () on Tap { game.advance(); }
                };
                crate::ui!(child(game));
                ::mirui::ui! {
                    Button () on Tap { game.advance(); }
                };
                other::ui! {
                    Button () on Tap { game.advance(); }
                };
            }
        },
    );
    let rendered = output.to_string();
    assert_eq!(rendered.matches("__mirui_bind").count(), 3);
    assert_eq!(rendered.matches("SharedValue :: share").count(), 1);
    assert!(rendered.contains("other :: ui ! { Button () on Tap"));
}

#[test]
fn rejects_unknown_attribute_arguments_and_accepts_export() {
    let output = expand(quote! { unexpected }, quote! { fn build() {} });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("only accepts `export`"));

    let ok = expand(quote! { export }, quote! { fn build() {} });
    assert!(!contains_compile_error(&ok));
    assert!(ok.to_string().contains("allow (dead_code)"));

    let plain = expand(quote! {}, quote! { fn build() {} });
    assert!(!contains_compile_error(&plain));
    assert!(!plain.to_string().contains("allow (dead_code)"));
}

#[test]
fn rejects_roles_not_available_to_compose() {
    let output = expand(quote! {}, quote! { fn build(time: res!(Time)) {} });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("not available"));
}

#[test]
fn rejects_model_field_projections() {
    let output = expand(
        quote! {},
        quote! { fn build(game: model!(component.game)) {} },
    );
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("registered instances"));
}

#[test]
fn rejects_non_plain_model_parameter_patterns() {
    let output = expand(quote! {}, quote! { fn build((game,): model!(Game)) {} });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("plain identifier"));
}

#[test]
fn rejects_async_functions() {
    let output = expand(quote! {}, quote! { async fn build() {} });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("async"));
}

#[test]
fn preserves_generic_functions() {
    let output = expand(
        quote! {},
        quote! { fn build<T: Copy>(value: T) -> T { value } },
    );
    let rendered = output.to_string();
    assert!(rendered.contains("fn build < T : Copy >"));
    assert!(rendered.contains("value : T"));
    assert!(!contains_compile_error(&output));
}

#[test]
fn rejects_non_functions() {
    let output = expand(quote! {}, quote! { struct Card; });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("functions only"));
}

#[test]
fn rejects_existing_cx_parameter() {
    let output = expand(quote! {}, quote! { fn build(cx: i32) {} });
    assert!(contains_compile_error(&output));
    assert!(output.to_string().contains("cx"));
}
