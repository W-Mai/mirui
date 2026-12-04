//! Finds `ui!` backends deciding what a widget or attribute means from its name.
//! `miril::resolve` owns those rules; the backends translate its entries.
//!
//! The check is syntactic. It sees a widget, property or style name written as a
//! literal in a pattern, an `==` / `!=` operand, a `contains` argument or an
//! array, and a `WidgetId` variant in a comparison or a tuple or nested pattern.
//! Names reached through constants, other string methods, `PropId` comparisons
//! or the tokens inside `quote!` are not seen.

use std::collections::BTreeSet;
use std::path::Path;

use mirui_schema::prop::BUILTIN_PROPS;
use mirui_schema::style::STYLE_FIELDS;
use mirui_schema::widget::BUILTIN_WIDGETS;
use proc_macro2::{TokenStream, TokenTree};
use syn::parse::{ParseStream, Parser};
use syn::visit::Visit;
use syn::{BinOp, Expr, Lit, Pat, Token};

use super::{AuditResult, copies::rust_files, parse};

/// Directories translating `ui!`.
const BACKENDS: &[&str] = &["mirui-macros/src/ui", "mircc/src/lower"];
/// Runtime files that only dispatch on `WidgetId`.
const COMPARISONS_ONLY: &[&str] = &["mirvm/src/builtins.rs"];

type Entries = &'static [(&'static str, &'static str, &'static [&'static str])];

/// `(file, function, names)` that share a spelling with a widget or attribute
/// without being a `ui!` rule: enchant, constructor, method and declaration
/// names in value expressions.
const UNRELATED: Entries = &[
    (
        "mircc/src/lower/const_eval.rs",
        "eval_enchant_transform",
        &["rotate_deg"],
    ),
    (
        "mircc/src/lower/const_eval.rs",
        "eval_presence_expr",
        &["fade", "opacity", "rotate_deg"],
    ),
    (
        "mircc/src/lower/const_eval.rs",
        "transform_3d_constructor",
        &["rotate_deg"],
    ),
    ("mircc/src/lower/ecs.rs", "compile_style_sheet", &["class"]),
    ("mircc/src/lower/enchant.rs", "default_args", &["MirrorOf"]),
    (
        "mircc/src/lower/enchant.rs",
        "normalize_fields",
        &["MirrorOf", "Text"],
    ),
    ("mircc/src/lower/expr.rs", "compile_call", &["rotate_deg"]),
    (
        "mircc/src/lower/expr.rs",
        "compile_method_call",
        &["max", "min", "text"],
    ),
    (
        "mircc/src/lower/typeck/expr.rs",
        "method_call",
        &["max", "min"],
    ),
];

/// `(file, function, names)` still decided by name in a backend. Entries leave
/// this list as their rules move into the shared plan. An entry of either list
/// that no longer matches is reported.
const PENDING: Entries = &[
    (
        "mircc/src/lower/attrs.rs",
        "check_widget_attrs",
        &[
            "WidgetId::Button",
            "WidgetId::Text",
            "column_gap",
            "height",
            "row_gap",
            "width",
        ],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "is_paragraph_attr",
        &["paragraph"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "lower_paragraph_overrides",
        &["WidgetId::Button"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "lower_widget_preset",
        &["WidgetId::Button", "WidgetId::Text"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "lower_widget_style_value",
        &["padding"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "reject_float_attr",
        &["opacity", "origin"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "reject_float_style",
        &["frame", "gap", "opacity", "origin", "padding"],
    ),
    (
        "mircc/src/lower/attrs.rs",
        "style_bits",
        &[
            "opacity",
            "origin",
            "rotate_deg",
            "scale_x",
            "scale_y",
            "translate_x",
            "translate_y",
        ],
    ),
    (
        "mircc/src/lower/blueprint.rs",
        "host_has_event",
        &[
            "Checkbox",
            "LazyList",
            "NavigationStack",
            "PageView",
            "ProgressBar",
            "Slider",
            "Switch",
            "TabBar",
        ],
    ),
    (
        "mircc/src/lower/blueprint.rs",
        "lower_event_handler",
        &["WidgetId::TabBar"],
    ),
    (
        "mircc/src/lower/blueprint.rs",
        "lower_static_style_attr",
        &[
            "align",
            "clip_children",
            "font",
            "font_stack",
            "grow",
            "justify",
            "padding",
            "paragraph",
            "position",
            "pressed_text_color",
            "shrink",
            "transition",
            "wrap",
        ],
    ),
    (
        "mircc/src/lower/blueprint.rs",
        "lower_style_ir_impl",
        &["column_gap", "origin", "row_gap"],
    ),
    (
        "mircc/src/lower/blueprint.rs",
        "lower_widget_node_with",
        &[
            "WidgetId::Slider",
            "WidgetId::TabBar",
            "WidgetId::TextInput",
            "column_gap",
            "count",
            "height",
            "max",
            "min",
            "row_gap",
            "text",
            "value",
            "width",
        ],
    ),
    (
        "mirui-macros/src/ui/attrs.rs",
        "parse_attrs",
        &[
            "Button",
            "Text",
            "border",
            "border_color",
            "class",
            "frame",
            "line_height",
            "max_lines",
            "origin",
            "overflow",
            "padding",
            "paragraph",
            "path",
            "scroll_offset",
            "text",
            "text_align",
            "text_wrap",
            "transform",
        ],
    ),
    (
        "mirui-macros/src/ui/widget.rs",
        "emit_on_dispatch",
        &["Text", "TextInput"],
    ),
    (
        "mirui-macros/src/ui/widget.rs",
        "emit_widget",
        &["Button", "Text", "TextInput"],
    ),
];

fn names() -> BTreeSet<&'static str> {
    BUILTIN_WIDGETS
        .iter()
        .map(|desc| desc.name)
        .chain(BUILTIN_PROPS.iter().map(|desc| desc.attr_name))
        .chain(
            STYLE_FIELDS
                .iter()
                .flat_map(|field| std::iter::once(field.key).chain(field.aliases.iter().copied())),
        )
        .chain(["frame", "border", "gap"])
        .collect()
}

struct Branches {
    names: BTreeSet<&'static str>,
    literals: bool,
    function: String,
    found: BTreeSet<(String, String)>,
}

impl Branches {
    fn record(&mut self, name: String) {
        self.found.insert((self.function.clone(), name));
    }

    fn literal(&mut self, text: &str) {
        if self.literals && self.names.contains(text) {
            self.record(text.to_owned());
        }
    }

    fn widget_id(&mut self, path: &syn::Path) {
        let mut segments = path.segments.iter().rev();
        if let (Some(variant), Some(ty)) = (segments.next(), segments.next())
            && ty.ident == "WidgetId"
        {
            self.record(format!("WidgetId::{}", variant.ident));
        }
    }

    /// A value an expression is compared with.
    fn operand(&mut self, expr: &Expr) {
        match expr {
            Expr::Lit(lit) => {
                if let Lit::Str(text) = &lit.lit {
                    self.literal(&text.value());
                }
            }
            Expr::Path(path) => self.widget_id(&path.path),
            Expr::Call(call) => call.args.iter().for_each(|arg| self.operand(arg)),
            Expr::Reference(reference) => self.operand(&reference.expr),
            Expr::Array(array) => array.elems.iter().for_each(|elem| self.operand(elem)),
            _ => {}
        }
    }

    /// `nested` is false for a bare `WidgetId` arm, which dispatches on the
    /// variant and decides nothing from a name.
    fn pattern(&mut self, pat: &Pat, nested: bool) {
        match pat {
            Pat::Lit(lit) => {
                if let Lit::Str(text) = &lit.lit {
                    self.literal(&text.value());
                }
            }
            Pat::Path(path) if nested => self.widget_id(&path.path),
            Pat::Or(or) => or.cases.iter().for_each(|pat| self.pattern(pat, nested)),
            Pat::Tuple(tuple) => tuple.elems.iter().for_each(|pat| self.pattern(pat, true)),
            Pat::TupleStruct(tuple) => tuple.elems.iter().for_each(|pat| self.pattern(pat, true)),
            Pat::Paren(paren) => self.pattern(&paren.pat, nested),
            Pat::Reference(reference) => self.pattern(&reference.pat, nested),
            _ => {}
        }
    }
}

impl<'ast> Visit<'ast> for Branches {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !super::test_only(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        let outer = std::mem::replace(&mut self.function, item.sig.ident.to_string());
        syn::visit::visit_item_fn(self, item);
        self.function = outer;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        let outer = std::mem::replace(&mut self.function, item.sig.ident.to_string());
        syn::visit::visit_impl_item_fn(self, item);
        self.function = outer;
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        self.pattern(&arm.pat, false);
        syn::visit::visit_arm(self, arm);
    }

    fn visit_expr_binary(&mut self, expr: &'ast syn::ExprBinary) {
        if matches!(expr.op, BinOp::Eq(_) | BinOp::Ne(_)) {
            self.operand(&expr.left);
            self.operand(&expr.right);
        }
        syn::visit::visit_expr_binary(self, expr);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "contains" || call.method == "contains_key" {
            call.args.iter().for_each(|arg| self.operand(arg));
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_array(&mut self, expr: &'ast syn::ExprArray) {
        expr.elems.iter().for_each(|elem| self.operand(elem));
        syn::visit::visit_expr_array(self, expr);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if !mac.path.is_ident("matches") {
            return;
        }
        let parts = |input: ParseStream<'_>| {
            let value = input.parse::<Expr>()?;
            input.parse::<Token![,]>()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            input.parse::<TokenStream>()?;
            Ok((value, pat))
        };
        if let Ok((value, pat)) = parts.parse2(mac.tokens.clone()) {
            // `matches!(widget, Some(..) | ..)` compares even without a tuple.
            self.pattern(&pat, true);
            self.visit_expr(&value);
        } else {
            mac.tokens.clone().into_iter().for_each(|token| {
                if let TokenTree::Literal(literal) = token {
                    self.literal(literal.to_string().trim_matches('"'));
                }
            });
        }
    }
}

fn branches_in(source: &syn::File, literals: bool) -> BTreeSet<(String, String)> {
    let mut visitor = Branches {
        names: names(),
        literals,
        function: String::new(),
        found: BTreeSet::new(),
    };
    visitor.visit_file(source);
    visitor.found
}

pub(super) fn audit(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    let mut found = BTreeSet::new();
    let backends = BACKENDS.iter().map(|path| (path, true));
    for (backend, literals) in backends.chain(COMPARISONS_ONLY.iter().map(|path| (path, false))) {
        let mut files = Vec::new();
        rust_files(&root.join(backend), &mut files)?;
        files.sort();
        for path in files {
            let file = path.strip_prefix(root)?.to_string_lossy().into_owned();
            for (function, name) in branches_in(&parse(&path)?, literals) {
                found.insert((file.clone(), function, name));
            }
        }
    }
    let listed: BTreeSet<_> = UNRELATED
        .iter()
        .chain(PENDING)
        .flat_map(|(file, function, names)| {
            names
                .iter()
                .map(|name| (file.to_string(), function.to_string(), name.to_string()))
        })
        .collect();
    for (file, function, name) in found.difference(&listed) {
        findings.push(format!(
            "{file}: `{function}` branches on `{name}`. Put the rule in `miril::resolve` or the schema."
        ));
    }
    for (file, function, name) in listed.difference(&found) {
        findings.push(format!(
            "{file}: `{function}` no longer branches on `{name}`. Remove it from the list."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::branches_in;

    fn count(source: &str) -> usize {
        branches_in(&syn::parse_str(source).unwrap(), true).len()
    }

    #[test]
    fn name_branches_are_reported() {
        for source in [
            r#"fn f(name: &str) -> bool { name == "Scroll" }"#,
            r#"fn f(fields: &Set) -> bool { fields.contains("clip_children") }"#,
            r#"fn f(name: &str) -> bool { matches!(name, "left") }"#,
            r#"fn f(name: &str) { match name { "border_color" => {} _ => {} } }"#,
            r#"fn f(id: Option<WidgetId>) -> bool { id == Some(WidgetId::Slider) }"#,
            r#"fn f(id: Option<WidgetId>) -> bool { matches!(id, Some(WidgetId::Slider)) }"#,
            r#"fn f() { for field in ["top"] { read(field); } }"#,
        ] {
            assert_eq!(count(source), 1, "{source}");
        }
    }

    #[test]
    fn variant_dispatch_and_other_strings_pass() {
        for source in [
            r#"fn f(id: WidgetId) { match id { WidgetId::Slider => slider(), _ => {} } }"#,
            r#"fn f(name: &str) -> bool { name == "animate" }"#,
            r#"fn f() { error("`left` needs a value"); }"#,
        ] {
            assert_eq!(count(source), 0, "{source}");
        }
    }
}
