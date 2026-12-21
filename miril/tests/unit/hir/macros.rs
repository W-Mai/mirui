use super::*;

fn table(src: &str) -> MacroTable {
    let file = syn::parse_file(src).expect("parse");
    let mut table = MacroTable::default();
    for item in file.items {
        if let syn::Item::Macro(m) = item
            && m.mac.path.is_ident("macro_rules")
        {
            let name = m.ident.expect("ident").to_string();
            let def = MacroDef::parse(name, &m.mac.tokens).expect("macro def");
            table.insert(def);
        }
    }
    table
}

#[test]
fn expands_expr_and_precedence() {
    let t = table(
        r#"
        macro_rules! double {
            ($x:expr) => { $x * 2 };
        }
        "#,
    );
    let tokens = t.expand("double", &quote::quote!(1 + 2)).expect("expand");
    let expr: syn::Expr = syn::parse2(tokens).expect("expr");
    // The LHS of `*` must be a grouped `1 + 2`, not `1 + (2 * 2)`.
    let syn::Expr::Binary(bin) = expr else {
        panic!("expected binary expr");
    };
    assert!(matches!(bin.op, syn::BinOp::Mul(_)));
    assert!(matches!(*bin.left, syn::Expr::Group(_)));
}

#[test]
fn expands_items_with_repetitions_and_multiple_arms() {
    let t = table(
        r#"
        macro_rules! make_consts {
            () => {};
            ($($name:ident = $val:expr),+ $(,)?) => {
                $(pub const $name: i32 = $val;)+
            };
        }
        "#,
    );
    let empty = t
        .expand_items("make_consts", &quote::quote!())
        .expect("empty");
    assert!(empty.is_empty());

    let items = t
        .expand_items("make_consts", &quote::quote!(A = 1, B = 2 + 3,))
        .expect("items");
    assert_eq!(items.len(), 2);
    assert!(matches!(&items[0], syn::Item::Const(c) if c.ident == "A"));
    assert!(matches!(&items[1], syn::Item::Const(c) if c.ident == "B"));
}

#[test]
fn preserves_unbound_dollar_in_ui_macro() {
    let t = table(
        r#"
        macro_rules! badge {
            ($name:ident, $label:expr) => {
                #[compose(export)]
                pub fn $name(s: model!(State)) {
                    ui! {
                        Column () {
                            Text ($label)
                            Text ($ s.value)
                        }
                    }
                }
            };
        }
        "#,
    );
    let items = t
        .expand_items("badge", &quote::quote!(hero, "hello"))
        .expect("expand");
    assert_eq!(items.len(), 1);
    let rendered = quote::quote!(#(#items)*).to_string();
    assert!(rendered.contains("$ s . value"), "{rendered}");
    assert!(rendered.contains("\"hello\""), "{rendered}");
}

#[test]
fn rejects_zero_progress_vis_and_optional_repetitions() {
    let t = table(
        r#"
        macro_rules! loop_vis {
            ($($v:vis)*) => {};
        }
        macro_rules! opt_rep {
            ($( $($x:ident)? )*) => {};
        }
        "#,
    );
    let err_vis = t
        .expand("loop_vis", &quote::quote!())
        .expect_err("zero-progress vis* must fail cleanly");
    assert!(
        err_vis.contains("zero-progress"),
        "expected zero-progress error, got: {err_vis}"
    );

    let err_vis_pub = t
        .expand("loop_vis", &quote::quote!(pub))
        .expect_err("zero-progress vis* after pub must fail cleanly");
    assert!(
        err_vis_pub.contains("zero-progress"),
        "expected zero-progress error, got: {err_vis_pub}"
    );

    let err_opt = t
        .expand("opt_rep", &quote::quote!())
        .expect_err("zero-progress optional-in-rep must fail cleanly");
    assert!(
        err_opt.contains("zero-progress"),
        "expected zero-progress error, got: {err_opt}"
    );

    let err_opt_nonempty = t
        .expand("opt_rep", &quote::quote!(a b))
        .expect_err("zero-progress optional-in-rep at EOF must fail cleanly");
    assert!(
        err_opt_nonempty.contains("zero-progress"),
        "expected zero-progress error, got: {err_opt_nonempty}"
    );
}

#[test]
fn enforces_shared_step_and_token_budgets() {
    let t = table(
        r#"
        macro_rules! dup {
            ($($x:tt)*) => { $($x)* $($x)* };
        }
        "#,
    );
    let mut budget = MacroBudget {
        max_depth: 16,
        max_steps: 64,
        max_emitted_tokens: 20,
        steps: 0,
        emitted_tokens: 0,
    };
    let mut tokens = quote::quote!(a b c);
    let mut hit = None;
    for _ in 0..10 {
        match t.expand_with_budget("dup", &tokens, &mut budget) {
            Ok(next) => tokens = next,
            Err(err) => {
                hit = Some(err);
                break;
            }
        }
    }
    let err = hit.expect("shared token budget must stop exponential blowup");
    assert!(
        err.contains("token budget"),
        "expected token budget error, got: {err}"
    );
}
