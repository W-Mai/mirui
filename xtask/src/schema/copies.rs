//! Finds hand-written copies of schema tables and tables that escape the audit.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use mirui_schema::{
    anim::PlayMode,
    color::BUILTIN_COLOR_TOKENS,
    ease::BUILTIN_EASES,
    font::BuiltinFontToken,
    icon::IconId,
    input::{PointerFocus, ScrollAxis, TouchAction},
    key::PhysicalKey,
    layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Position},
    render::CompositeMode,
    state::{InteractionState, MotionPolicy, PressCancelReason, ScrollEndReason, UserState},
    system::SystemSlot,
    text::{
        PageDirection, PageTransitionKind, ParagraphBase, ParagraphKey, TextAlign, TextDirection,
        TextOverflow, TextVerticalAlign, TextWrap,
    },
};
use proc_macro2::{TokenStream, TokenTree};
use syn::parse::{ParseStream, Parser};
use syn::visit::Visit;
use syn::{Expr, ImplItem, Item, Lit, Pat, Token};

use super::{AuditResult, parse, public};

/// Raw `PresenceSpec` and `AnimTransitionSpec` fields that only their string
/// forms put side by side.
const STRING_FORM_FIELDS: &[&str] = &[
    "kind_or_ease",
    "param_raw",
    "translate_x_raw",
    "translate_y_raw",
    "scale_x_raw",
    "scale_y_raw",
    "rotate_deg_raw",
];

const STRING_FORM_TYPES: &[&str] = &["AnimTransitionSpec", "PresenceSpec"];

/// Crates and files that consume the wire tables.
const CONSUMERS: &[&str] = &[
    "mircc/src",
    "miril/src",
    "mirvm/src",
    "mirui-macros/src",
    "src/ui/property.rs",
];

/// `(file, function, table, reason)` for code that shares spellings with a table
/// without restating it.
const NOT_COPIES: &[(&str, &str, &str, &str)] = &[
    (
        "mircc/src/lower/enchant.rs",
        "enchant_path",
        "ParagraphBase",
        "Component constructor names.",
    ),
    (
        "miril/src/style.rs",
        "parse_style",
        "ParagraphKey",
        "Style attribute names.",
    ),
    (
        "mirui-macros/src/ui/attrs.rs",
        "parse_attrs",
        "ParagraphKey",
        "Style attribute names.",
    ),
    (
        "mirui-macros/src/ui/widget.rs",
        "emit_widget",
        "FlexDirection",
        "Layout widget names.",
    ),
];

struct Table {
    name: &'static str,
    variants: BTreeSet<&'static str>,
    spellings: Vec<BTreeSet<&'static str>>,
}

fn tables() -> Vec<Table> {
    let mut tables = Vec::new();
    macro_rules! named {
        ($($ty:ident),+) => {$(
            tables.push(Table {
                name: stringify!($ty),
                variants: $ty::NAMES.iter().copied().collect(),
                spellings: vec![$ty::NAMES.iter().copied().collect()],
            });
        )+};
    }
    macro_rules! spelled {
        ($($ty:ident),+) => {$(
            tables.push(Table {
                name: stringify!($ty),
                variants: $ty::NAMES.iter().copied().collect(),
                spellings: vec![
                    $ty::NAMES.iter().copied().collect(),
                    $ty::TOKENS.iter().copied().collect(),
                ],
            });
        )+};
    }
    named!(
        PlayMode,
        PointerFocus,
        TouchAction,
        ScrollAxis,
        PhysicalKey,
        FlexDirection,
        FlexWrap,
        JustifyContent,
        AlignItems,
        Position,
        UserState,
        InteractionState,
        MotionPolicy,
        ScrollEndReason,
        PressCancelReason,
        SystemSlot
    );
    spelled!(
        BuiltinFontToken,
        CompositeMode,
        ParagraphBase,
        ParagraphKey,
        TextWrap,
        TextAlign,
        TextVerticalAlign,
        TextOverflow,
        TextDirection,
        PageTransitionKind,
        PageDirection
    );
    tables.push(Table {
        name: "ColorTokenId",
        variants: BUILTIN_COLOR_TOKENS.iter().map(|&(_, name)| name).collect(),
        spellings: vec![BUILTIN_COLOR_TOKENS.iter().map(|&(_, name)| name).collect()],
    });
    tables.push(Table {
        name: "EaseId",
        variants: BTreeSet::new(),
        spellings: vec![
            BUILTIN_EASES.iter().map(|&(_, name)| name).collect(),
            BUILTIN_EASES
                .iter()
                .map(|&(_, name)| name.strip_prefix("ease_").unwrap_or(name))
                .collect(),
        ],
    });
    tables.push(Table {
        name: "IconId",
        variants: BTreeSet::new(),
        spellings: vec![
            IconId::ALL.iter().map(|icon| icon.const_name()).collect(),
            IconId::ALL.iter().map(|icon| icon.short_name()).collect(),
        ],
    });
    tables
}

/// `Type::Variant` as a table index and variant name.
fn table_path<'a>(tables: &[Table], path: &'a syn::Path) -> Option<(usize, &'a syn::Ident)> {
    let mut segments = path.segments.iter().rev();
    let variant = &segments.next()?.ident;
    let ty = &segments.next()?.ident;
    let index = tables.iter().position(|table| {
        ty == table.name && table.variants.contains(variant.to_string().as_str())
    })?;
    Some((index, variant))
}

fn pattern_leaves<'a>(pat: &'a Pat, out: &mut Vec<&'a Pat>) {
    match pat {
        Pat::Or(or) => or.cases.iter().for_each(|pat| pattern_leaves(pat, out)),
        Pat::Tuple(tuple) => tuple.elems.iter().for_each(|pat| pattern_leaves(pat, out)),
        Pat::TupleStruct(tuple) => tuple.elems.iter().for_each(|pat| pattern_leaves(pat, out)),
        Pat::Paren(paren) => pattern_leaves(&paren.pat, out),
        Pat::Reference(reference) => pattern_leaves(&reference.pat, out),
        _ => out.push(pat),
    }
}

fn is_number(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(lit) => matches!(lit.lit, Lit::Int(_)),
        Expr::Call(call) => call.args.len() == 1 && is_number(&call.args[0]),
        _ => false,
    }
}

/// Looks through single-argument wrappers such as `Some(..)`.
fn value_expr(expr: &Expr) -> &Expr {
    match expr {
        Expr::Call(call) if call.args.len() == 1 => value_expr(&call.args[0]),
        _ => expr,
    }
}

/// Whether an expression calls `.parse()`.
struct ParseCalls(bool);

impl<'ast> Visit<'ast> for ParseCalls {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.0 |= call.method == "parse";
        syn::visit::visit_expr_method_call(self, call);
    }
}

struct Copies<'a> {
    tables: &'a [Table],
    file: String,
    function: String,
    findings: BTreeSet<String>,
}

impl Copies<'_> {
    fn report(&mut self, table: usize, what: &str, entries: &BTreeSet<String>) {
        if NOT_COPIES.iter().any(|&(file, function, name, _)| {
            file == self.file
                && function == self.function
                && (name == "*" || name == self.tables[table].name)
        }) {
            return;
        }
        self.findings.insert(format!(
            "{}: `{}` {what} {entries:?}, restating schema table `{}`. Use the table.",
            self.file, self.function, self.tables[table].name
        ));
    }

    /// Two or more entries of one table spelled as literals, making up either the
    /// whole table or at least half of the literals.
    fn literals(&mut self, what: &str, literals: &BTreeSet<String>) {
        for index in 0..self.tables.len() {
            let hit = self.tables[index].spellings.iter().find_map(|spelling| {
                let hit: BTreeSet<_> = literals
                    .iter()
                    .filter(|literal| spelling.contains(literal.as_str()))
                    .cloned()
                    .collect();
                (hit.len() >= 2 && (hit.len() == spelling.len() || hit.len() * 2 >= literals.len()))
                    .then_some(hit)
            });
            if let Some(hit) = hit {
                self.report(index, what, &hit);
            }
        }
    }

    fn grouped(&mut self, what: &str, hits: BTreeMap<usize, BTreeSet<String>>) {
        for (index, entries) in hits {
            if entries.len() >= 2 {
                self.report(index, what, &entries);
            }
        }
    }

    fn patterns<'p>(&mut self, patterns: impl Iterator<Item = &'p Pat>) {
        let mut literals = BTreeSet::new();
        for pat in patterns {
            let mut leaves = Vec::new();
            pattern_leaves(pat, &mut leaves);
            for leaf in leaves {
                if let Pat::Lit(lit) = leaf
                    && let Lit::Str(text) = &lit.lit
                {
                    literals.insert(text.value());
                }
            }
        }
        self.literals("matches on", &literals);
    }
}

impl<'ast> Visit<'ast> for Copies<'_> {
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

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        let variants: BTreeSet<_> = item.variants.iter().map(|v| v.ident.to_string()).collect();
        let copy = self.tables.iter().position(|table| {
            variants.len() >= 2
                && table.variants.len() == variants.len()
                && variants.iter().all(|v| table.variants.contains(v.as_str()))
        });
        if let Some(index) = copy {
            self.report(index, &format!("declares `enum {}`", item.ident), &variants);
        }
        syn::visit::visit_item_enum(self, item);
    }

    fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
        self.patterns(expr.arms.iter().map(|arm| &arm.pat));
        let produced = expr
            .arms
            .iter()
            .filter_map(|arm| match value_expr(&arm.body) {
                Expr::Lit(lit) => match &lit.lit {
                    Lit::Str(text) => Some(text.value()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        self.literals("produces", &produced);
        let mut hits = BTreeMap::<usize, BTreeSet<String>>::new();
        for arm in &expr.arms {
            let mut leaves = Vec::new();
            pattern_leaves(&arm.pat, &mut leaves);
            let numbered = leaves
                .iter()
                .any(|leaf| matches!(leaf, Pat::Lit(lit) if matches!(lit.lit, Lit::Int(_))));
            if numbered
                && let Expr::Path(path) = value_expr(&arm.body)
                && let Some((index, variant)) = table_path(self.tables, &path.path)
            {
                hits.entry(index).or_default().insert(variant.to_string());
            }
            if is_number(&arm.body) {
                for leaf in leaves {
                    if let Pat::Path(path) = leaf
                        && let Some((index, variant)) = table_path(self.tables, &path.path)
                    {
                        hits.entry(index).or_default().insert(variant.to_string());
                    }
                }
            }
        }
        self.grouped("numbers the variants", hits);
        syn::visit::visit_expr_match(self, expr);
    }

    fn visit_expr_array(&mut self, expr: &'ast syn::ExprArray) {
        let mut literals = BTreeSet::new();
        let mut hits = BTreeMap::<usize, BTreeSet<String>>::new();
        for element in &expr.elems {
            match element {
                Expr::Lit(lit) => {
                    if let Lit::Str(text) = &lit.lit {
                        literals.insert(text.value());
                    }
                }
                Expr::Path(path) => {
                    if let Some((index, variant)) = table_path(self.tables, &path.path) {
                        hits.entry(index).or_default().insert(variant.to_string());
                    }
                }
                _ => {}
            }
        }
        self.literals("lists", &literals);
        self.grouped("lists", hits);
        syn::visit::visit_expr_array(self, expr);
    }

    fn visit_expr_struct(&mut self, expr: &'ast syn::ExprStruct) {
        let mut parses = ParseCalls(false);
        expr.fields
            .iter()
            .for_each(|field| parses.visit_expr(&field.expr));
        if let Some(ty) = expr.path.segments.last()
            && STRING_FORM_TYPES.iter().any(|name| ty.ident == name)
            && parses.0
        {
            self.findings.insert(format!(
                "{}: `{}` parses the fields of `{}`. Use its `FromStr`.",
                self.file, self.function, ty.ident
            ));
        }
        syn::visit::visit_expr_struct(self, expr);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if ["format", "format_args", "write", "writeln"]
            .iter()
            .any(|name| mac.path.is_ident(name))
        {
            let mut names = BTreeSet::new();
            identifiers(mac.tokens.clone(), &mut names);
            if STRING_FORM_FIELDS
                .iter()
                .filter(|field| names.contains(**field))
                .count()
                >= 2
            {
                self.findings.insert(format!(
                    "{}: `{}` formats descriptor fields by hand. Use their `Display`.",
                    self.file, self.function
                ));
            }
        }
        if !mac.path.is_ident("matches") {
            return;
        }
        let pattern = |input: ParseStream<'_>| {
            input.parse::<Expr>()?;
            input.parse::<Token![,]>()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            input.parse::<TokenStream>()?;
            Ok(pat)
        };
        if let Ok(pat) = pattern.parse2(mac.tokens.clone()) {
            self.patterns(std::iter::once(&pat));
        }
    }
}

pub(super) fn rust_files(path: &Path, files: &mut Vec<PathBuf>) -> AuditResult<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|err| format!("{}: {err}", path.display()))? {
            rust_files(&entry?.path(), files)?;
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        files.push(path.to_owned());
    }
    Ok(())
}

pub(super) fn copies_in(file: &str, source: &syn::File) -> Vec<String> {
    let tables = tables();
    let mut visitor = Copies {
        tables: &tables,
        file: file.to_owned(),
        function: String::new(),
        findings: BTreeSet::new(),
    };
    visitor.visit_file(source);
    visitor.findings.into_iter().collect()
}

fn audit_copies(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    for consumer in CONSUMERS {
        let mut files = Vec::new();
        rust_files(&root.join(consumer), &mut files)?;
        files.sort();
        for path in files {
            let name = path.strip_prefix(root)?.to_string_lossy().into_owned();
            findings.extend(copies_in(&name, &parse(&path)?));
        }
    }
    Ok(())
}

/// Names declared by `wire_enum!` or `token_enum!` anywhere in `tokens`.
fn declared_enums(tokens: TokenStream, names: &mut BTreeMap<String, bool>) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        if let TokenTree::Group(group) = token {
            declared_enums(group.stream(), names);
        }
        let TokenTree::Ident(ident) = token else {
            continue;
        };
        if (ident == "wire_enum" || ident == "token_enum")
            && matches!(tokens.get(index + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
            && let Some(TokenTree::Group(body)) = tokens.get(index + 2)
        {
            // The name is the first identifier outside attributes; `$name` marks a
            // macro definition forwarding its own parameter.
            let first = body.stream().into_iter().find(|token| {
                matches!(token, TokenTree::Ident(_))
                    || matches!(token, TokenTree::Punct(p) if p.as_char() == '$')
            });
            if let Some(TokenTree::Ident(name)) = first {
                names.insert(name.to_string(), ident == "token_enum");
            }
        }
    }
}

fn identifiers(tokens: TokenStream, names: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => identifiers(group.stream(), names),
            TokenTree::Ident(ident) => {
                names.insert(ident.to_string());
            }
            _ => {}
        }
    }
}

/// Every wire enum has to reach the ABI fingerprint and the copy detector.
fn audit_coverage(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    let schema = root.join("mirui-schema/src");
    let mut files = Vec::new();
    rust_files(&schema, &mut files)?;
    let mut declared = BTreeMap::new();
    for path in files {
        let source = fs::read_to_string(&path)?;
        let tokens: TokenStream = source
            .parse()
            .map_err(|err| format!("{}: {err}", path.display()))?;
        declared_enums(tokens, &mut declared);
    }

    let (mut by_name, mut by_token) = (BTreeSet::new(), BTreeSet::new());
    for item in parse(&schema.join("lib.rs"))?.items {
        let Item::Fn(function) = item else {
            continue;
        };
        if function.sig.ident != "hash_wire_enums" {
            continue;
        }
        for statement in function.block.stmts {
            let syn::Stmt::Macro(statement) = statement else {
                continue;
            };
            if statement.mac.path.is_ident("names") {
                identifiers(statement.mac.tokens, &mut by_name);
            } else if statement.mac.path.is_ident("tokens") {
                identifiers(statement.mac.tokens, &mut by_token);
            }
        }
    }

    let detected: BTreeSet<_> = tables().iter().map(|table| table.name).collect();
    for (name, has_tokens) in declared {
        let hashed = if has_tokens { &by_token } else { &by_name };
        if !hashed.contains(&name) {
            findings.push(format!(
                "Wire enum `{name}` is missing from `hash_wire_enums` in mirui-schema."
            ));
        }
        if !detected.contains(name.as_str()) {
            findings.push(format!(
                "Wire enum `{name}` is missing from the copy detector tables."
            ));
        }
    }
    Ok(())
}

/// `ParagraphStyle` builders and `PageTransition` variants against their string tables.
fn audit_string_forms(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    let (mut constructors, mut modifiers) = (BTreeSet::new(), BTreeSet::new());
    for item in parse(&root.join("src/ui/widgets/text.rs"))?.items {
        let Item::Impl(item) = item else {
            continue;
        };
        if item.trait_.is_some()
            || !matches!(item.self_ty.as_ref(), syn::Type::Path(ty)
                if ty.path.is_ident("ParagraphStyle"))
        {
            continue;
        }
        for member in item.items {
            let ImplItem::Fn(function) = member else {
                continue;
            };
            if !public(&function.vis) {
                continue;
            }
            let name = function.sig.ident.to_string();
            if function.sig.receiver().is_some() {
                modifiers.insert(name);
            } else {
                constructors.insert(name);
            }
        }
    }
    let known: BTreeSet<_> = ParagraphKey::ALL
        .iter()
        .map(|key| key.method().to_owned())
        .collect();
    if modifiers != known {
        findings.push(format!(
            "`ParagraphStyle` modifiers differ from `ParagraphKey`. Core {modifiers:?}, schema {known:?}."
        ));
    }
    let resolved: BTreeSet<_> = constructors
        .iter()
        .filter_map(|name| ParagraphBase::from_constructor(name).map(ParagraphBase::name))
        .collect();
    if resolved.len() != ParagraphBase::ALL.len()
        || constructors
            .iter()
            .any(|name| ParagraphBase::from_constructor(name).is_none())
    {
        findings.push(format!(
            "`ParagraphStyle` constructors differ from `ParagraphBase`. Core {constructors:?}."
        ));
    }

    let path = root.join("src/ui/widgets/navigation/transition.rs");
    let variants = parse(&path)?.items.into_iter().find_map(|item| match item {
        Item::Enum(item) if item.ident == "PageTransition" => Some(
            item.variants
                .into_iter()
                .map(|variant| variant.ident.to_string())
                .collect::<BTreeSet<_>>(),
        ),
        _ => None,
    });
    let known: BTreeSet<_> = PageTransitionKind::NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    if variants.as_ref() != Some(&known) {
        findings.push(format!(
            "`PageTransition` differs from `PageTransitionKind`. Core {variants:?}, schema {known:?}."
        ));
    }
    Ok(())
}

pub(super) fn audit(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    audit_copies(root, findings)?;
    audit_coverage(root, findings)?;
    audit_string_forms(root, findings)
}

#[cfg(test)]
mod tests {
    use super::{copies_in, declared_enums};

    #[test]
    fn wire_enum_declarations_are_found_at_any_depth() {
        let source = r#"
            crate::wire::wire_enum!(#[doc = "d"] Foo { A, B });
            macro_rules! declare { () => { token_enum!(Bar { A => "a" }); }; }
            macro_rules! forward { ($name:ident) => { wire_enum!($name { A }); }; }
        "#;
        let mut names = std::collections::BTreeMap::new();
        declared_enums(source.parse().unwrap(), &mut names);
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            [("Bar".to_owned(), true), ("Foo".to_owned(), false)]
        );
    }

    fn findings(source: &str) -> usize {
        copies_in("consumer.rs", &syn::parse_str(source).unwrap()).len()
    }

    #[test]
    fn restated_tables_are_reported() {
        for copy in [
            r#"enum SystemSlot { SimInput, DeltaTime, InteractionState, Animation, Timer,
                ScrollInertia, LazyList, TabPages, Normal, PreRender }"#,
            r#"fn f(name: &str) -> u32 { match name { "Row" => 0, "Column" => 1, _ => 2 } }"#,
            r#"fn f(name: &str) -> bool { matches!(name, "ICON_HOME" | "ICON_CHECK") }"#,
            r#"fn f(raw: u8) -> FlexDirection {
                match raw { 0 => FlexDirection::Row, _ => FlexDirection::Column,
                    1 => FlexDirection::Stack } }"#,
            r#"fn f(r: ScrollEndReason) -> u32 {
                match r { ScrollEndReason::Settled => 0, ScrollEndReason::Cancelled => 1 } }"#,
            r#"fn f() { decode(&[TouchAction::Auto, TouchAction::None]); }"#,
            r#"const EASES: [&str; 2] = ["out_quad", "in_cubic"];"#,
            r#"fn f(name: &str) -> Option<&str> { match name {
                "LINEAR" => Some("linear"), "OUT_QUAD" => Some("out_quad"), _ => None } }"#,
            r#"fn f(name: &str) -> u32 { match name {
                "Axis::Both" | "Row" | "Column" | "Stack" | "x" | "y" | "z" => 0, _ => 1 } }"#,
            r#"fn f(s: AnimTransitionSpec) -> String {
                format!("{},{}", s.kind_or_ease, s.param_raw) }"#,
            r#"fn f(fields: &mut Split) -> Option<AnimTransitionSpec> {
                Some(AnimTransitionSpec { duration_ms: fields.next()?.parse().ok()?, ..BASE }) }"#,
        ] {
            assert_eq!(findings(copy), 1, "{copy}");
        }
    }

    #[test]
    fn single_variants_and_unrelated_spellings_pass() {
        for source in [
            r#"fn f(name: &str) -> bool { matches!(name, "Some" | "None") }"#,
            r#"fn f(name: &str) -> u8 { match name { "width" => 0, "height" => 1, _ => 2 } }"#,
            r#"fn f(key: SystemSlot) -> bool { key == SystemSlot::Normal }"#,
        ] {
            assert_eq!(findings(source), 0, "{source}");
        }
    }
}
