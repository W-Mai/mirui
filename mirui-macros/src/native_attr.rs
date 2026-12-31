//! `#[mirui::native]`: one annotation that emits a native API description
//! fragment and its VM thunks; `native_manifest!` collects the fragments of
//! one crate into an `ApiDescription` and a thunk table in callable order.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{
    Attribute, Data, DeriveInput, Error, Expr, Fields, FnArg, GenericArgument, Ident, ImplItem,
    Item, ItemFn, ItemImpl, LitStr, Pat, Path, PathArguments, Result, ReturnType, Token, Type,
    TypeParamBound, Visibility,
};

/// `(name, type, access tokens)` of one field.
type FieldInfo = (String, Type, TokenStream);

fn p() -> TokenStream {
    quote!(::mirui::api)
}

/// `commands(accessor)` or `commands(accessor(arg: Ty, ..))`.
struct CommandsAccessor {
    name: Ident,
    params: Vec<syn::PatType>,
}

#[derive(Default)]
pub(crate) struct Args {
    opaque: bool,
    /// Pub-field getters and setters on an opaque handle.
    fields: bool,
    packed: bool,
    scalar: bool,
    ty_only: bool,
    /// `opaque(owned)`: by-value arguments move the object out of its
    /// handle instead of cloning it; `&T` arguments borrow it.
    owned: bool,
    resource: bool,
    writable: bool,
    /// `resource(borrowed)`: read-only resource borrowed directly
    /// from the World on method calls via `BorrowedResource<Self>`.
    borrowed: bool,
    /// Impl / method reads the World (e.g. `&self` methods on a borrowed resource).
    read_world: bool,
    event: bool,
    widget: bool,
    component: bool,
    enchant: bool,
    io: bool,
    skip: bool,
    /// A generic free function run through one erased instantiation.
    erased: bool,
    name: Option<String>,
    /// Module path override for a free fn or module constant (re-exported
    /// items keep their defining path; this replaces it).
    path: Option<String>,
    /// `commands.<accessor>(..)` wrapper whose methods are `commands` methods.
    commands: Option<CommandsAccessor>,
    namespace: Option<String>,
    /// The event can only be observed.
    no_emit: bool,
    /// Component: constructor and builders come from a `#[native(builders)]` impl.
    builders: bool,
    /// Impl: the builder methods of a component.
    impl_builders: Option<Span>,
    id_ref: bool,
    before_props: bool,
    /// Prechecks `(condition, NativeTrap variant)` run before the call.
    checks: Vec<(Expr, Expr)>,
    /// Reason a body with panic sites cannot panic on VM input.
    no_panic: Option<String>,
    /// Typed property markers shared across the namespace.
    props: Vec<(String, Type)>,
    /// The unit type lists the props every widget accepts.
    common_props: bool,
    /// Props accepting responsive values.
    responsive: Vec<String>,
    /// Props that take a value once, without reactive bindings.
    static_props: Vec<String>,
}

/// Roles: what the item is to the dynamic side, at most one per item.
const ROLES: &[&str] = &[
    "widget",
    "event",
    "component",
    "enchant",
    "resource",
    "commands",
    "common_props",
];

/// Representations of a described type, at most one (`value` when none).
const REPRS: &[&str] = &["opaque", "packed", "scalar"];

/// The roles or representation whose parentheses accept `key`.
fn owners_of(key: &str) -> &'static [&'static str] {
    match key {
        "props" | "responsive" | "static_props" => &["common_props"],
        "no_emit" => &["event"],
        "writable" | "borrowed" => &["resource"],
        "id_ref" | "before_props" => &["enchant"],
        "fields" | "ty_only" | "owned" => &["opaque"],
        _ => &[],
    }
}

fn places(owners: &[&str]) -> String {
    owners
        .iter()
        .map(|o| format!("`{o}(..)`"))
        .collect::<Vec<_>>()
        .join(" or ")
}

fn ident_list(meta: &syn::meta::ParseNestedMeta, what: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    meta.parse_nested_meta(|inner| {
        let ident = inner
            .path
            .get_ident()
            .ok_or_else(|| inner.error(format!("expected {what}")))?;
        names.push(ident.to_string());
        Ok(())
    })?;
    Ok(names)
}

/// One option inside `owner(..)`.
fn owned_option(args: &mut Args, owner: &str, meta: syn::meta::ParseNestedMeta) -> Result<()> {
    let key = meta
        .path
        .get_ident()
        .map(|i| i.to_string())
        .unwrap_or_default();
    let builders = key == "builders" && matches!(owner, "component" | "enchant");
    if !builders && !owners_of(&key).contains(&owner) {
        let owners = owners_of(&key);
        return Err(if owners.is_empty() {
            meta.error(format!("`{key}` is not an option of `{owner}(..)`"))
        } else {
            meta.error(format!(
                "`{key}` is not an option of `{owner}(..)`; it belongs inside {}",
                places(owners)
            ))
        });
    }
    match key.as_str() {
        "builders" => args.builders = true,
        "fields" => args.fields = true,
        "ty_only" => args.ty_only = true,
        "owned" => args.owned = true,
        "writable" => args.writable = true,
        "borrowed" => args.borrowed = true,
        "no_emit" => args.no_emit = true,
        "id_ref" => args.id_ref = true,
        "before_props" => args.before_props = true,
        "props" => {
            meta.parse_nested_meta(|inner| {
                let ident = inner
                    .path
                    .get_ident()
                    .ok_or_else(|| inner.error("expected a prop name"))?
                    .to_string();
                let marker = inner.value()?.parse::<Type>()?;
                args.props.push((ident, marker));
                Ok(())
            })?;
        }
        "responsive" => args.responsive.extend(ident_list(&meta, "a prop name")?),
        "static_props" => args.static_props.extend(ident_list(&meta, "a prop name")?),
        _ => unreachable!(),
    }
    Ok(())
}

fn parse_args(tokens: TokenStream) -> Result<Args> {
    let mut args = Args::default();
    if tokens.is_empty() {
        return Ok(args);
    }
    let mut check: Option<Expr> = None;
    let mut trap: Option<Expr> = None;
    let mut role: Option<&'static str> = None;
    let mut repr: Option<&'static str> = None;
    let parser = syn::meta::parser(|meta| {
        let key = meta
            .path
            .get_ident()
            .map(|i| i.to_string())
            .unwrap_or_default();
        let string = |meta: &syn::meta::ParseNestedMeta| -> Result<String> {
            Ok(meta.value()?.parse::<LitStr>()?.value())
        };
        if let Some(&r) = ROLES.iter().find(|r| **r == key) {
            if let Some(prev) = role {
                return Err(meta.error(format!(
                    "`{key}` is a second role; an item takes one and already has `{prev}`"
                )));
            }
            role = Some(r);
            match r {
                "widget" => args.widget = true,
                "event" => args.event = true,
                "component" => args.component = true,
                "enchant" => args.enchant = true,
                "resource" => args.resource = true,
                "common_props" => args.common_props = true,
                _ => {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    let name: Ident = content.parse()?;
                    let mut params = Vec::new();
                    if content.peek(syn::token::Paren) {
                        let inner;
                        syn::parenthesized!(inner in content);
                        let parsed =
                            Punctuated::<syn::PatType, Token![,]>::parse_terminated(&inner)?;
                        for pt in parsed {
                            if !matches!(*pt.pat, Pat::Ident(_)) {
                                return Err(Error::new(
                                    pt.pat.span(),
                                    "expected `name: Type` parameter in `commands(accessor(..))`",
                                ));
                            }
                            params.push(pt);
                        }
                    }
                    if !content.is_empty() {
                        return Err(content.error(
                            "expected `commands(accessor)` or `commands(accessor(name: Type, ..))`",
                        ));
                    }
                    args.commands = Some(CommandsAccessor { name, params });
                    return Ok(());
                }
            }
            if meta.input.peek(syn::token::Paren) {
                meta.parse_nested_meta(|inner| owned_option(&mut args, r, inner))?;
            }
            return Ok(());
        }
        if let Some(&r) = REPRS.iter().find(|r| **r == key) {
            if let Some(prev) = repr {
                return Err(meta.error(format!(
                    "`{key}` is a second representation; a type takes one and already has `{prev}`"
                )));
            }
            repr = Some(r);
            match r {
                "opaque" => args.opaque = true,
                "packed" => args.packed = true,
                _ => args.scalar = true,
            }
            if meta.input.peek(syn::token::Paren) {
                meta.parse_nested_meta(|inner| owned_option(&mut args, r, inner))?;
            }
            return Ok(());
        }
        let owners = owners_of(&key);
        if !owners.is_empty() {
            return Err(meta.error(format!("`{key}` belongs inside {}", places(owners))));
        }
        match key.as_str() {
            "model" | "compose" => {
                return Err(meta.error(
                    "exported models and composes use `#[model(export)]` and `#[compose(export)]`",
                ));
            }
            "io" => args.io = true,
            "read_world" => args.read_world = true,
            "skip" => args.skip = true,
            "erased" => args.erased = true,
            "builders" => args.impl_builders = Some(meta.path.span()),
            "name" => args.name = Some(string(&meta)?),
            "path" => args.path = Some(string(&meta)?),
            "namespace" => args.namespace = Some(string(&meta)?),
            "no_panic" => args.no_panic = Some(string(&meta)?),
            "check" => {
                let lit = meta.value()?.parse::<LitStr>()?;
                if check.replace(lit.parse::<Expr>()?).is_some() {
                    return Err(meta.error("missing `trap` for preceding `check`"));
                }
            }
            "trap" => {
                if trap.replace(meta.value()?.parse::<Expr>()?).is_some() {
                    return Err(meta.error("missing `check` for preceding `trap`"));
                }
            }
            _ => return Err(meta.error("unknown `native` option")),
        }
        if check.is_some() && trap.is_some() {
            args.checks
                .push((check.take().unwrap(), trap.take().unwrap()));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, tokens.clone())?;
    if args.owned && args.ty_only {
        return Err(Error::new(
            tokens.span(),
            "`opaque(ty_only)` has no value to move; drop `owned` or `ty_only`",
        ));
    }
    if args.fields && args.ty_only {
        return Err(Error::new(
            tokens.span(),
            "`opaque(ty_only)` has no value to read fields from; drop `fields` or `ty_only`",
        ));
    }
    if args.borrowed && args.writable {
        return Err(Error::new(
            tokens.span(),
            "`resource(borrowed)` is read-only; drop `writable` or `borrowed`",
        ));
    }
    if args.borrowed && !args.opaque {
        return Err(Error::new(
            tokens.span(),
            "`resource(borrowed)` requires `opaque` representation",
        ));
    }
    if check.is_some() || trap.is_some() {
        return Err(Error::new(
            tokens.span(),
            "`check` and `trap` are declared together",
        ));
    }
    Ok(args)
}

fn namespace(args: &Args) -> String {
    args.namespace
        .clone()
        .or_else(|| std::env::var("CARGO_CRATE_NAME").ok())
        .unwrap_or_else(|| "crate".into())
}

pub fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    let result = parse_args(attr).and_then(|args| {
        let item: Item = syn::parse2(item)?;
        match item {
            Item::Struct(mut s) if args.widget=>{
                let i=s.attrs.iter().position(|a|a.path().segments.last().is_some_and(|n|n.ident=="component"))
                    .ok_or_else(||Error::new_spanned(&s.ident,"an exported widget needs a component declaration"))?;
                let attr=s.attrs.remove(i);
                let options=match attr.meta{syn::Meta::List(l)=>l.tokens,_=>TokenStream::new()};
                crate::component_attr::expand_item(options,Item::Struct(s),Some(args))
            }
            Item::Struct(s) => expand_type(args, s.into(),&[]),
            Item::Enum(e) if args.widget=>Err(Error::new_spanned(e.ident,"an exported widget must be a component struct")),
            Item::Enum(e) => expand_type(args, e.into(),&[]),
            Item::Impl(i) => expand_impl(args, i),
            Item::Fn(f) => expand_fn(args, f),
            Item::Const(c) => expand_module_const(
                args,
                c.ident.clone(),
                (*c.ty).clone(),
                false,
                Item::Const(c),
            ),
            Item::Type(t) => expand_type_alias(args, t),
            Item::Static(s) => {
                if !matches!(s.mutability, syn::StaticMutability::None) {
                    return Err(Error::new(s.span(), "a `static mut` cannot be exported"));
                }
                expand_module_const(
                    args,
                    s.ident.clone(),
                    (*s.ty).clone(),
                    true,
                    Item::Static(s),
                )
            }
            other => Err(Error::new(
                other.span(),
                "`#[native]` applies to a struct, enum, impl block, function, const, static or type alias",
            )),
        }
    });
    result.unwrap_or_else(Error::into_compile_error)
}

// ---------------------------------------------------------------------------
// Type references and parameter classification
// ---------------------------------------------------------------------------

fn is_str_ref(ty: &Type) -> bool {
    if let Type::Reference(r) = ty
        && r.mutability.is_none()
        && let Type::Path(tp) = &*r.elem
    {
        return tp.path.is_ident("str");
    }
    false
}

/// `&'static str`.
fn is_static_str(ty: &Type) -> bool {
    is_str_ref(ty)
        && matches!(ty, Type::Reference(r)
            if r.lifetime.as_ref().is_some_and(|l| l.ident == "static"))
}

/// `&'static T` (other than `str`) is a value with its own codec, such as an
/// easing curve descriptor, not a borrow of a decoded `T`.
fn is_static_ref(ty: &Type) -> bool {
    matches!(ty, Type::Reference(r)
        if r.mutability.is_none()
            && r.lifetime.as_ref().is_some_and(|l| l.ident == "static")
            && !is_str_ref(ty))
}

fn last_ident(ty: &Type) -> Option<&Ident> {
    match ty {
        Type::Path(tp) => tp.path.segments.last().map(|s| &s.ident),
        _ => None,
    }
}

/// `impl Into<X>` → `X`.
fn into_target(ty: &Type) -> Option<Type> {
    if let Type::ImplTrait(it) = ty {
        for bound in &it.bounds {
            if let TypeParamBound::Trait(tb) = bound
                && let Some(seg) = tb.path.segments.last()
                && seg.ident == "Into"
                && let PathArguments::AngleBracketed(ab) = &seg.arguments
                && let Some(GenericArgument::Type(t)) = ab.args.first()
            {
                return Some(t.clone());
            }
        }
    }
    None
}

/// `impl IntoIterator<Item = T>` → `T`.
fn into_iter_item(ty: &Type) -> Option<Type> {
    let Type::ImplTrait(it) = ty else {
        return None;
    };
    let [TypeParamBound::Trait(tb)] = &it.bounds.iter().collect::<Vec<_>>()[..] else {
        return None;
    };
    iter_item_of_bound(tb)
}

/// The `T` of an `IntoIterator<Item = T>` bound.
fn iter_item_of_bound(tb: &syn::TraitBound) -> Option<Type> {
    let seg = tb.path.segments.last()?;
    if seg.ident != "IntoIterator" {
        return None;
    }
    let PathArguments::AngleBracketed(ab) = &seg.arguments else {
        return None;
    };
    ab.args.iter().find_map(|a| match a {
        GenericArgument::AssocType(at) if at.ident == "Item" => Some(at.ty.clone()),
        _ => None,
    })
}

/// A type parameter bounded only by `IntoIterator<Item = T>` and used only
/// as the type of one parameter is that parameter's `impl IntoIterator<Item
/// = T>`: the thunk instantiates it with the `Vec<T>` it collects.
fn desugar_into_iter_generics(sig: &mut syn::Signature) {
    let mut found = Vec::new();
    for gp in &sig.generics.params {
        let syn::GenericParam::Type(tp) = gp else {
            continue;
        };
        let mut bounds: Vec<&TypeParamBound> = tp.bounds.iter().collect();
        if let Some(w) = &sig.generics.where_clause {
            for pred in &w.predicates {
                if let syn::WherePredicate::Type(pt) = pred
                    && matches!(&pt.bounded_ty, Type::Path(p) if p.qself.is_none() && p.path.is_ident(&tp.ident))
                {
                    bounds.extend(pt.bounds.iter());
                }
            }
        }
        let [TypeParamBound::Trait(tb)] = bounds[..] else {
            continue;
        };
        let Some(item) = iter_item_of_bound(tb) else {
            continue;
        };
        let is_param = |t: &Type| matches!(t, Type::Path(p) if p.qself.is_none() && p.path.is_ident(&tp.ident));
        let uses = sig
            .inputs
            .iter()
            .filter(|a| matches!(a, FnArg::Typed(pt) if is_param(&pt.ty)))
            .count();
        let mentioned = count_ident(quote!(#sig), &tp.ident);
        // The declaration, its bound and the one parameter type.
        let declared = 1 + usize::from(sig.generics.where_clause.as_ref().is_some_and(|w| {
            w.predicates
                .iter()
                .any(|p| matches!(p, syn::WherePredicate::Type(pt) if is_param(&pt.bounded_ty)))
        }));
        if uses == 1 && mentioned == declared + 1 {
            found.push((tp.ident.clone(), item));
        }
    }
    for (ident, item) in found {
        let is_param =
            |t: &Type| matches!(t, Type::Path(p) if p.qself.is_none() && p.path.is_ident(&ident));
        for a in sig.inputs.iter_mut() {
            if let FnArg::Typed(pt) = a
                && is_param(&pt.ty)
            {
                *pt.ty = syn::parse_quote!(impl IntoIterator<Item = #item>);
            }
        }
        sig.generics.params = sig
            .generics
            .params
            .iter()
            .filter(|gp| !matches!(gp, syn::GenericParam::Type(tp) if tp.ident == ident))
            .cloned()
            .collect();
        if let Some(w) = &mut sig.generics.where_clause {
            w.predicates = w
                .predicates
                .iter()
                .filter(|p| !matches!(p, syn::WherePredicate::Type(pt) if is_param(&pt.bounded_ty)))
                .cloned()
                .collect();
        }
        if sig
            .generics
            .where_clause
            .as_ref()
            .is_some_and(|w| w.predicates.is_empty())
        {
            sig.generics.where_clause = None;
        }
        if sig.generics.params.is_empty() {
            sig.generics.lt_token = None;
            sig.generics.gt_token = None;
        }
    }
}

/// How many times `ident` occurs in `tokens`.
fn count_ident(tokens: TokenStream, ident: &Ident) -> usize {
    tokens
        .into_iter()
        .map(|t| match t {
            proc_macro2::TokenTree::Ident(i) => usize::from(&i == ident),
            proc_macro2::TokenTree::Group(g) => count_ident(g.stream(), ident),
            _ => 0,
        })
        .sum()
}

fn ty_ref(ty: &Type) -> Result<TokenStream> {
    let p = p();
    if is_str_ref(ty) {
        return Ok(quote!(#p::TyRef::Str));
    }
    if let Some(t) = into_target(ty) {
        return ty_ref(&t);
    }
    if let Some(t) = into_iter_item(ty) {
        let inner = ty_ref(&t)?;
        return Ok(quote!(#p::TyRef::IntoIter(&#inner)));
    }
    if is_static_ref(ty) {
        return Ok(quote!(<#ty as #p::ApiType>::TY));
    }
    match ty {
        Type::Slice(s) => {
            let inner = ty_ref(&s.elem)?;
            Ok(quote!(#p::TyRef::Slice(&#inner)))
        }
        Type::Reference(r) => {
            let inner = ty_ref(&r.elem)?;
            Ok(if r.mutability.is_some() {
                quote!(#p::TyRef::RefMut(&#inner))
            } else {
                quote!(#p::TyRef::Ref(&#inner))
            })
        }
        Type::ImplTrait(_) => Err(Error::new(
            ty.span(),
            "only `impl Into<T>` parameters can be described",
        )),
        _ => Ok(quote!(<#ty as #p::ApiType>::TY)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    World,
    WorldMut,
}

enum Param {
    Ctx(Ctx),
    Str,
    /// `&'static str`: a string literal of the calling code.
    StaticStr,
    ByRef(Type),
    ByValue(Type),
    /// `&[T]` (`false`) or `&mut [T]` (`true`): a reference and a length
    /// slot; the elements are decoded into a `Vec` for the call, and those
    /// of a `&mut [T]` are written back after it.
    Slice(Type, bool),
    /// `&'static [T]`: a slice literal of the calling code, kept for the
    /// life of the program; the runtime keeps one copy per distinct
    /// content.
    StaticSlice(Type),
    /// A non-escaping closure (`impl FnOnce(A..) -> R`, `FnMut`, `Fn`): its
    /// argument types and return type.
    Closure(Vec<Type>, Type),
    /// `impl IntoIterator<Item = T>`: a slice of the caller's array or
    /// `Vec`, decoded into the `Vec<T>` the callee receives.
    IntoIter(Type),
    /// `&mut T` of a value type: the value crosses in, and the callee's
    /// updated value is returned after the result, for the caller to store
    /// back where it lives.
    InOut(Type),
}

/// The arguments and return type of `impl FnOnce(A..) -> R` (or `FnMut`,
/// `Fn`).
fn closure_sig(ty: &Type) -> Option<(Vec<Type>, Type)> {
    let Type::ImplTrait(it) = ty else {
        return None;
    };
    let mut found = None;
    for bound in &it.bounds {
        let syn::TypeParamBound::Trait(tb) = bound else {
            // `+ 'static`: the callee keeps the closure.
            return None;
        };
        let seg = tb.path.segments.last()?;
        if !matches!(seg.ident.to_string().as_str(), "FnOnce" | "FnMut" | "Fn") {
            return None;
        }
        let PathArguments::Parenthesized(args) = &seg.arguments else {
            return None;
        };
        let ret = match &args.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, t) => (**t).clone(),
        };
        found = Some((args.inputs.iter().cloned().collect(), ret));
    }
    found
}

fn classify(ty: &Type) -> Result<Param> {
    if let Some((args, ret)) = closure_sig(ty) {
        for arg in &args {
            if let Type::Reference(r) = arg
                && r.mutability.is_some()
            {
                return Err(Error::new(
                    arg.span(),
                    "a described closure receives copies of its arguments; `&mut` arguments cannot cross the native boundary",
                ));
            }
        }
        return Ok(Param::Closure(args, ret));
    }
    if is_str_ref(ty) {
        return Ok(if is_static_str(ty) {
            Param::StaticStr
        } else {
            Param::Str
        });
    }
    if let Some(t) = into_target(ty) {
        return Ok(Param::ByValue(t));
    }
    if let Some(t) = into_iter_item(ty) {
        return Ok(Param::IntoIter(t));
    }
    if let Type::Reference(r) = ty
        && let Type::Slice(s) = &*r.elem
        && r.mutability.is_none()
        && r.lifetime.as_ref().is_some_and(|l| l.ident == "static")
    {
        return Ok(Param::StaticSlice((*s.elem).clone()));
    }
    if is_static_ref(ty) {
        return Ok(Param::ByValue(ty.clone()));
    }
    if let Type::Reference(r) = ty {
        if let Type::Slice(s) = &*r.elem {
            return Ok(Param::Slice((*s.elem).clone(), r.mutability.is_some()));
        }
        if last_ident(&r.elem).is_some_and(|i| i == "World") {
            return Ok(Param::Ctx(if r.mutability.is_some() {
                Ctx::WorldMut
            } else {
                Ctx::World
            }));
        }
        if r.mutability.is_some() {
            return Ok(Param::InOut((*r.elem).clone()));
        }
        return Ok(Param::ByRef((*r.elem).clone()));
    }
    if let Type::ImplTrait(it) = ty
        && it
            .bounds
            .iter()
            .any(|b| matches!(b, syn::TypeParamBound::Lifetime(_)))
    {
        return Err(Error::new(
            ty.span(),
            "an escaping closure (one the callee keeps) cannot cross the native boundary; mark this item `#[native(skip)]`",
        ));
    }
    if matches!(ty, Type::ImplTrait(_)) {
        return Err(Error::new(
            ty.span(),
            "only `impl Into<T>`, `impl IntoIterator<Item = T>` and non-escaping `impl FnOnce`/`FnMut`/`Fn` parameters can be described",
        ));
    }
    Ok(Param::ByValue(ty.clone()))
}

/// Replaces `Self`, `Self::Assoc` (from the impl's associated types) and
/// every nested `impl Into<T>` with concrete types.
struct ReplaceSelf<'a>(&'a Type, &'a [(Ident, Type)]);

impl VisitMut for ReplaceSelf<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Some(t) = into_target(ty) {
            *ty = t;
            self.visit_type_mut(ty);
            return;
        }
        if let Type::Path(tp) = ty
            && tp.qself.is_none()
        {
            if tp.path.is_ident("Self") {
                *ty = self.0.clone();
                return;
            }
            let segs: Vec<_> = tp.path.segments.iter().collect();
            if segs.len() == 2
                && segs[0].ident == "Self"
                && let Some((_, t)) = self.1.iter().find(|(n, _)| *n == segs[1].ident)
            {
                *ty = t.clone();
                return;
            }
        }
        syn::visit_mut::visit_type_mut(self, ty);
    }
}

fn normalize(ty: &Type) -> Type {
    let placeholder: Type = syn::parse_quote!(Self);
    let mut ty = ty.clone();
    ReplaceSelf(&placeholder, &[]).visit_type_mut(&mut ty);
    ty
}

fn caps_tokens(bits: u8) -> TokenStream {
    let p = p();
    quote!(#p::Caps(#bits))
}

const READ: u8 = 1;
const WRITE: u8 = 2;
const IO: u8 = 4;
const COMMANDS: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recv {
    None,
    Value,
    Ref,
    RefMut,
}

/// Where the receiver of a call comes from.
enum Target {
    /// `<SelfTy>::name` / `<SelfTy as Trait>::name`, receiver decoded from slots.
    Path(TokenStream),
    /// A function next to the thunk, called by its bare name.
    Free,
    /// `commands.name(..)`, or `commands.accessor(acc_args..).name(method_args..)`
    /// for a command sub-handle wrapper.
    Commands(Option<(Ident, usize)>),
    /// A model handle decoded from the receiver slot.
    Handle(Box<Type>),
    /// A prepared local of this model type (an opaque handle to the value).
    Prepared(Box<Type>),
    /// `<Model>::name(..)` returning a prepared local.
    PreparedNew(Box<Type>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RetMode {
    /// Owned value `T` or `&'static str` encoded via `<Ret as ApiValue>::write`.
    Owned,
    /// Borrowed `&str` written directly into a string slot via `NativeAbi::put_str`.
    CopyStr,
    /// Shared reference `&T` cloned into owned `T` inside the receiver borrow.
    CloneRef,
    /// A shared slice projected from a zero-argument method on an opaque receiver.
    BorrowSlice,
}

struct Callable {
    name: String,
    recv: Recv,
    /// Decoded (non-context) params in order: (name, original type).
    params: Vec<(String, Type)>,
    /// Which of `params` the source declares `impl Into<T>`.
    into: Vec<bool>,
    /// Every param in call order.
    call_params: Vec<Param>,
    /// Source name of every param in call order.
    call_names: Vec<String>,
    /// Prechecks evaluated on the decoded arguments.
    checks: Vec<(Expr, Expr)>,
    /// Codecs are checked when a manifest lists the item, not at definition.
    deferred: bool,
    /// Associated const of the fragment that fails when the thunk is used.
    panic_gate: Option<Ident>,
    ret: Type,
    ret_mode: RetMode,
    caps: u8,
    is_const: bool,
    /// The method's one type parameter: the return type of its closure
    /// argument and of the method, fixed by each call site.
    generic: Option<Ident>,
    /// `TypeParamDesc`s of an erased callable's type parameters.
    erased: Vec<TokenStream>,
    /// The erased instantiation's type arguments, spelled at the call.
    turbofish: Option<TokenStream>,
}

impl Callable {
    /// Whether `t` is the method's type parameter.
    fn is_generic(&self, t: &Type) -> bool {
        matches!((&self.generic, t), (Some(g), Type::Path(tp)) if tp.qself.is_none() && tp.path.is_ident(g))
    }
}

/// The one type parameter a method with a closure argument may have: it
/// must be unbounded and be the method's return type.
fn closure_generic(sig: &syn::Signature) -> Result<Option<Ident>> {
    let generic_error = || {
        Error::new(
            sig.generics.span(),
            "generic functions have no single native thunk; mark them `#[native(skip)]`",
        )
    };
    if sig.generics.params.is_empty() {
        return Ok(None);
    }
    let mut types = sig.generics.params.iter().filter_map(|p| match p {
        syn::GenericParam::Type(t) => Some(t),
        _ => None,
    });
    let (Some(param), None) = (types.next(), types.next()) else {
        return Err(generic_error());
    };
    let only_lifetimes = sig.generics.params.iter().all(|p| {
        matches!(
            p,
            syn::GenericParam::Type(_) | syn::GenericParam::Lifetime(_)
        )
    });
    let ident = &param.ident;
    let returns_it = matches!(&sig.output, ReturnType::Type(_, t) if matches!(&**t, Type::Path(tp) if tp.path.is_ident(ident)));
    let closure_returns_it = sig.inputs.iter().any(|a| match a {
        FnArg::Typed(pt) => closure_sig(&pt.ty)
            .is_some_and(|(_, r)| matches!(r, Type::Path(tp) if tp.path.is_ident(ident))),
        FnArg::Receiver(_) => false,
    });
    if !only_lifetimes
        || !param.bounds.is_empty()
        || sig.generics.where_clause.is_some()
        || !returns_it
        || !closure_returns_it
    {
        return Err(generic_error());
    }
    Ok(Some(ident.clone()))
}

fn analyze_sig(
    sig: &syn::Signature,
    self_ty: Option<&Type>,
    assoc: &[(Ident, Type)],
    extra_caps: u8,
) -> Result<Callable> {
    let mut desugared = sig.clone();
    desugar_into_iter_generics(&mut desugared);
    let sig = &desugared;
    let generic = closure_generic(sig)?;
    let declared_into: Vec<bool> = sig
        .inputs
        .iter()
        .map(|a| matches!(a, FnArg::Typed(pt) if into_target(&pt.ty).is_some()))
        .collect();
    let mut sig = sig.clone();
    let placeholder: Type = syn::parse_quote!(Self);
    ReplaceSelf(self_ty.unwrap_or(&placeholder), assoc).visit_signature_mut(&mut sig);
    let mut recv = Recv::None;
    let mut params = Vec::new();
    let mut into = Vec::new();
    let mut call_params = Vec::new();
    let mut call_names = Vec::new();
    let mut caps = extra_caps;
    for (i, arg) in sig.inputs.iter().enumerate() {
        match arg {
            FnArg::Receiver(r) => {
                recv = match (&r.reference, r.mutability) {
                    (None, _) => Recv::Value,
                    (Some(_), None) => Recv::Ref,
                    (Some(_), Some(_)) => Recv::RefMut,
                };
            }
            FnArg::Typed(pt) => {
                let name = match &*pt.pat {
                    Pat::Ident(pi) => pi.ident.to_string().trim_start_matches('_').to_string(),
                    _ => format!("arg{i}"),
                };
                let param = classify(&pt.ty)?;
                match &param {
                    Param::Ctx(Ctx::World) => caps |= READ,
                    Param::Ctx(Ctx::WorldMut) => caps |= READ | WRITE,
                    _ => {
                        params.push((name.clone(), (*pt.ty).clone()));
                        into.push(declared_into[i]);
                    }
                }
                call_params.push(param);
                call_names.push(name);
            }
        }
    }
    let closures = call_params
        .iter()
        .filter(|p| matches!(p, Param::Closure(..)))
        .count();
    if closures > 1 || (closures == 1 && call_params.iter().any(|p| matches!(p, Param::Ctx(_)))) {
        return Err(Error::new(
            sig.inputs.span(),
            "a described function takes at most one closure and no `World` parameter beside it",
        ));
    }
    let raw_ret = match &sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, t) => (**t).clone(),
    };
    let (ret, ret_mode) = match &raw_ret {
        Type::ImplTrait(_) => {
            return Err(Error::new(
                raw_ret.span(),
                "native thunks return owned values; mark this item `#[native(skip)]`",
            ));
        }
        Type::Reference(_) if is_static_str(&raw_ret) => (raw_ret, RetMode::Owned),
        Type::Reference(r) if r.mutability.is_none() && is_str_ref(&raw_ret) => {
            if closures > 0 {
                return Err(Error::new(
                    raw_ret.span(),
                    "a described function with a closure argument cannot return a borrowed `&str`",
                ));
            }
            (raw_ret, RetMode::CopyStr)
        }
        Type::Reference(r)
            if r.mutability.is_none()
                && matches!(&*r.elem, Type::Slice(_))
                && recv == Recv::Ref
                && call_params.is_empty() =>
        {
            (raw_ret, RetMode::BorrowSlice)
        }
        Type::Reference(r) if r.mutability.is_none() && !matches!(&*r.elem, Type::Slice(_)) => {
            ((*r.elem).clone(), RetMode::CloneRef)
        }
        Type::Reference(_) => {
            return Err(Error::new(
                raw_ret.span(),
                "native thunks return owned values; mark this item `#[native(skip)]`",
            ));
        }
        _ => (raw_ret, RetMode::Owned),
    };
    Ok(Callable {
        name: sig.ident.to_string(),
        recv,
        params,
        into,
        call_params,
        call_names,
        checks: Vec::new(),
        deferred: false,
        panic_gate: None,
        ret,
        ret_mode,
        caps,
        is_const: sig.constness.is_some(),
        generic,
        erased: Vec::new(),
        turbofish: None,
    })
}

/// Slot codec path of `t`: `<T as ApiValue>` directly, or, for items that
/// are described only when a manifest lists them, the deferred
/// `<Defer<__G, T> as Deferred>` whose bound is checked at that point.
fn codec(t: &Type, deferred: bool) -> TokenStream {
    let p = p();
    if deferred {
        quote!(<#p::__private::Defer<__G, #t> as #p::__private::Deferred>)
    } else {
        quote!(<#t as #p::ApiValue>)
    }
}

fn slots_of(t: &Type, deferred: bool) -> TokenStream {
    let p = p();
    if deferred {
        quote!(<#p::__private::Defer<__G, #t> as #p::__private::Deferred>::SLOTS)
    } else {
        quote!(<#t as #p::ApiType>::SLOTS)
    }
}

fn ty_ref_of(t: &Type, deferred: bool) -> Result<TokenStream> {
    let p = p();
    if !deferred || is_str_ref(t) || is_static_ref(t) {
        return ty_ref(t);
    }
    if let Type::Reference(r) = t {
        let inner = ty_ref_of(&r.elem, deferred)?;
        return Ok(if r.mutability.is_some() {
            quote!(#p::TyRef::RefMut(&#inner))
        } else {
            quote!(#p::TyRef::Ref(&#inner))
        });
    }
    if let Some(inner) = into_target(t) {
        return ty_ref_of(&inner, deferred);
    }
    if let Some(item) = into_iter_item(t) {
        let inner = ty_ref_of(&item, deferred)?;
        return Ok(quote!(#p::TyRef::IntoIter(&#inner)));
    }
    Ok(quote!(<#p::__private::Defer<__G, #t> as #p::__private::Deferred>::TY))
}

fn fn_desc(c: &Callable) -> Result<TokenStream> {
    let p = p();
    let name = &c.name;
    let recv = match c.recv {
        Recv::None => quote!(None),
        Recv::Value => quote!(Value),
        Recv::Ref => quote!(Ref),
        Recv::RefMut => quote!(RefMut),
    };
    let params = c
        .params
        .iter()
        .zip(c.into.iter().chain(std::iter::repeat(&false)))
        .map(|((n, t), into)| {
            let mut tr = desc_ty_ref(c, t)?;
            if *into {
                tr = quote!(#p::TyRef::Into(&#tr));
            }
            Ok(quote!(#p::ParamDesc { name: #n, ty: #tr }))
        })
        .collect::<Result<Vec<_>>>()?;
    let ret = desc_ty_ref(c, &c.ret)?;
    let caps = caps_tokens(c.caps);
    let is_const = c.is_const;
    let erased = &c.erased;
    Ok(quote!(#p::FnDesc {
        name: #name,
        receiver: #p::Receiver::#recv,
        params: &[#(#params),*],
        ret: #ret,
        caps: #caps,
        is_const: #is_const,
        erased: &[#(#erased),*],
    }))
}

/// Described type of a parameter or result of `c`: closures and the
/// method's type parameter included.
fn desc_ty_ref(c: &Callable, t: &Type) -> Result<TokenStream> {
    let p = p();
    if c.is_generic(t) {
        return Ok(quote!(#p::TyRef::Generic(0)));
    }
    if let Some((args, ret)) = closure_sig(t) {
        let args = args
            .iter()
            .map(|a| ty_ref_of(a, c.deferred))
            .collect::<Result<Vec<_>>>()?;
        let ret = desc_ty_ref(c, &ret)?;
        return Ok(quote!(#p::TyRef::Closure(&[#(#args),*], &#ret)));
    }
    ty_ref_of(t, c.deferred)
}

/// Encodes a closure's arguments, calls the bytecode closure in callable
/// slots `__c{index}` and decodes its result. A trap is kept in
/// `__trap` and stops later calls; the thunk returns it after the call.
/// For the method's type parameter the closure returns `()` and its result
/// slots go straight to the thunk's results from `out_at`.
fn closure_arg(
    c: &Callable,
    index: usize,
    args: &[Type],
    ret: &Type,
    out_at: &TokenStream,
) -> TokenStream {
    let p = p();
    let d = c.deferred;
    let callable = format_ident!("__c{}", index);
    let mut names = Vec::new();
    let mut tys = Vec::new();
    let mut encode = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        let name = format_ident!("__a{}", i);
        let overflow = quote! {
            return Err(__A::trap(#p::NativeTrap::SlotCount {
                expected: #p::__CLOSURE_SLOTS,
                got: __n + 1,
            }));
        };
        if is_str_ref(arg) {
            encode.push(quote! {
                if __n >= #p::__CLOSURE_SLOTS { #overflow }
                __buf[__n] = __A::put_str(__cx, #name)?;
                __n += 1;
            });
        } else {
            let (inner, value) = match arg {
                Type::Reference(r) => {
                    let inner = (*r.elem).clone();
                    let value = if d {
                        let cd = codec(&inner, d);
                        quote!(#cd::clone_value(#name))
                    } else {
                        quote!(::core::clone::Clone::clone(#name))
                    };
                    (inner, value)
                }
                _ => (arg.clone(), quote!(#name)),
            };
            let (cd, sl) = (codec(&inner, d), slots_of(&inner, d));
            encode.push(quote! {
                if __n + #sl > #p::__CLOSURE_SLOTS { #overflow }
                #cd::write::<__A>(#value, __cx, &mut __buf[__n..__n + #sl])?;
                __n += #sl;
            });
        }
        names.push(name);
        tys.push(arg.clone());
    }
    let (rust_ret, run, fallback) = if c.is_generic(ret) {
        (
            quote!(()),
            quote! {
                __A::call(__cx, &#callable, &__buf[..__n], &mut __out[#out_at..])?;
                Ok(())
            },
            quote!(()),
        )
    } else {
        let (cd, sl) = (codec(ret, d), slots_of(ret, d));
        (
            quote!(#ret),
            quote! {
                let mut __rbuf = [<__A::Slot as ::core::default::Default>::default(); #p::__CLOSURE_SLOTS];
                if #sl > #p::__CLOSURE_SLOTS {
                    return Err(__A::trap(#p::NativeTrap::SlotCount {
                        expected: #p::__CLOSURE_SLOTS,
                        got: #sl,
                    }));
                }
                __A::call(__cx, &#callable, &__buf[..__n], &mut __rbuf[..#sl])?;
                #cd::read::<__A>(__cx, &__rbuf[..#sl], 0)
            },
            quote!(::core::default::Default::default()),
        )
    };
    quote! {
        |#(#names: #tys),*| -> #rust_ret {
            if __trap.is_some() {
                return #fallback;
            }
            let __res = (|| -> #p::__private::Result<#rust_ret, __A::Trap> {
                #[allow(unused_mut)]
                let mut __buf = [<__A::Slot as ::core::default::Default>::default(); #p::__CLOSURE_SLOTS];
                #[allow(unused_mut)]
                let mut __n = 0usize;
                #(#encode)*
                #run
            })();
            match __res {
                Ok(__v) => __v,
                Err(__e) => {
                    __trap = ::core::option::Option::Some(__e);
                    #fallback
                }
            }
        }
    }
}

/// Body of a thunk calling `c` through `target`.
fn thunk_body(c: &Callable, target: &Target, self_ty: Option<&Type>) -> Result<TokenStream> {
    let p = p();
    let d = c.deferred;
    let mut decode = Vec::new();
    let mut arg_slots = vec![quote!(0usize)];
    let recv_ty: Option<Type> = match target {
        Target::Handle(h) => Some((**h).clone()),
        _ => self_ty.cloned(),
    };
    if c.ret_mode == RetMode::BorrowSlice {
        let (Target::Path(path), Some(owner), Type::Reference(reference)) =
            (target, self_ty, &c.ret)
        else {
            return Err(Error::new(
                c.ret.span(),
                "a slice result needs a shared native receiver",
            ));
        };
        let Type::Slice(slice) = &*reference.elem else {
            unreachable!()
        };
        let item = &slice.elem;
        let method = format_ident!("{}", c.name);
        return Ok(quote! {
            #p::__check_slots!(__A, __args => 1usize, __out => 2usize);
            struct __Source;
            impl #p::__SliceSource for __Source {
                type Owner = #owner;
                type Item = #item;
                fn items(owner: &Self::Owner) -> &[Self::Item] {
                    #path::#method(owner)
                }
            }
            __out.copy_from_slice(&__A::borrow_slice::<__Source>(__cx, __args[0])?);
            Ok(())
        });
    }
    let decoded_recv =
        matches!(target, Target::Path(_) | Target::Handle(_)) && c.recv != Recv::None;
    // Statements after the call: `&mut [T]` write-backs.
    let mut after_call: Vec<TokenStream> = Vec::new();
    // A `&self` / `&mut self` receiver the call borrows where it lives
    // (`ApiValue::__with_ref` / `__with_mut`), when nothing else in the call
    // needs the context and no check reads the receiver first.
    // With a closure argument, the borrow lends the call a context too
    // (`__with_ref_cx` / `__with_mut_cx`).
    let has_closure = c
        .call_params
        .iter()
        .any(|p| matches!(p, Param::Closure(..)));
    let borrowed = decoded_recv
        && !d
        && c.checks.is_empty()
        && matches!(target, Target::Path(_))
        && matches!(c.recv, Recv::Ref | Recv::RefMut)
        && c.call_params.iter().all(|p| !matches!(p, Param::Ctx(_)));
    if borrowed {
        let st = recv_ty.as_ref().expect("receiver type");
        let sl = slots_of(st, d);
        arg_slots.push(sl.clone());
        decode.push(quote! {
            let __recv_at = __at;
            __at += #sl;
        });
    } else if decoded_recv {
        let st = recv_ty.as_ref().expect("receiver type");
        let (cd, sl) = (codec(st, d), slots_of(st, d));
        arg_slots.push(sl.clone());
        if c.recv == Recv::Ref && !d && matches!(target, Target::Path(_)) {
            decode.push(quote! {
                let __recv: #p::__Lent<#st> = #cd::__lend::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                __at += #sl;
            });
        } else {
            decode.push(quote! {
                #[allow(unused_mut)]
                let mut __recv: #st = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                __at += #sl;
            });
        }
    }
    if let Target::Prepared(raw) = target {
        arg_slots.push(quote!(1usize));
        decode.push(quote! {
            #[allow(unused_mut)]
            let mut __recv: #raw = <#p::__private::Defer<__G, #raw> as #p::__private::DeferredHandle>::get::<__A>(__cx, __args[__at])?;
            __at += 1;
        });
    }
    if let Target::Handle(_) = target {
        let write = c.recv == Recv::RefMut;
        decode.push(quote! {
            if !::mirui::core::model::ModelHandle::ready(&__recv, #write) {
                return Err(__A::trap(#p::NativeTrap::InvalidHandle));
            }
        });
    }
    let write_recv = decoded_recv && c.recv == Recv::RefMut && matches!(target, Target::Path(_));
    let out_recv = if write_recv {
        slots_of(recv_ty.as_ref().expect("receiver type"), d)
    } else if let (Target::Prepared(_), Recv::RefMut) = (target, c.recv) {
        quote!(1usize)
    } else {
        quote!(0usize)
    };
    if has_closure && matches!(target, Target::Commands(_) | Target::PreparedNew(_)) {
        return Err(Error::new(
            format_ident!("{}", c.name).span(),
            "closure arguments are described only for methods and free functions",
        ));
    }
    let mut call_args = Vec::new();
    // The updated values of `&mut T` parameters, written after the result.
    let mut in_out_slots = Vec::new();
    let mut in_out_writes = Vec::new();
    for (i, param) in c.call_params.iter().enumerate() {
        let var = format_ident!("__p{}", i);
        match param {
            Param::InOut(t) => {
                if d {
                    return Err(Error::new(
                        t.span(),
                        "`&mut` parameters are described only for non-generic callables",
                    ));
                }
                let (cd, sl) = (codec(t, d), slots_of(t, d));
                arg_slots.push(sl.clone());
                decode.push(quote! {
                    let mut #var: #t = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                call_args.push(quote!(&mut #var));
                in_out_writes.push(quote! {
                    #cd::write::<__A>(#var, __cx, &mut __out[__o..__o + #sl])?;
                    __o += #sl;
                });
                in_out_slots.push(sl);
            }
            Param::Ctx(Ctx::World) => {
                call_args.push(quote!(__A::world(__cx)?));
            }
            Param::Ctx(Ctx::WorldMut) => {
                call_args.push(quote!(__A::world_mut(__cx)?));
            }
            Param::Str => {
                arg_slots.push(quote!(1usize));
                decode.push(quote! {
                    let #var: ::mirui::__alloc::string::String =
                        __A::lend_str(__cx, __args[__at])?;
                    __at += 1;
                });
                call_args.push(quote!(&#var));
                after_call.push(quote!(__A::recycle_str(__cx, #var);));
            }
            Param::StaticStr => {
                arg_slots.push(quote!(1usize));
                decode.push(quote! {
                    let #var: &'static str = __A::get_static_str(__cx, __args[__at], __at)?;
                    __at += 1;
                });
                call_args.push(quote!(#var));
            }
            Param::IntoIter(t) => {
                if d {
                    return Err(Error::new(
                        t.span(),
                        "`impl IntoIterator` parameters are described only for non-generic callables",
                    ));
                }
                arg_slots.push(quote!(2usize));
                decode.push(quote! {
                    let #var: ::mirui::__alloc::vec::Vec<#t> =
                        #p::__private::read_slice::<__A, #t>(__cx, &__args[__at..__at + 2], __at)?;
                    __at += 2;
                });
                call_args.push(quote!(#var));
            }
            Param::Slice(t, write) => {
                if d {
                    return Err(Error::new(
                        t.span(),
                        "slice parameters are described only for non-generic callables",
                    ));
                }
                arg_slots.push(quote!(2usize));
                let at = format_ident!("__p{}_at", i);
                decode.push(quote! {
                    let #at = __at;
                    #[allow(unused_mut)]
                    let mut #var: ::mirui::__alloc::vec::Vec<#t> =
                        #p::__private::read_slice::<__A, #t>(__cx, &__args[__at..__at + 2], __at)?;
                    __at += 2;
                });
                if *write {
                    call_args.push(quote!(&mut #var[..]));
                    after_call.push(quote! {
                        #p::__private::write_slice::<__A, #t>(__cx, &__args[#at..#at + 2], #var)?;
                    });
                } else {
                    call_args.push(quote!(&#var[..]));
                }
            }
            Param::StaticSlice(t) => {
                if d {
                    return Err(Error::new(
                        t.span(),
                        "slice parameters are described only for non-generic callables",
                    ));
                }
                arg_slots.push(quote!(2usize));
                decode.push(quote! {
                    let #var: &'static [#t] =
                        #p::__private::read_static_slice::<__A, #t>(__cx, &__args[__at..__at + 2], __at)?;
                    __at += 2;
                });
                call_args.push(quote!(#var));
            }
            Param::ByRef(t) if !d => {
                let (cd, sl) = (codec(t, d), slots_of(t, d));
                arg_slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #p::__Lent<#t> = #cd::__lend::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                call_args.push(quote!(&*#var));
            }
            Param::ByRef(t) | Param::ByValue(t) => {
                let (cd, sl) = (codec(t, d), slots_of(t, d));
                arg_slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #t = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                if matches!(param, Param::ByRef(_)) {
                    call_args.push(quote!(&#var));
                } else {
                    call_args.push(quote!(#var));
                }
            }
            Param::Closure(args, ret) => {
                let callable = format_ident!("__c{}", i);
                arg_slots.push(quote!(2usize));
                decode.push(quote! {
                    let #callable = [__args[__at], __args[__at + 1]];
                    __at += 2;
                });
                // Under `__with_mut_cx`, `__out` is the slots past the
                // receiver's.
                let out_at = if borrowed && c.recv == Recv::RefMut {
                    quote!(0usize)
                } else {
                    out_recv.clone()
                };
                call_args.push(closure_arg(c, i, args, ret, &out_at));
            }
        }
    }
    let give_back = quote!(#(#after_call)*);
    let checks = precheck_tokens(c, target)?;
    let name = format_ident!("{}", c.name);
    let ret = &c.ret;
    let wrap_ret = |expr: TokenStream| -> TokenStream {
        match c.ret_mode {
            RetMode::BorrowSlice => unreachable!(),
            RetMode::Owned => expr,
            RetMode::CopyStr => quote!(__A::put_str(__cx, #expr)?),
            RetMode::CloneRef => {
                if d {
                    let cd = codec(ret, d);
                    quote!(#cd::clone_value(#expr))
                } else {
                    quote!(::core::clone::Clone::clone(#expr))
                }
            }
        }
    };
    let call = match target {
        Target::Path(path) if borrowed => {
            let st = recv_ty.as_ref().expect("receiver type");
            let (cd, sl) = (codec(st, d), slots_of(st, d));
            let all = core::iter::once(quote!(__recv)).chain(call_args);
            let raw = quote!(#path::#name(#(#all),*));
            let args = quote!(&__args[__recv_at..__recv_at + #sl]);
            if has_closure && c.recv == Recv::RefMut {
                // A generic result's closure writes past the receiver slots,
                // which `__with_mut_cx` holds.
                let inner = wrap_ret(raw);
                quote! {
                    {
                        let (__recv_out, __out) = __out.split_at_mut(#sl);
                        #cd::__with_mut_cx::<__A, _>(__cx, #args, __recv_at, __recv_out, |__recv, __cx| {
                            #inner
                        })?
                    }
                }
            } else if has_closure {
                let inner = wrap_ret(raw);
                quote! {
                    #cd::__with_ref_cx::<__A, _>(__cx, #args, __recv_at, |__recv, __cx| {
                        #inner
                    })?
                }
            } else if c.ret_mode == RetMode::CopyStr && c.recv == Recv::RefMut {
                quote! {
                    {
                        let (__recv_out, _) = __out.split_at_mut(#sl);
                        #cd::__with_mut_cx::<__A, _>(__cx, #args, __recv_at, __recv_out, |__recv, __cx| {
                            __A::put_str(__cx, #raw)
                        })??
                    }
                }
            } else if c.ret_mode == RetMode::CopyStr {
                quote! {
                    #cd::__with_ref_cx::<__A, _>(__cx, #args, __recv_at, |__recv, __cx| {
                        __A::put_str(__cx, #raw)
                    })??
                }
            } else if c.recv == Recv::RefMut {
                let inner = wrap_ret(raw);
                quote! {
                    #cd::__with_mut::<__A, _>(__cx, #args, __recv_at, &mut __out[..#sl], |__recv| {
                        #inner
                    })?
                }
            } else {
                let inner = wrap_ret(raw);
                quote! {
                    #cd::__with_ref::<__A, _>(__cx, #args, __recv_at, |__recv| {
                        #inner
                    })?
                }
            }
        }
        Target::Path(path) => {
            let recv = match c.recv {
                Recv::None => None,
                Recv::Value => Some(quote!(__recv)),
                // A lent receiver derefs to the object.
                Recv::Ref if !d => Some(quote!(&*__recv)),
                Recv::Ref => Some(quote!(&__recv)),
                Recv::RefMut => Some(quote!(&mut __recv)),
            };
            let all = recv.into_iter().chain(call_args);
            wrap_ret(quote!(#path::#name(#(#all),*)))
        }
        Target::Handle(_) | Target::Prepared(_) => wrap_ret(quote!(__recv.#name(#(#call_args),*))),
        Target::PreparedNew(raw) => quote!(<#raw>::#name(#(#call_args),*)),
        Target::Free => {
            let turbofish = c.turbofish.as_ref().map(|args| quote!(::<#args>));
            wrap_ret(quote!(#name #turbofish(#(#call_args),*)))
        }
        Target::Commands(None) => wrap_ret(quote!(__A::commands(__cx)?.#name(#(#call_args),*))),
        Target::Commands(Some((accessor, acc_count))) => {
            let (acc_args, method_args) = call_args.split_at(*acc_count);
            wrap_ret(
                quote!(__A::commands(__cx)?.#accessor(#(#acc_args),*).#name(#(#method_args),*)),
            )
        }
    };
    let write_back = if write_recv && borrowed {
        // `__with_mut` wrote the receiver slots.
        let sl = slots_of(recv_ty.as_ref().expect("receiver type"), d);
        quote!(__o = #sl;)
    } else if write_recv {
        let st = recv_ty.as_ref().expect("receiver type");
        let (cd, sl) = (codec(st, d), slots_of(st, d));
        quote! {
            #cd::write::<__A>(__recv, __cx, &mut __out[..#sl])?;
            __o = #sl;
        }
    } else if let (Target::Prepared(raw), Recv::RefMut) = (target, c.recv) {
        quote! {
            __out[0] = __A::put_handle::<#raw>(__cx, __recv)?;
            __o = 1;
        }
    } else {
        quote!()
    };
    let gate = c.panic_gate.as_ref().map(|g| quote!(let () = Self::#g;));
    if !in_out_slots.is_empty() && (matches!(target, Target::PreparedNew(_)) || c.is_generic(ret)) {
        return Err(Error::new(
            format_ident!("{}", c.name).span(),
            "`&mut` parameters are described only for callables with a concrete result",
        ));
    }
    if let Target::PreparedNew(raw) = target {
        // The constructed value becomes a prepared local.
        return Ok(quote! {
            #gate
            #p::__check_slots!(__A, __args => #(#arg_slots)+*, __out => 1);
            #[allow(unused_mut, unused_variables, unused_assignments)]
            let mut __at = 0usize;
            #(#decode)*
            #checks
            let __r: #raw = #call;
            #give_back
            __out[0] = __A::put_handle::<#raw>(__cx, __r)?;
            Ok(())
        });
    }
    let (trap_slot, trap_check) = if has_closure {
        (
            quote!(let mut __trap: ::core::option::Option<__A::Trap> = ::core::option::Option::None;),
            quote! {
                if let ::core::option::Option::Some(__e) = __trap {
                    return Err(__e);
                }
            },
        )
    } else {
        (quote!(), quote!())
    };
    if c.is_generic(ret) {
        // The closure wrote the result slots, sized by the call site.
        return Ok(quote! {
            #gate
            #p::__check_slots!(__A, __args => #(#arg_slots)+*);
            if __out.len() < #out_recv {
                return Err(__A::trap(#p::NativeTrap::SlotCount {
                    expected: #out_recv,
                    got: __out.len(),
                }));
            }
            #[allow(unused_mut, unused_variables, unused_assignments)]
            let mut __at = 0usize;
            #(#decode)*
            #checks
            #trap_slot
            let () = #call;
            #give_back
            #trap_check
            #[allow(unused_mut, unused_assignments)]
            let mut __o = 0usize;
            #write_back
            Ok(())
        });
    }
    if c.ret_mode == RetMode::CopyStr {
        let in_out = if in_out_writes.is_empty() {
            quote!()
        } else {
            quote! {
                __o += 1usize;
                #(#in_out_writes)*
            }
        };
        return Ok(quote! {
            #gate
            #p::__check_slots!(
                __A,
                __args => #(#arg_slots)+*,
                __out => #out_recv + 1usize #(+ #in_out_slots)*,
            );
            #[allow(unused_mut, unused_variables, unused_assignments)]
            let mut __at = 0usize;
            #(#decode)*
            #checks
            #trap_slot
            let __r: __A::Slot = #call;
            #give_back
            #trap_check
            #[allow(unused_mut, unused_assignments)]
            let mut __o = 0usize;
            #write_back
            __out[__o] = __r;
            #in_out
            Ok(())
        });
    }
    let (ret_cd, ret_sl) = (codec(ret, d), slots_of(ret, d));
    let in_out = if in_out_writes.is_empty() {
        quote!()
    } else {
        quote! {
            __o += #ret_sl;
            #(#in_out_writes)*
        }
    };
    Ok(quote! {
        #gate
        #p::__check_slots!(
            __A,
            __args => #(#arg_slots)+*,
            __out => #out_recv + #ret_sl #(+ #in_out_slots)*,
        );
        #[allow(unused_mut, unused_variables, unused_assignments)]
        let mut __at = 0usize;
        #(#decode)*
        #checks
        #trap_slot
        let __r: #ret = #call;
        #give_back
        #trap_check
        #[allow(unused_mut, unused_assignments)]
        let mut __o = 0usize;
        #write_back
        #ret_cd::write::<__A>(__r, __cx, &mut __out[__o..__o + #ret_sl])?;
        #in_out
        Ok(())
    })
}

/// Rewrites a check expression over the decoded thunk variables.
struct CheckVars<'a> {
    names: &'a [String],
    /// The params that are the World context rather than decoded arguments.
    world: Vec<bool>,
    recv: Option<TokenStream>,
    error: Option<Error>,
}

impl VisitMut for CheckVars<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Path(ep) = expr
            && ep.qself.is_none()
            && let Some(ident) = ep.path.get_ident()
        {
            if ident == "self" {
                match &self.recv {
                    Some(r) => *expr = syn::parse_quote!((#r)),
                    None => {
                        self.error = Some(Error::new(
                            ident.span(),
                            "this check has no receiver to refer to",
                        ));
                    }
                }
                return;
            }
            if let Some(i) = self.names.iter().position(|n| ident == n) {
                // A check reads the World context through a shared borrow
                // that ends before the call.
                *expr = if self.world[i] {
                    syn::parse_quote!((__A::world(__cx)?))
                } else {
                    let var = format_ident!("__p{}", i);
                    syn::parse_quote!(#var)
                };
                return;
            }
        }
        syn::visit_mut::visit_expr_mut(self, expr);
    }
}

fn precheck_tokens(c: &Callable, target: &Target) -> Result<TokenStream> {
    let p = p();
    let recv = match target {
        Target::Path(_) | Target::Prepared(_) if c.recv != Recv::None => Some(quote!(__recv)),
        Target::Handle(_) => Some(quote!(*__data)),
        _ => None,
    };
    let mut out = Vec::new();
    for (cond, trap) in &c.checks {
        let mut cond = cond.clone();
        let mut vars = CheckVars {
            names: &c.call_names,
            world: c
                .call_params
                .iter()
                .map(|p| matches!(p, Param::Ctx(_)))
                .collect(),
            recv: recv.clone(),
            error: None,
        };
        vars.visit_expr_mut(&mut cond);
        if let Some(e) = vars.error {
            return Err(e);
        }
        let cond = if let Target::Handle(_) = target {
            quote!(::mirui::core::model::ModelHandle::read(&__recv, |__data| #cond))
        } else {
            quote!(#cond)
        };
        out.push(quote! {
            if !(#cond) {
                return Err(__A::trap(#p::NativeTrap::#trap));
            }
        });
    }
    Ok(quote!(#(#out)*))
}

fn thunk_fn(ident: &Ident, body: TokenStream) -> TokenStream {
    let p = p();
    quote! {
        #[allow(non_snake_case, clippy::all, unused_braces)]
        fn #ident<__A: #p::NativeAbi>(
            __cx: &mut __A::Cx<'_>,
            __args: &[__A::Slot],
            __out: &mut [__A::Slot],
        ) -> ::core::result::Result<(), __A::Trap> {
            #body
        }
    }
}

/// Emits a marker struct implementing `NativeFragment`.
fn fragment(
    marker: &Ident,
    generics: &syn::Generics,
    desc_ty: TokenStream,
    desc: TokenStream,
    thunks: Vec<(Ident, TokenStream)>,
) -> TokenStream {
    fragment_with(
        marker,
        generics,
        desc_ty,
        desc,
        thunks,
        TokenStream::new(),
        &[],
    )
}

/// [`fragment`] with extra items in the `NativeThunks` impl.
fn fragment_with(
    marker: &Ident,
    generics: &syn::Generics,
    desc_ty: TokenStream,
    desc: TokenStream,
    thunks: Vec<(Ident, TokenStream)>,
    extra: TokenStream,
    presence: &[TokenStream],
) -> TokenStream {
    let p = p();
    let type_params: Vec<_> = generics.type_params().map(|t| t.ident.clone()).collect();
    let phantom = if type_params.is_empty() {
        quote!(())
    } else {
        quote!(::core::marker::PhantomData<fn() -> (#(#type_params,)*)>)
    };
    let (impl_g, ty_g, where_g) = generics.split_for_impl();
    let mut abi_generics = generics.clone();
    abi_generics
        .params
        .push(syn::parse_quote!(__A: #p::NativeAbi));
    let (abi_impl, _, _) = abi_generics.split_for_impl();
    // Compile out a conditional operation and its table entry together.
    let thunk_items = thunks.iter().enumerate().map(|(i, (ident, body))| {
        let gate = presence.get(i);
        let item = thunk_fn(ident, body.clone());
        quote!(#gate #item)
    });
    let thunk_refs = thunks.iter().enumerate().map(|(i, (ident, _))| {
        let gate = presence.get(i);
        quote!(#gate (Self::#ident::<__A> as #p::Thunk<__A>))
    });
    quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        pub struct #marker #impl_g (#phantom) #where_g;

        #[allow(non_snake_case)]
        impl #impl_g #marker #ty_g #where_g {
            #(#thunk_items)*
        }

        impl #impl_g #p::NativeFragment for #marker #ty_g #where_g {
            type Desc = #desc_ty;
            const DESC: Self::Desc = #desc;
        }

        impl #abi_impl #p::__private::NativeThunks<__A> for #marker #ty_g #where_g {
            const THUNKS: &'static [#p::Thunk<__A>] = &[#(#thunk_refs),*];
            #extra
        }
    }
}

/// Generics without lifetimes, with `ApiValue + Clone + 'static` added to
/// every type parameter.
/// What a type argument of parameter `param` must be, from the bounds
/// on it: a model for `Model` / `ModelHandle`, else a plain value that
/// compares (`PartialEq`, `Eq`) or orders (`PartialOrd`, `Ord`) when the
/// bounds ask.
fn param_kind(generics: &syn::Generics, param: &Ident) -> TokenStream {
    let p = p();
    let mut bounds: Vec<&syn::TypeParamBound> = generics
        .type_params()
        .filter(|t| t.ident == *param)
        .flat_map(|t| t.bounds.iter())
        .collect();
    if let Some(w) = &generics.where_clause {
        for pred in &w.predicates {
            if let syn::WherePredicate::Type(t) = pred
                && matches!(&t.bounded_ty, Type::Path(tp) if tp.path.is_ident(param))
            {
                bounds.extend(t.bounds.iter());
            }
        }
    }
    let names: Vec<String> = bounds
        .iter()
        .filter_map(|b| match b {
            syn::TypeParamBound::Trait(t) => t.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        })
        .collect();
    let has = |list: &[&str]| names.iter().any(|n| list.contains(&n.as_str()));
    if has(&["Model", "ModelHandle"]) {
        return quote!(#p::ParamKind::Model);
    }
    let eq = has(&["PartialEq", "Eq", "PartialOrd", "Ord"]);
    let ord = has(&["PartialOrd", "Ord"]);
    quote!(#p::ParamKind::Value { eq: #eq, ord: #ord })
}

fn fragment_generics(generics: &syn::Generics) -> syn::Generics {
    fragment_generics_with(generics, |_| true)
}

/// [`fragment_generics`] where a type parameter for which `crosses` is
/// false (it only names `Self`'s type, like a widget marker) needs
/// `ApiType + 'static` alone.
fn fragment_generics_with(
    generics: &syn::Generics,
    crosses: impl Fn(&Ident) -> bool,
) -> syn::Generics {
    let p = p();
    let mut g = generics.clone();
    g.params = g
        .params
        .into_iter()
        .filter(|param| !matches!(param, syn::GenericParam::Lifetime(_)))
        .collect();
    for param in g.type_params_mut() {
        if crosses(&param.ident) {
            param.bounds.push(syn::parse_quote!(#p::ApiValue));
            param.bounds.push(syn::parse_quote!(::core::clone::Clone));
        } else {
            param.bounds.push(syn::parse_quote!(#p::ApiType));
        }
        param.bounds.push(syn::parse_quote!('static));
    }
    if let Some(w) = &mut g.where_clause {
        w.predicates = w
            .predicates
            .iter()
            .filter(|pred| !matches!(pred, syn::WherePredicate::Lifetime(_)))
            .cloned()
            .collect();
    }
    g
}

/// Type parameters a signature uses outside the self type's arguments.
struct ParamUse<'a> {
    self_ident: &'a Ident,
    params: Vec<Ident>,
    used: Vec<Ident>,
}

impl<'ast> syn::visit::Visit<'ast> for ParamUse<'_> {
    fn visit_type_path(&mut self, tp: &'ast syn::TypePath) {
        if tp.qself.is_none() {
            if let Some(ident) = tp.path.get_ident()
                && self.params.contains(ident)
            {
                self.used.push(ident.clone());
                return;
            }
            if tp
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == *self.self_ident)
            {
                return;
            }
        }
        syn::visit::visit_type_path(self, tp);
    }
}

fn strip_native_attrs(attrs: &mut Vec<Attribute>) -> Result<Args> {
    let mut args = Args::default();
    let mut keep = Vec::new();
    for attr in attrs.drain(..) {
        if attr.path().is_ident("native") {
            let tokens = match &attr.meta {
                syn::Meta::Path(_) => TokenStream::new(),
                syn::Meta::List(list) => list.tokens.clone(),
                syn::Meta::NameValue(nv) => {
                    return Err(Error::new(nv.span(), "use `#[native(..)]`"));
                }
            };
            let parsed = parse_args(tokens)?;
            args.skip |= parsed.skip;
            args.io |= parsed.io;
            args.read_world |= parsed.read_world;
            args.name = parsed.name.or(args.name);
            args.no_panic = parsed.no_panic.or(args.no_panic);
            args.checks.extend(parsed.checks);
        } else {
            keep.push(attr);
        }
    }
    *attrs = keep;
    Ok(args)
}

fn is_pub(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

// ---------------------------------------------------------------------------
// impl blocks
// ---------------------------------------------------------------------------

fn expand_impl(args: Args, mut item: ItemImpl) -> Result<TokenStream> {
    let p = p();
    let self_ty = (*item.self_ty).clone();
    let self_ident = last_ident(&self_ty)
        .ok_or_else(|| Error::new(self_ty.span(), "expected a named type"))?
        .clone();
    let is_commands = self_ident == "DeferredCommands" || args.commands.is_some();
    let accessor = args.commands.as_ref();
    let trait_path: Option<Path> = item.trait_.as_ref().map(|(_, path, _)| path.clone());
    let marker_name = args.name.clone().unwrap_or_else(|| match &trait_path {
        Some(tp) => {
            let last = tp.segments.last();
            let mut name = last.map(|s| s.ident.to_string()).unwrap_or_default();
            // `From<i32> for Fixed` is `From_i32_for_Fixed`, apart from
            // `From<u16> for Fixed`.
            if let Some(syn::PathArguments::AngleBracketed(a)) = last.map(|s| &s.arguments) {
                for arg in &a.args {
                    if let syn::GenericArgument::Type(t) = arg {
                        name.push('_');
                        name.push_str(&type_slug(t));
                    }
                }
            }
            format!("{name}_for_{self_ident}")
        }
        None => self_ident.to_string(),
    });
    let section = if is_commands {
        "commands"
    } else if args.impl_builders.is_some() {
        "builders"
    } else {
        "impl"
    };
    let marker = format_ident!("__native_{}_{}", section, marker_name);
    let fmt_trait = trait_path
        .as_ref()
        .and_then(|tp| tp.segments.last())
        .map(|s| s.ident.to_string())
        .filter(|n| n == "Debug" || n == "Display");
    if let Some(cmp) = trait_path
        .as_ref()
        .and_then(|tp| tp.segments.last())
        .filter(|s| s.ident == "PartialEq" || s.ident == "PartialOrd")
    {
        let frag = cmp_impl(&marker, &self_ty, cmp, &item.generics)?;
        return Ok(quote! {
            #item
            #frag
        });
    }
    if let Some(name) = fmt_trait {
        let (desc, thunk) = fmt_impl(&self_ty, &name)?;
        let frag = fragment(
            &marker,
            &fragment_generics(&item.generics),
            quote!(#p::ImplDesc),
            desc,
            vec![thunk],
        );
        return Ok(quote! {
            #item
            #frag
        });
    }
    let path_tokens = match &trait_path {
        Some(tp) => quote!(<#self_ty as #tp>),
        None => quote!(<#self_ty>),
    };
    let target = if is_commands {
        Target::Commands(accessor.map(|a| (a.name.clone(), a.params.len())))
    } else {
        Target::Path(path_tokens.clone())
    };

    let assoc: Vec<(Ident, Type)> = item
        .items
        .iter()
        .filter_map(|i| match i {
            ImplItem::Type(t) => Some((t.ident.clone(), t.ty.clone())),
            _ => None,
        })
        .collect();
    let mut consts = Vec::new();
    let mut fns = Vec::new();
    let mut thunks = Vec::new();
    let mut panic_errors: Option<Error> = None;
    let mut ctor: Option<(TokenStream, (Ident, TokenStream))> = None;
    // Constants come first in callable order.
    for impl_item in &mut item.items {
        if let ImplItem::Const(c) = impl_item {
            let a = strip_native_attrs(&mut c.attrs)?;
            if a.skip || !(is_pub(&c.vis) || trait_path.is_some()) {
                continue;
            }
            let name = c.ident.to_string();
            let mut ty = c.ty.clone();
            ReplaceSelf(&self_ty, &assoc).visit_type_mut(&mut ty);
            let tr = ty_ref(&ty)?;
            consts.push(quote!(#p::ConstDesc { name: #name, ty: #tr, is_static: false }));
            let ident = &c.ident;
            let thunk = format_ident!("__const_{}", ident);
            thunks.push((
                thunk,
                quote! {
                    #p::__check_slots!(__A, __args => 0, __out => <#ty as #p::ApiType>::SLOTS);
                    <#ty as #p::ApiValue>::write::<__A>(#path_tokens::#ident, __cx, __out)
                },
            ));
        }
    }
    for impl_item in &mut item.items {
        if let ImplItem::Fn(f) = impl_item {
            let a = strip_native_attrs(&mut f.attrs)?;
            if a.skip || !(is_pub(&f.vis) || trait_path.is_some()) {
                continue;
            }
            let mut extra = if a.io { IO } else { 0 };
            if is_commands {
                extra |= COMMANDS;
            }
            let sig_for_analyze = if let Some(acc) = accessor
                && !acc.params.is_empty()
            {
                let mut combined = f.sig.clone();
                let mut inputs = Punctuated::new();
                for arg in &f.sig.inputs {
                    if matches!(arg, FnArg::Receiver(_)) {
                        inputs.push(arg.clone());
                    }
                }
                for pt in &acc.params {
                    inputs.push(FnArg::Typed(pt.clone()));
                }
                for arg in &f.sig.inputs {
                    if !matches!(arg, FnArg::Receiver(_)) {
                        inputs.push(arg.clone());
                    }
                }
                combined.inputs = inputs;
                combined
            } else {
                f.sig.clone()
            };
            let mut c = analyze_sig(&sig_for_analyze, Some(&self_ty), &assoc, extra)?;
            if a.read_world || (args.read_world && c.recv == Recv::Ref) {
                c.caps |= READ;
            }
            if let Err(e) = crate::native_panic::require_panic_free(
                &f.sig.ident,
                &f.block,
                !a.checks.is_empty(),
                a.no_panic.is_some(),
            ) {
                match &mut panic_errors {
                    Some(all) => all.combine(e),
                    None => panic_errors = Some(e),
                }
            }
            c.checks = a.checks;
            if is_commands {
                c.recv = Recv::None;
            }
            if args.impl_builders.is_some() {
                let ret = &c.ret;
                let returns_self = quote!(#ret).to_string() == quote!(#self_ty).to_string();
                if c.recv == Recv::None && returns_self && c.name == "new" {
                    let params = c
                        .params
                        .iter()
                        .map(|(n, t)| {
                            let tr = ty_ref(t)?;
                            Ok(quote!(#p::ParamDesc { name: #n, ty: #tr }))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let body = thunk_body(&c, &target, Some(&self_ty))?;
                    ctor = Some((quote!(&[#(#params),*]), (format_ident!("__new"), body)));
                    continue;
                }
                if c.recv != Recv::Value || !returns_self {
                    // Only `new` and `self -> Self` builders belong here.
                    continue;
                }
            }
            let body = thunk_body(&c, &target, Some(&self_ty))?;
            // `#[native(name = "..")]` renames the description only; the
            // thunk calls the Rust method.
            if let Some(name) = a.name {
                c.name = name;
            }
            if let Some(acc) = accessor {
                // Described as `accessor.method`, called as
                // `commands.accessor(acc_args..).method(method_args..)`.
                c.name = format!("{}.{}", acc.name, c.name);
            }
            fns.push(fn_desc(&c)?);
            thunks.push((format_ident!("__fn_{}", f.sig.ident), body));
        }
    }
    if let Some(e) = panic_errors {
        return Err(e);
    }
    // A type parameter crosses the boundary when a described signature
    // names it outside the arguments of the self type (`StylePreset<W>` is
    // one opaque handle whatever `W` is).
    let mut finder = ParamUse {
        self_ident: &self_ident,
        params: item
            .generics
            .type_params()
            .map(|t| t.ident.clone())
            .collect(),
        used: Vec::new(),
    };
    for impl_item in &item.items {
        match impl_item {
            ImplItem::Fn(f) => syn::visit::Visit::visit_signature(&mut finder, &f.sig),
            ImplItem::Const(c) => syn::visit::Visit::visit_type(&mut finder, &c.ty),
            _ => {}
        }
    }
    if let Some((_, tp, _)) = &item.trait_ {
        syn::visit::Visit::visit_path(&mut finder, tp);
    }
    let used = finder.used;
    let generics = fragment_generics_with(&item.generics, |ident| used.contains(ident));
    let trait_name = match &trait_path {
        Some(tp) => {
            let n = tp
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            quote!(Some(#n))
        }
        None => quote!(None),
    };
    let frag = if args.impl_builders.is_some() {
        let Some((ctor_params, ctor_thunk)) = ctor else {
            return Err(Error::new(
                self_ty.span(),
                "a `#[native(builders)]` impl provides the component constructor `pub fn new(..) -> Self`",
            ));
        };
        thunks.insert(0, ctor_thunk);
        fragment(
            &marker,
            &generics,
            quote!(#p::__private::BuildersDesc),
            quote!(#p::__private::BuildersDesc {
                ctor: #ctor_params,
                builders: &[#(#fns),*],
            }),
            thunks,
        )
    } else if is_commands {
        fragment(
            &marker,
            &generics,
            quote!(&'static [#p::FnDesc]),
            quote!(&[#(#fns),*]),
            thunks,
        )
    } else {
        let self_tr = ty_ref(&self_ty)?;
        fragment(
            &marker,
            &generics,
            quote!(#p::ImplDesc),
            quote!(#p::ImplDesc {
                self_ty: #self_tr,
                trait_name: #trait_name,
                consts: &[#(#consts),*],
                fns: &[#(#fns),*],
            }),
            thunks,
        )
    };
    Ok(quote! {
        #item
        #frag
    })
}

// ---------------------------------------------------------------------------
// free functions and composes
// ---------------------------------------------------------------------------

fn expand_fn(args: Args, item: ItemFn) -> Result<TokenStream> {
    let p = p();
    let ident = &item.sig.ident;
    let extra = if args.io { IO } else { 0 };
    crate::native_panic::require_panic_free(
        ident,
        &item.block,
        !args.checks.is_empty(),
        args.no_panic.is_some(),
    )?;
    let mut c = if args.erased {
        erased_sig(&item.sig, extra)?
    } else {
        analyze_sig(&item.sig, None, &[], extra)?
    };
    c.checks = args.checks.clone();
    let mut desc_c = Callable {
        name: args.name.clone().unwrap_or_else(|| ident.to_string()),
        ..c
    };
    let desc = fn_desc(&desc_c)?;
    desc_c.name = ident.to_string();
    let body = thunk_body(&desc_c, &Target::Free, None)?;
    let marker = format_ident!("__native_fn_{}", ident);
    let path = module_path_tokens(&args);
    let frag = fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ModuleDesc),
        quote!(#p::ModuleDesc { path: #path, consts: &[], fns: &[#desc] }),
        vec![(format_ident!("__call"), body)],
    );
    Ok(quote! { #item #frag })
}

/// A generic function with every type parameter erased: each `T` of the
/// signature becomes the erased stand-in `DynValue<i>` (or `DynModel<i>`
/// for a model parameter), described as `TyRef::Param(i)`, and the thunk
/// calls the one instantiation at the stand-ins.
fn erased_sig(sig: &syn::Signature, extra: u8) -> Result<Callable> {
    let p = p();
    let mut substituted = sig.clone();
    let mut erased = Vec::new();
    let mut args = Vec::new();
    let mut names = Vec::new();
    for (i, t) in sig.generics.type_params().enumerate() {
        let index =
            u8::try_from(i).map_err(|_| Error::new(t.span(), "too many type parameters"))?;
        let kind = param_kind(&sig.generics, &t.ident);
        let name = t.ident.to_string();
        erased.push(quote!(#p::TypeParamDesc { name: #name, kind: #kind }));
        args.push(quote!(#p::DynValue<#index>));
        names.push(t.ident.clone());
    }
    if sig.generics.const_params().next().is_some() {
        return Err(Error::new(
            sig.generics.span(),
            "an erased function takes type parameters only",
        ));
    }
    substituted.generics = syn::Generics::default();
    let mut replace = ReplaceParams {
        names: &names,
        args: &args,
    };
    for input in &mut substituted.inputs {
        replace.visit_fn_arg_mut(input);
    }
    replace.visit_return_type_mut(&mut substituted.output);
    let mut c = analyze_sig(&substituted, None, &[], extra)?;
    c.erased = erased;
    c.turbofish = Some(quote!(#(#args),*));
    Ok(c)
}

/// Replaces each named type parameter with its erased stand-in.
struct ReplaceParams<'a> {
    names: &'a [Ident],
    args: &'a [TokenStream],
}

impl VisitMut for ReplaceParams<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::Path(tp) = ty
            && tp.qself.is_none()
            && let Some(i) = self.names.iter().position(|n| tp.path.is_ident(n))
        {
            let arg = &self.args[i];
            *ty = syn::parse_quote!(#arg);
            return;
        }
        syn::visit_mut::visit_type_mut(self, ty);
    }
}

/// The defining module's path inside its crate, or the `path = ".."` override.
fn module_path_tokens(args: &Args) -> TokenStream {
    let p = p();
    match &args.path {
        Some(path) => quote!(#path),
        None => quote!(#p::__private::module_in_crate(::core::module_path!())),
    }
}

/// A public `type` alias. The target is described with each type parameter
/// standing in as `TyRef::Generic(i)`.
fn expand_type_alias(args: Args, item: syn::ItemType) -> Result<TokenStream> {
    let p = p();
    if !is_pub(&item.vis) {
        return Err(Error::new(
            item.ident.span(),
            "only a `pub` type alias can be described",
        ));
    }
    let name = args.name.clone().unwrap_or_else(|| item.ident.to_string());
    // `Alias<'static, AliasParam<0>, ..>`: naming the alias keeps it used and
    // resolves its target with the parameters standing in.
    let mut params = Vec::new();
    let mut alias_args = Vec::new();
    for g in &item.generics.params {
        match g {
            syn::GenericParam::Lifetime(_) => alias_args.push(quote!('static)),
            syn::GenericParam::Type(t) => {
                let i = params.len() as u8;
                params.push(t.ident.clone());
                alias_args.push(quote!(#p::__private::AliasParam<#i>));
            }
            syn::GenericParam::Const(c) => {
                return Err(Error::new(
                    c.span(),
                    "a type alias with const parameters cannot be described",
                ));
            }
        }
    }
    let ident = &item.ident;
    let target = if alias_args.is_empty() {
        quote!(<#ident as #p::ApiType>::TY)
    } else {
        quote!(<#ident<#(#alias_args),*> as #p::ApiType>::TY)
    };
    let names = params.iter().map(|p| p.to_string());
    let path = module_path_tokens(&args);
    let marker = format_ident!("__native_type_alias_{}", item.ident);
    let frag = fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::TypeAliasDesc),
        quote!(#p::TypeAliasDesc {
            module: #path,
            name: #name,
            params: &[#(#names),*],
            target: #target,
        }),
        Vec::new(),
    );
    Ok(quote! { #item #frag })
}

/// A module-level `const` (its value) or `static` (its address, `&'static T`).
fn expand_module_const(
    args: Args,
    ident: Ident,
    ty: Type,
    is_static: bool,
    item: Item,
) -> Result<TokenStream> {
    let p = p();
    let name = args.name.clone().unwrap_or_else(|| ident.to_string());
    let (value_ty, value) = if is_static {
        (quote!(&'static #ty), quote!(&#ident))
    } else {
        (quote!(#ty), quote!(#ident))
    };
    let path = module_path_tokens(&args);
    let marker = format_ident!("__native_const_{}", ident);
    let body = quote! {
        #p::__check_slots!(__A, __args => 0, __out => <#value_ty as #p::ApiType>::SLOTS);
        <#value_ty as #p::ApiValue>::write::<__A>(#value, __cx, __out)
    };
    let frag = fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ModuleDesc),
        quote!(#p::ModuleDesc {
            path: #path,
            consts: &[#p::ConstDesc {
                name: #name,
                ty: <#value_ty as #p::ApiType>::TY,
                is_static: #is_static,
            }],
            fns: &[],
        }),
        vec![(format_ident!("__read"), body)],
    );
    Ok(quote! { #item #frag })
}

// ---------------------------------------------------------------------------
// types
// ---------------------------------------------------------------------------

fn derives_of(attrs: &[Attribute]) -> u16 {
    let mut bits = 0u16;
    for attr in attrs {
        if !attr.path().is_ident("derive") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            let name = meta
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            bits |= match name.as_str() {
                "Clone" => 1 << 0,
                "Copy" => 1 << 1,
                "PartialEq" => 1 << 2,
                "Eq" => 1 << 3,
                "PartialOrd" => 1 << 4,
                "Ord" => 1 << 5,
                "Default" => 1 << 6,
                "Debug" => 1 << 7,
                "Hash" => 1 << 8,
                _ => 0,
            };
            Ok(())
        });
    }
    bits
}

/// Whether `field` of a struct is private to its crate: it crosses with the
/// value but is described under a name code cannot write (`#name`), so
/// typed code cannot read, match or build it, as Rust's privacy rules.
fn is_private_field(field: &syn::Field) -> bool {
    !matches!(field.vis, syn::Visibility::Public(_))
}

fn field_list(
    fields: &Fields,
    of_struct: bool,
) -> Result<(TokenStream, TokenStream, Vec<FieldInfo>)> {
    let p = p();
    let shape = match fields {
        Fields::Named(_) => quote!(#p::Shape::Named),
        Fields::Unnamed(_) => quote!(#p::Shape::Tuple),
        Fields::Unit => quote!(#p::Shape::Unit),
    };
    let mut list = Vec::new();
    let mut descs = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        let name = f
            .ident
            .as_ref()
            .map(|i| i.to_string())
            .unwrap_or_else(|| i.to_string());
        let access = match &f.ident {
            Some(id) => quote!(#id),
            None => {
                let idx = syn::Index::from(i);
                quote!(#idx)
            }
        };
        let tr = ty_ref(&normalize(&f.ty))?;
        let described = if of_struct
            && (is_private_field(f) || strip_native_attrs(&mut f.attrs.clone())?.skip)
        {
            format!("#{name}")
        } else {
            name.clone()
        };
        let cfg = crate::function_attrs::cfg_attrs(&f.attrs);
        descs.push(quote!(#(#cfg)* #p::FieldDesc { name: #described, ty: #tr, flags: #p::FieldFlags::NONE }));
        list.push((name, f.ty.clone(), access));
    }
    Ok((shape, quote!(&[#(#descs),*]), list))
}

/// Consume a paired widget role once, independently of attribute order.
pub(crate) fn take_widget(item: &mut syn::ItemStruct) -> Result<Option<Args>> {
    for (i, attr) in item.attrs.iter().enumerate() {
        let syn::Meta::List(meta) = &attr.meta else {
            continue;
        };
        if !meta
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "native")
        {
            continue;
        }
        let args = parse_args(meta.tokens.clone())?;
        if !args.widget {
            continue;
        }
        item.attrs.remove(i);
        return Ok(Some(args));
    }
    Ok(None)
}

pub(crate) fn exported_input(field: &syn::Field) -> Result<bool> {
    Ok(is_pub(&field.vis) && !strip_native_attrs(&mut field.attrs.clone())?.skip)
}

pub(crate) fn expand_type(
    args: Args,
    input: DeriveInput,
    widget_inputs: &[crate::component_attr::WidgetInput],
) -> Result<TokenStream> {
    if let Some(span) = args.impl_builders {
        return Err(Error::new(
            span,
            "`builders` on a type belongs inside `component(..)` or `enchant(..)`",
        ));
    }
    let p = p();
    let ns = namespace(&args);
    let ident = &input.ident;
    let name = args.name.clone().unwrap_or_else(|| ident.to_string());
    let derives = derives_of(&input.attrs);
    let (impl_g, ty_g, where_g) = input.generics.split_for_impl();
    let type_params: Vec<_> = input
        .generics
        .type_params()
        .map(|t| t.ident.clone())
        .collect();
    let generic_params: Vec<TokenStream> = input
        .generics
        .type_params()
        .map(|t| {
            let name = t.ident.to_string();
            let kind = param_kind(&input.generics, &t.ident);
            quote!(#p::TypeParamDesc { name: #name, kind: #kind })
        })
        .collect();
    let mut out = TokenStream::new();

    if !type_params.is_empty() && !args.opaque {
        return Err(Error::new(
            input.generics.span(),
            "generic native types must be `#[native(opaque)]`",
        ));
    }

    // ApiType
    let type_path = quote!(#p::TypePath {
        namespace: #ns,
        name: #name,
        args: &[#(<#type_params as #p::ApiType>::TY),*],
    });
    let mut api_g = input.generics.clone();
    for param in api_g.type_params_mut() {
        param.bounds.push(syn::parse_quote!(#p::ApiType));
    }
    let (api_impl_g, _, _) = api_g.split_for_impl();

    let kind;
    let slots_expr;
    let mut codec = TokenStream::new();
    let mut accessors = TokenStream::new();
    match &input.data {
        _ if args.scalar => {
            kind = quote!(#p::TypeKind::Packed { slots: 1, fields: &[] });
            slots_expr = quote!(1usize);
        }
        _ if args.opaque => {
            kind = quote!(#p::TypeKind::Opaque { slots: 1 });
            slots_expr = quote!(1usize);
            let mut codec_g = input.generics.clone();
            for param in codec_g.type_params_mut() {
                param.bounds.push(syn::parse_quote!(#p::ApiType));
                param.bounds.push(syn::parse_quote!('static));
            }
            let (cg, _, _) = codec_g.split_for_impl();
            if args.fields {
                accessors = handle_accessors(&input)?;
            }
            let with_ref_body = if args.borrowed {
                quote!(#p::__private::with_borrowed_resource::<__A, Self, __R>(__cx, __slots[0], __f))
            } else {
                quote!(__A::with_receiver::<Self, __R>(__cx, __slots[0], __f))
            };
            codec = if args.ty_only {
                quote!()
            } else {
                let read = if args.owned {
                    quote!(__A::take_handle::<Self>(__cx, __slots[0]))
                } else if args.borrowed {
                    quote!(#p::__private::with_borrowed_resource::<__A, Self, _>(
                        __cx, __slots[0], ::core::clone::Clone::clone
                    ))
                } else {
                    quote!(__A::get_handle::<Self>(__cx, __slots[0]))
                };
                // A borrowed resource marker is not an Rc<Self>. A separate &T
                // argument outlives the context borrow, so use ApiValue's copy
                // for cloneable resources. Receivers still borrow in place.
                let lend = if args.borrowed && !args.owned {
                    quote!()
                } else {
                    quote! {
                        fn __lend<__A: #p::NativeAbi>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            _base: usize,
                        ) -> ::core::result::Result<#p::__Lent<Self>, __A::Trap> {
                            __A::share_handle::<Self>(__cx, __slots[0]).map(#p::__Lent::Shared)
                        }
                    }
                };
                quote! {
                    impl #cg #p::ApiValue for #ident #ty_g #where_g {
                        fn read<__A: #p::NativeAbi>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            _base: usize,
                        ) -> ::core::result::Result<Self, __A::Trap> {
                            #read
                        }
                        fn write<__A: #p::NativeAbi>(
                            self,
                            __cx: &mut __A::Cx<'_>,
                            __out: &mut [__A::Slot],
                        ) -> ::core::result::Result<(), __A::Trap> {
                            __out[0] = __A::put_handle::<Self>(__cx, self)?;
                            Ok(())
                        }
                        fn __with_ref<__A: #p::NativeAbi, __R>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            _base: usize,
                            __f: impl FnOnce(&Self) -> __R,
                        ) -> ::core::result::Result<__R, __A::Trap> {
                            #with_ref_body
                        }
                        fn __with_ref_cx<__A: #p::NativeAbi, __R>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            _base: usize,
                            __f: impl FnOnce(&Self, &mut __A::Cx<'_>) -> __R,
                        ) -> ::core::result::Result<__R, __A::Trap> {
                            __A::with_receiver_cx::<Self, __R>(__cx, __slots[0], __f)
                        }
                        fn __with_mut_cx<__A: #p::NativeAbi, __R>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            __base: usize,
                            __out: &mut [__A::Slot],
                            __f: impl FnOnce(&mut Self, &mut __A::Cx<'_>) -> __R,
                        ) -> ::core::result::Result<__R, __A::Trap> {
                            if __A::is_row(&__slots[0]) {
                                let __r = __A::with_row_mut_cx::<Self, __R>(__cx, __slots[0], __f)?;
                                __out[0] = __slots[0];
                                return Ok(__r);
                            }
                            let mut __value = <Self as #p::ApiValue>::read::<__A>(__cx, __slots, __base)?;
                            let __r = __f(&mut __value, __cx);
                            <Self as #p::ApiValue>::write::<__A>(__value, __cx, __out)?;
                            Ok(__r)
                        }
                        #lend
                        fn __with_mut<__A: #p::NativeAbi, __R>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            _base: usize,
                            __out: &mut [__A::Slot],
                            __f: impl FnOnce(&mut Self) -> __R,
                        ) -> ::core::result::Result<__R, __A::Trap> {
                            let __r = __A::with_receiver_mut::<Self, __R>(__cx, __slots[0], __f)?;
                            __out[0] = __slots[0];
                            Ok(__r)
                        }
                    }
                }
            };
        }
        Data::Struct(s) => {
            let (shape, fields_desc, list) = field_list(&s.fields, true)?;
            if args.packed {
                kind = quote!(#p::TypeKind::Packed { slots: 1, fields: #fields_desc });
                slots_expr = quote!(1usize);
                let public: Vec<FieldInfo> = s
                    .fields
                    .iter()
                    .zip(&list)
                    .filter(|(field, _)| exported_input(field).unwrap_or(false))
                    .map(|(_, info)| info.clone())
                    .collect();
                accessors = field_accessors(ident, &public, quote!(#p::Receiver::Value))?;
            } else {
                kind = quote!(#p::TypeKind::Struct { shape: #shape, fields: #fields_desc });
                let presence: Vec<_> = s
                    .fields
                    .iter()
                    .map(|field| {
                        let cfg = crate::function_attrs::cfg_attrs(&field.attrs);
                        quote!(#(#cfg)*)
                    })
                    .collect();
                let slots = list
                    .iter()
                    .zip(&presence)
                    .map(|((_, t, _), gate)| quote!(#gate <#t as #p::ApiType>::SLOTS));
                slots_expr = quote!(#p::__private::sum_slots(&[#(#slots),*]));
                let reads = list.iter().zip(&presence).map(|((_, t, access),gate)| {
                    quote! {
                        #gate #access: {
                            let v = <#t as #p::ApiValue>::read::<__A>(
                                __cx, &__slots[__at..__at + <#t as #p::ApiType>::SLOTS], __base + __at)?;
                            __at += <#t as #p::ApiType>::SLOTS;
                            v
                        }
                    }
                });
                let writes = list.iter().zip(&presence).map(|((_, t, access),gate)| {
                    quote! {
                        #gate {
                            <#t as #p::ApiValue>::write::<__A>(
                                self.#access, __cx, &mut __out[__at..__at + <#t as #p::ApiType>::SLOTS])?;
                            __at += <#t as #p::ApiType>::SLOTS;
                        }
                    }
                });
                let construct = match &s.fields {
                    Fields::Unit => quote!(Self),
                    _ => quote!(Self { #(#reads),* }),
                };
                codec = quote! {
                    impl #impl_g #p::ApiValue for #ident #ty_g #where_g {
                        #[allow(unused_mut, unused_variables, unused_assignments)]
                        fn read<__A: #p::NativeAbi>(
                            __cx: &mut __A::Cx<'_>,
                            __slots: &[__A::Slot],
                            __base: usize,
                        ) -> ::core::result::Result<Self, __A::Trap> {
                            let mut __at = 0usize;
                            Ok(#construct)
                        }
                        #[allow(unused_mut, unused_variables, unused_assignments)]
                        fn write<__A: #p::NativeAbi>(
                            self,
                            __cx: &mut __A::Cx<'_>,
                            __out: &mut [__A::Slot],
                        ) -> ::core::result::Result<(), __A::Trap> {
                            let mut __at = 0usize;
                            #(#writes)*
                            Ok(())
                        }
                    }
                };
            }
        }
        Data::Enum(e) => {
            let mut variants = Vec::new();
            let mut payload_slots = Vec::new();
            let mut read_arms = Vec::new();
            let mut write_arms = Vec::new();
            let fieldless = e.variants.iter().all(|v| matches!(v.fields, Fields::Unit));
            for (index, v) in e.variants.iter().enumerate() {
                let vname = v.ident.to_string();
                let vid = &v.ident;
                let (shape, fields_desc, list) = field_list(&v.fields, false)?;
                let disc = if fieldless {
                    quote!(#ident::#vid as i64)
                } else {
                    let i = index as i64;
                    quote!(#i)
                };
                variants.push(quote!(#p::VariantDesc {
                    name: #vname,
                    discriminant: #disc,
                    shape: #shape,
                    fields: #fields_desc,
                }));
                let tys: Vec<_> = list.iter().map(|(_, t, _)| t.clone()).collect();
                payload_slots
                    .push(quote!(#p::__private::sum_slots(&[#(<#tys as #p::ApiType>::SLOTS),*])));
                let tag = index as u32;
                let binds: Vec<_> = (0..list.len()).map(|i| format_ident!("__f{}", i)).collect();
                let reads = list.iter().zip(&binds).map(|((_, t, _), b)| {
                    quote! {
                        let #b = <#t as #p::ApiValue>::read::<__A>(
                            __cx, &__slots[__at..__at + <#t as #p::ApiType>::SLOTS], __base + __at)?;
                        __at += <#t as #p::ApiType>::SLOTS;
                    }
                });
                let writes = list.iter().zip(&binds).map(|((_, t, _), b)| {
                    quote! {
                        <#t as #p::ApiValue>::write::<__A>(
                            #b, __cx, &mut __out[__at..__at + <#t as #p::ApiType>::SLOTS])?;
                        __at += <#t as #p::ApiType>::SLOTS;
                    }
                });
                let (construct, pattern) = match &v.fields {
                    Fields::Unit => (quote!(#ident::#vid), quote!(#ident::#vid)),
                    Fields::Unnamed(_) => (
                        quote!(#ident::#vid(#(#binds),*)),
                        quote!(#ident::#vid(#(#binds),*)),
                    ),
                    Fields::Named(_) => {
                        let names = list.iter().map(|(_, _, a)| a);
                        let names2 = names.clone();
                        (
                            quote!(#ident::#vid { #(#names: #binds),* }),
                            quote!(#ident::#vid { #(#names2: #binds),* }),
                        )
                    }
                };
                let binds2 = binds.clone();
                let _ = binds2;
                read_arms.push(quote!(Some(#tag) => { #(#reads)* Ok(#construct) }));
                write_arms.push(quote!(#pattern => { __out[0] = __A::put_u32(#tag); #(#writes)* }));
            }
            kind = quote!(#p::TypeKind::Enum { variants: &[#(#variants),*] });
            slots_expr = quote!(1usize + #p::__private::max_slots(&[#(#payload_slots),*]));
            codec = quote! {
                impl #impl_g #p::ApiValue for #ident #ty_g #where_g {
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    fn read<__A: #p::NativeAbi>(
                        __cx: &mut __A::Cx<'_>,
                        __slots: &[__A::Slot],
                        __base: usize,
                    ) -> ::core::result::Result<Self, __A::Trap> {
                        let mut __at = 1usize;
                        match __A::get_u32(__slots[0]) {
                            #(#read_arms)*
                            _ => Err(__A::trap(#p::NativeTrap::BadSlot(__base))),
                        }
                    }
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    fn write<__A: #p::NativeAbi>(
                        self,
                        __cx: &mut __A::Cx<'_>,
                        __out: &mut [__A::Slot],
                    ) -> ::core::result::Result<(), __A::Trap> {
                        for __s in __out.iter_mut() {
                            *__s = <__A::Slot as ::core::default::Default>::default();
                        }
                        let mut __at = 1usize;
                        match self {
                            #(#write_arms)*
                        }
                        Ok(())
                    }
                }
            };
        }
        Data::Union(_) => return Err(Error::new(ident.span(), "unions cannot be described")),
    }

    if !args.packed && !args.scalar {
        out.extend(quote! {
            impl #api_impl_g #p::ApiType for #ident #ty_g #where_g {
                const TY: #p::TyRef = #p::TyRef::Named(#type_path);
                const SLOTS: usize = #slots_expr;
            }
            #codec
        });
    }
    out.extend(accessors);

    let derives_tokens = quote!(#p::Derives(#derives));
    let type_marker = format_ident!("__native_type_{}", ident);
    out.extend(fragment(
        &type_marker,
        &syn::Generics::default(),
        quote!(#p::TypeDesc),
        quote!(#p::TypeDesc {
            name: #name,
            generics: &[#(#generic_params),*],
            kind: #kind,
            derives: #derives_tokens,
        }),
        Vec::new(),
    ));

    out.extend(derived_fragment(
        ident,
        if args.ty_only || !type_params.is_empty() {
            0
        } else {
            derives
        },
    )?);
    if args.resource {
        out.extend(resource_fragment(ident, &args)?);
    }
    if args.event {
        out.extend(event_fragment(ident, &name, &args)?);
    }
    if args.widget {
        out.extend(widget_fragment(ident, &name, None, widget_inputs)?);
    }
    if args.common_props {
        out.extend(common_props_fragment(ident, &args)?);
    }
    if args.component || args.enchant {
        // The `pub` fields not marked `#[native(skip)]`: typed code reads
        // and writes them in place, and the constructor takes them.
        let mut in_place = Vec::new();
        let mut partial = false;
        if let Data::Struct(s) = &input.data {
            for (i, f) in s.fields.iter().enumerate() {
                let mut attrs = f.attrs.clone();
                if !is_pub(&f.vis) || strip_native_attrs(&mut attrs)?.skip {
                    partial = true;
                    continue;
                }
                let (name, access) = match &f.ident {
                    Some(id) => (id.to_string(), quote!(#id)),
                    None => {
                        let idx = syn::Index::from(i);
                        (i.to_string(), quote!(#idx))
                    }
                };
                in_place.push((name, f.ty.clone(), access));
            }
        }
        let is_enum = matches!(input.data, Data::Enum(_));
        out.extend(component_fragment(
            ident, &name, &args, &in_place, partial, is_enum,
        )?);
    }

    let mut item = input;
    strip_field_attrs(&mut item);
    Ok(quote! {
        #item
        #out
    })
}

/// A type as an identifier fragment: `i32`, `ref_ThemeId`, `Option_u8`.
fn type_slug(t: &Type) -> String {
    match t {
        Type::Reference(r) => format!("ref_{}", type_slug(&r.elem)),
        Type::Tuple(tuple) => {
            let parts: Vec<_> = tuple.elems.iter().map(type_slug).collect();
            format!("tuple_{}", parts.join("_"))
        }
        Type::Path(tp) => {
            let Some(last) = tp.path.segments.last() else {
                return String::new();
            };
            let mut out = last.ident.to_string();
            if let syn::PathArguments::AngleBracketed(a) = &last.arguments {
                for arg in &a.args {
                    if let syn::GenericArgument::Type(t) = arg {
                        out.push('_');
                        out.push_str(&type_slug(t));
                    }
                }
            }
            out
        }
        other => quote!(#other)
            .to_string()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect(),
    }
}

/// An explicit `PartialEq<Rhs>` / `PartialOrd<Rhs>` impl as the comparison
/// methods it provides (`eq`, `ne` / `lt`, `le`, `gt`, `ge`), each taking
/// `other: &Rhs`; `Rhs` defaults to `Self`.
fn cmp_impl(
    marker: &Ident,
    self_ty: &Type,
    segment: &syn::PathSegment,
    generics: &syn::Generics,
) -> Result<TokenStream> {
    let p = p();
    let rhs: Type = match &segment.arguments {
        syn::PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .find_map(|arg| match arg {
                syn::GenericArgument::Type(t) => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_else(|| self_ty.clone()),
        _ => self_ty.clone(),
    };
    let trait_name = segment.ident.to_string();
    let methods: &[&str] = if trait_name == "PartialEq" {
        &["eq", "ne"]
    } else {
        &["lt", "le", "gt", "ge"]
    };
    let trait_path = if trait_name == "PartialEq" {
        quote!(::core::cmp::PartialEq<#rhs>)
    } else {
        quote!(::core::cmp::PartialOrd<#rhs>)
    };
    let target = Target::Path(quote!(<#self_ty as #trait_path>));
    let self_tr = ty_ref(self_ty)?;
    let mut fns = Vec::new();
    let mut thunks = Vec::new();
    for m in methods {
        let ident = format_ident!("{}", m);
        let sig: syn::Signature = syn::parse_quote!(fn #ident(&self, other: &#rhs) -> bool);
        let c = analyze_sig(&sig, Some(self_ty), &[], 0)?;
        fns.push(fn_desc(&c)?);
        thunks.push((
            format_ident!("__{}", m),
            thunk_body(&c, &target, Some(self_ty))?,
        ));
    }
    Ok(fragment(
        marker,
        &fragment_generics(generics),
        quote!(#p::ImplDesc),
        quote!(#p::ImplDesc {
            self_ty: #self_tr,
            trait_name: Some(#trait_name),
            consts: &[],
            fns: &[#(#fns),*],
        }),
        thunks,
    ))
}

/// `Debug` / `Display` as `fmt(&self, fill: char, flags: u32, width: u32,
/// precision: u32) -> String`, the placeholder options of the language
/// `fmt::<ty>` intrinsics: the native impl renders the value with exactly
/// those options (see `api::fmt`).
fn fmt_impl(self_ty: &Type, trait_name: &str) -> Result<(TokenStream, (Ident, TokenStream))> {
    let p = p();
    let self_tr = ty_ref(self_ty)?;
    let variant = format_ident!("{}", trait_name);
    let desc = quote!(#p::ImplDesc {
        self_ty: #self_tr,
        trait_name: Some(#trait_name),
        consts: &[],
        fns: &[#p::FnDesc {
            name: "fmt",
            receiver: #p::Receiver::Ref,
            params: &[
                #p::ParamDesc { name: "fill", ty: <char as #p::ApiType>::TY },
                #p::ParamDesc { name: "flags", ty: <u32 as #p::ApiType>::TY },
                #p::ParamDesc { name: "width", ty: <u32 as #p::ApiType>::TY },
                #p::ParamDesc { name: "precision", ty: <u32 as #p::ApiType>::TY },
            ],
            ret: <::mirui::__alloc::string::String as #p::ApiType>::TY,
            caps: #p::Caps::PURE,
            is_const: false,
            erased: &[],
        }],
    });
    let body = quote! {
        const __S: usize = <#self_ty as #p::ApiType>::SLOTS;
        #p::__check_slots!(__A, __args => __S + 4, __out => 1);
        let __v = <#self_ty as #p::ApiValue>::read::<__A>(__cx, &__args[..__S], 0)?;
        #p::__private::write_formatted::<__A>(
            #p::__private::FmtValue::#variant(&__v),
            __cx,
            &__args[__S..],
            __S,
            __out,
        )
    };
    Ok((desc, (format_ident!("__{}_fmt", trait_name), body)))
}

/// Methods of the derived standard traits, described as trait impls at
/// their real paths: `Fixed::max(a, b)` and `a.max(b)` call `Ord::max`.
fn derived_fragment(ident: &Ident, derives: u16) -> Result<TokenStream> {
    let p = p();
    let self_ty: Type = syn::parse_quote!(#ident);
    let self_tr = ty_ref(&self_ty)?;
    let traits: [(u16, &str, TokenStream, Vec<syn::Signature>); 5] = [
        (
            1 << 0,
            "Clone",
            quote!(::core::clone::Clone),
            vec![syn::parse_quote!(fn clone(&self) -> Self)],
        ),
        (
            1 << 2,
            "PartialEq",
            quote!(::core::cmp::PartialEq),
            vec![
                syn::parse_quote!(fn eq(&self, other: &Self) -> bool),
                syn::parse_quote!(fn ne(&self, other: &Self) -> bool),
            ],
        ),
        (
            1 << 4,
            "PartialOrd",
            quote!(::core::cmp::PartialOrd),
            vec![
                syn::parse_quote!(fn lt(&self, other: &Self) -> bool),
                syn::parse_quote!(fn le(&self, other: &Self) -> bool),
                syn::parse_quote!(fn gt(&self, other: &Self) -> bool),
                syn::parse_quote!(fn ge(&self, other: &Self) -> bool),
            ],
        ),
        (
            1 << 5,
            "Ord",
            quote!(::core::cmp::Ord),
            vec![
                syn::parse_quote!(fn max(self, other: Self) -> Self),
                syn::parse_quote!(fn min(self, other: Self) -> Self),
                syn::parse_quote!(fn clamp(self, min: Self, max: Self) -> Self),
            ],
        ),
        (
            1 << 6,
            "Default",
            quote!(::core::default::Default),
            vec![syn::parse_quote!(fn default() -> Self)],
        ),
    ];
    let mut impls = Vec::new();
    let mut thunks = Vec::new();
    for (bit, name, path, sigs) in traits {
        if derives & bit == 0 {
            continue;
        }
        let target = Target::Path(quote!(<#self_ty as #path>));
        let mut fns = Vec::new();
        for sig in sigs {
            let mut c = analyze_sig(&sig, Some(&self_ty), &[], 0)?;
            if c.name == "clamp" {
                // `Ord::clamp` panics when `min > max`.
                c.checks.push((
                    syn::parse_quote!(min <= max),
                    syn::parse_quote!(OutOfBounds),
                ));
            }
            fns.push(fn_desc(&c)?);
            let body = if matches!(name, "PartialEq" | "PartialOrd") {
                let method = &sig.ident;
                quote! {
                    #p::__private::compare::<__A, #self_ty>(
                        __cx, __args, __out, <#self_ty as #path>::#method,
                    )
                }
            } else {
                thunk_body(&c, &target, Some(&self_ty))?
            };
            thunks.push((format_ident!("__{}_{}", name, sig.ident), body));
        }
        impls.push(quote!(#p::ImplDesc {
            self_ty: #self_tr,
            trait_name: Some(#name),
            consts: &[],
            fns: &[#(#fns),*],
        }));
    }
    if derives & (1 << 7) != 0 {
        let (desc, thunk) = fmt_impl(&self_ty, "Debug")?;
        impls.push(desc);
        thunks.push(thunk);
    }
    let marker = format_ident!("__native_derived_{}", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(&'static [#p::ImplDesc]),
        quote!(&[#(#impls),*]),
        thunks,
    ))
}

fn strip_field_attrs(item: &mut DeriveInput) {
    let strip = |fields: &mut Fields| {
        for f in fields.iter_mut() {
            f.attrs.retain(|a| !a.path().is_ident("native"));
        }
    };
    match &mut item.data {
        Data::Struct(s) => strip(&mut s.fields),
        Data::Enum(e) => {
            for v in &mut e.variants {
                strip(&mut v.fields);
            }
        }
        Data::Union(_) => {}
    }
}

/// Getters and setters for the `pub` fields of an opaque handle type, except
/// fields marked `#[native(skip)]`. A setter writes the updated handle back
/// to its receiver.
fn handle_accessors(input: &DeriveInput) -> Result<TokenStream> {
    let p = p();
    let fields = match &input.data {
        Data::Struct(s) if matches!(s.fields, Fields::Named(_)) => &s.fields,
        _ => {
            return Err(Error::new(
                input.ident.span(),
                "`#[native(opaque(fields))]` needs a struct with named fields",
            ));
        }
    };
    if input.generics.type_params().next().is_some() {
        return Err(Error::new(
            input.generics.span(),
            "`#[native(opaque(fields))]` does not support generic types",
        ));
    }
    let mut list = Vec::new();
    for f in fields {
        let mut attrs = f.attrs.clone();
        if !is_pub(&f.vis) || strip_native_attrs(&mut attrs)?.skip {
            continue;
        }
        let id = f.ident.as_ref().expect("named field");
        list.push((id.to_string(), f.ty.clone(), quote!(#id)));
    }
    field_accessors(&input.ident, &list, quote!(#p::Receiver::Ref))
}

/// Getter `field(self)` and setter `set_field(&mut self, value)` callables;
/// the setter returns the updated receiver in its first result slots.
fn field_accessors(ident: &Ident, list: &[FieldInfo], getter: TokenStream) -> Result<TokenStream> {
    let p = p();
    let self_ty: Type = syn::parse_quote!(#ident);
    let self_tr = ty_ref(&self_ty)?;
    let mut fns = Vec::new();
    let mut thunks = Vec::new();
    for (name, ty, access) in list {
        let tr = ty_ref(ty)?;
        let set_name = format!("set_{name}");
        fns.push(quote!(#p::FnDesc {
            name: #name, receiver: #getter, params: &[],
            ret: #tr, caps: #p::Caps::PURE, is_const: true, erased: &[],
        }));
        fns.push(quote!(#p::FnDesc {
            name: #set_name, receiver: #p::Receiver::RefMut,
            params: &[#p::ParamDesc { name: "value", ty: #tr }],
            ret: #p::TyRef::Unit, caps: #p::Caps::PURE, is_const: true, erased: &[],
        }));
        thunks.push((
            format_ident!("__get_{}", name),
            quote! {
                #p::__check_slots!(__A, __args => 1, __out => <#ty as #p::ApiType>::SLOTS);
                let __f: #ty = <#ident as #p::ApiValue>::__with_ref::<__A, _>(__cx, __args, 0, |__v| {
                    ::core::clone::Clone::clone(&__v.#access)
                })?;
                <#ty as #p::ApiValue>::write::<__A>(__f, __cx, __out)
            },
        ));
        thunks.push((
            format_ident!("__set_{}", name),
            quote! {
                #p::__check_slots!(__A, __args => 1 + <#ty as #p::ApiType>::SLOTS, __out => 1);
                let __f: #ty = <#ty as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                <#ident as #p::ApiValue>::__with_mut::<__A, _>(__cx, &__args[..1], 0, __out, |__v| {
                    __v.#access = __f;
                })
            },
        ));
    }
    let marker = format_ident!("__native_impl_{}_fields", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ImplDesc),
        quote!(#p::ImplDesc {
            self_ty: #self_tr,
            trait_name: None,
            consts: &[],
            fns: &[#(#fns),*],
        }),
        thunks,
    ))
}

fn resource_fragment(ident: &Ident, args: &Args) -> Result<TokenStream> {
    let p = p();
    let writable = args.writable;
    let thunks = if args.borrowed {
        vec![
            (
                format_ident!("__get"),
                quote! {
                    #p::__check_slots!(__A, __args => 0, __out => 1);
                    #p::__private::get_borrowed_resource::<__A, #ident>(__cx, __out)
                },
            ),
            (
                format_ident!("__try_get"),
                quote! {
                    #p::__check_slots!(__A, __args => 0, __out => 2);
                    #p::__private::try_get_borrowed_resource::<__A, #ident>(__cx, __out)
                },
            ),
        ]
    } else {
        let mut thunks = vec![(
            format_ident!("__get"),
            quote! {
                #p::__check_slots!(__A, __args => 0, __out => <#ident as #p::ApiType>::SLOTS);
                let __v: #ident = __A::world(__cx)?
                    .resource::<#ident>()
                    .cloned()
                    .ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?;
                <#ident as #p::ApiValue>::write::<__A>(__v, __cx, __out)
            },
        )];
        if writable {
            thunks.push((
                format_ident!("__set"),
                quote! {
                    #p::__check_slots!(__A, __args => <#ident as #p::ApiType>::SLOTS, __out => 0);
                    let __v: #ident = <#ident as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                    __A::world_mut(__cx)?.insert_resource(__v);
                    Ok(())
                },
            ));
        }
        thunks.push((
            format_ident!("__try_get"),
            quote! {
                #p::__check_slots!(
                    __A,
                    __args => 0,
                    __out => <::core::option::Option<#ident> as #p::ApiType>::SLOTS,
                );
                let __v: ::core::option::Option<#ident> =
                    __A::world(__cx)?.resource::<#ident>().cloned();
                <::core::option::Option<#ident> as #p::ApiValue>::write::<__A>(__v, __cx, __out)
            },
        ));
        thunks
    };
    let marker = format_ident!("__native_resource_{}", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ResourceDesc),
        quote!(#p::ResourceDesc {
            ty: <#ident as #p::ApiType>::TY,
            writable: #writable,
            notify: #writable,
        }),
        thunks,
    ))
}

fn event_fragment(ident: &Ident, name: &str, args: &Args) -> Result<TokenStream> {
    let p = p();
    let marker = format_ident!("__native_event_{}", ident);
    let emittable = !args.no_emit;
    let event = quote!(<#ident as #p::__private::Event>);
    let mut thunks = vec![(
        format_ident!("__payload"),
        quote! {
            #p::__check_slots!(__A, __args => 0, __out => <#ident as #p::ApiType>::SLOTS);
            let __v: #ident = __A::event(__cx)?
                .downcast_ref::<#ident>()
                .cloned()
                .ok_or_else(|| __A::trap(#p::NativeTrap::InvalidHandle))?;
            <#ident as #p::ApiValue>::write::<__A>(__v, __cx, __out)
        },
    )];
    if emittable {
        thunks.push(
            (
                format_ident!("__emit"),
                quote! {
                    #p::__check_slots!(
                        __A,
                        __args => 1 + <#ident as #p::ApiType>::SLOTS,
                        __out => 0,
                    );
                    let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                    let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                    __A::commands(__cx)?.emit(__e, __v);
                    Ok(())
                },
            ),
        );
    }
    thunks.push((
        format_ident!("__bind"),
        quote! {
            const _: () = assert!(
                <#event::Options as #p::ApiEventOptions>::SLOTS <= #p::MAX_EVENT_OPTION_SLOTS,
                "event options take more argument slots than a binding passes",
            );
            #p::__check_slots!(__A, __out => 0);
            #p::__bind_event::<#ident, __A>(__cx, __args)
        },
    ));
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::EventDesc),
        quote!(#p::EventDesc {
            name: #name,
            payload: <#ident as #p::ApiType>::TY,
            route: <#event::Route as #p::ApiRoute>::KIND,
            result: <#event::Route as #p::ApiRoute>::RESULT,
            options: <#event::Options as #p::ApiEventOptions>::PARAMS,
            emittable: #emittable,
            source: <#event::Source as #p::ApiEventSource>::SOURCE,
            gesture: #event::__GESTURE.is_some(),
        }),
        thunks,
    ))
}

/// `PropDesc`s and apply thunks of `props(name = Marker, ..)`: each thunk
/// decodes the entity and `<Marker as Property>::Value` and calls
/// `apply_to_world::<Marker>`, the path native property writes take.
/// Named thunk bodies of one fragment.
type Thunks = Vec<(Ident, TokenStream)>;

/// Effect role of a binding to `marker`, named by its last path segment as
/// native `ui!` names it (`prop::Visible` → `Maintenance`).
fn marker_role(marker: &Type) -> Ident {
    let name = last_ident(marker).map(Ident::to_string).unwrap_or_default();
    format_ident!(
        "{}",
        mirui_schema::prop::effect_role_for_marker(&name).as_rust_ident()
    )
}

fn marker_props(args: &Args) -> Result<(Vec<TokenStream>, Thunks)> {
    let p = p();
    let names: Vec<&str> = args.props.iter().map(|(n, _)| n.as_str()).collect();
    for n in args.responsive.iter().chain(&args.static_props) {
        if !names.contains(&n.as_str()) {
            return Err(Error::new(
                Span::call_site(),
                format!("`{n}` is not one of the listed `props(..)`"),
            ));
        }
    }
    let mut descs = Vec::new();
    let mut thunks = Vec::new();
    for (name, marker) in &args.props {
        let value = quote!(<#marker as ::mirui::ui::property::Property>::Value);
        let reactive = !args.static_props.contains(name);
        let responsive = args.responsive.contains(name);
        let role = marker_role(marker);
        descs.push(quote!(#p::PropDesc {
            name: #name,
            ty: <#value as #p::ApiType>::TY,
            reactive: #reactive,
            responsive: #responsive,
            effect_role: #p::__private::PropertyEffectRole::#role,
        }));
        thunks.push((
            format_ident!("__prop_{}", name),
            quote! {
                const __S: usize = <#value as #p::ApiType>::SLOTS;
                #p::__check_slots!(__A, __args => 2 + __S);
                // Asked for a result, it says whether a plain write changed
                // the widget, as a layout binding reports.
                if !__out.is_empty() {
                    #p::__check_slots!(__A, __out => 1);
                }
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                let __v: #value = <#value as #p::ApiValue>::read::<__A>(__cx, &__args[1..1 + __S], 1)?;
                let __mode = <#p::PropMode as #p::ApiValue>::read::<__A>(__cx, &__args[1 + __S..], 1 + __S)?;
                let __world = __A::world_mut(__cx)?;
                let __changed = match __mode {
                    #p::PropMode::Set => {
                        ::mirui::ui::property::apply_to_world::<#marker>(__world, __e, __v).changed()
                    }
                    #p::PropMode::Initialize => {
                        <#marker as ::mirui::ui::property::Property>::apply_once(__world, __e, __v);
                        true
                    }
                    #p::PropMode::BindInitial | #p::PropMode::BindUpdate => {
                        <#marker as ::mirui::ui::property::Property>::apply_binding(
                            __world,
                            __e,
                            __v,
                            __mode == #p::PropMode::BindInitial,
                        );
                        true
                    }
                };
                if !__out.is_empty() {
                    <bool as #p::ApiValue>::write::<__A>(__changed, __cx, __out)?;
                }
                Ok(())
            },
        ));
    }
    Ok((descs, thunks))
}

fn common_props_fragment(ident: &Ident, args: &Args) -> Result<TokenStream> {
    let p = p();
    let (descs, thunks) = marker_props(args)?;
    let marker = format_ident!("__native_common_props_{}", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(&'static [#p::PropDesc]),
        quote!(&[#(#descs),*]),
        thunks,
    ))
}

use crate::component_attr::FieldForm;

fn builtin_properties(widget: Option<&str>) -> Args {
    let mut args = Args::default();
    for entry in mirui_schema::prop::BUILTIN_PROPS {
        let applies = match widget {
            Some(w) => entry.widgets.contains(&w),
            None => entry.widgets.is_empty(),
        };
        if !applies || !entry.marker {
            continue;
        }
        let marker = format_ident!("{}", entry.rust_name);
        let key = entry.attr_name.to_owned();
        if !entry.supports_reactive {
            args.static_props.push(key.clone());
        }
        if entry.supports_responsive {
            args.responsive.push(key.clone());
        }
        args.props
            .push((key, syn::parse_quote!(crate::ui::property::prop::#marker)));
    }
    if widget.is_none() {
        for (attr, name) in mirui_schema::prop::PAIRED_TRANSFORMS {
            let marker = format_ident!("{}", name);
            args.props.push((
                (*attr).to_owned(),
                syn::parse_quote!(crate::ui::property::prop::#marker),
            ));
        }
    }
    args
}

pub(crate) fn builtin_widgets() -> Result<TokenStream> {
    let mut out = TokenStream::new();
    for desc in mirui_schema::widget::BUILTIN_WIDGETS {
        let ident = format_ident!("{}", desc.name);
        // The data type, including its module path, selects the same defaults
        // for direct construction and for the built-in widget syntax.
        if desc.kind == mirui_schema::widget::WidgetKind::Component && !desc.is_page_widget() {
            out.extend(quote! {
                impl crate::ui::defaults::Selector<crate::ui::widgets::#ident> {
                    pub const BUILTIN: Option<mirui_schema::widget::WidgetId> =
                        Some(mirui_schema::widget::WidgetId::#ident);
                }
            });
        }
        out.extend(quote!(#[derive(Clone,Copy,Debug)] pub struct #ident;));
        if desc.kind == mirui_schema::widget::WidgetKind::Layout {
            let rule = format_ident!("{}", format!("{:?}", desc.default_style));
            let complete = if desc.scroll_container {
                Some(quote! {
                    crate::ui::construction::init_scroll_container(_world, _entity);
                })
            } else if desc.is_grid_container() {
                Some(quote! {
                    crate::ui::construction::init_grid_container(_world, _entity);
                })
            } else {
                None
            };
            out.extend(quote! {
                impl #ident {
                    /// Create this layout with the same defaults as its `ui!` form.
                    pub const fn build() -> crate::ui::widgets::LayoutBuilder<Self> {
                        crate::ui::widgets::LayoutBuilder::new()
                    }
                }
                impl crate::ui::recipe::sealed::Recipe for #ident {
                    fn rule() -> mirui_schema::widget::DefaultStyle {
                        mirui_schema::widget::DefaultStyle::#rule
                    }
                    fn complete(_world: &mut World, _entity: Entity) {
                        #complete
                    }
                }
            });
        }
        out.extend(widget_fragment(&ident, desc.name, Some(desc), &[])?);
    }
    let common = format_ident!("CommonProps");
    out.extend(quote!(pub struct #common;));
    out.extend(common_props_fragment(&common, &builtin_properties(None))?);
    Ok(out)
}

fn widget_fragment(
    ident: &Ident,
    name: &str,
    builtin: Option<&mirui_schema::widget::WidgetDescriptor>,
    fields: &[crate::component_attr::WidgetInput],
) -> Result<TokenStream> {
    let p = p();
    let mut props = Vec::new();
    let mut thunks = Vec::new();
    let mut presence = Vec::new();
    let can_spawn = builtin.is_none_or(|d| d.required_input().is_none());
    let can_insert = builtin.is_none();
    let style = if let Some(d) = builtin {
        let rule = format_ident!("{}", format!("{:?}", d.default_style));
        quote!(::mirui::__macro_support::DefaultStyle::#rule)
    } else {
        quote!(#ident::__MIRUI_DEFAULT_STYLE)
    };
    if can_spawn {
        let spawn = if builtin.is_some() {
            let mut suffix = String::new();
            for ch in name.chars() {
                if ch.is_uppercase() && !suffix.is_empty() {
                    suffix.push('_');
                }
                suffix.push(ch.to_ascii_lowercase());
            }
            let method = format_ident!("spawn_{}", suffix);
            quote!(#method)
        } else {
            quote!(#p::__private::spawn_widget::<#ident>)
        };
        thunks.push((format_ident!("__spawn"),quote!{
            #p::__check_slots!(__A, __args => 1, __out => 1);
            let __parent = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
            let __e = #spawn(__A::world_mut(__cx)?,__parent);
            <#p::__private::Entity as #p::ApiValue>::write::<__A>(__e, __cx, __out)
        }));
    }
    if builtin.is_some() {
        let (descs, markers) = marker_props(&builtin_properties(Some(name)))?;
        props.extend(descs);
        thunks.extend(markers);
    }
    if !fields.is_empty() {
        presence.resize(thunks.len(), TokenStream::new());
    }
    for input in fields {
        let gate = &input.presence;
        presence.push(gate.clone());
        let access = &input.name;
        let fname = access.to_string();
        let field_ty = &input.ty;
        let form = &input.form;
        let slot = input.index;
        let ty = match form {
            FieldForm::Forward(value) | FieldForm::Declared(Some(value)) => value,
            _ => field_ty,
        };
        let tr = ty_ref(ty)?;
        props.push(quote!(#gate #p::PropDesc {
            name: #fname,
            ty: #tr,
            reactive: true,
            responsive: false,
            effect_role: #p::__private::PropertyEffectRole::Ordinary,
        }));
        let write = match form {
            // Through the field's declared property, as the native binding
            // writes it.
            FieldForm::Declared(marker_value) => {
                let marker = format_ident!("__mirui_property_{}", fname);
                let apply = quote! {
                    let __property = __world
                        .get::<#ident>(__e)
                        .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                        .#marker();
                    __property.__mirui_apply(__world, __e, __v,__mode);
                };
                match marker_value {
                    // A static value is converted into the field as native
                    // `field: value` writes it, not applied through `P`.
                    Some(value) => quote! {
                        if matches!(__mode, #p::PropMode::Initialize) {
                            #[allow(unused_imports)]
                            use ::mirui::__macro_support::{ConvertField as _, KeepField as _};
                            let __field = (&::mirui::__macro_support::FieldValue::<#field_ty, #value>::new(__v))
                                .__mirui_convert()
                                .ok_or_else(|| __A::trap(#p::NativeTrap::Unsupported))?;
                            __world
                                .get_mut::<#ident>(__e)
                                .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                                .#access = __field;
                            __world.mark_subtree_dirty(__e);
                        } else {
                            #apply
                        }
                    },
                    None => quote! {
                        #[allow(unused_imports)]
                        use ::mirui::__macro_support::{
                            ApplyAnimatedField as _, ApplyPlainField as _,
                        };
                        let __property = __world
                            .get::<#ident>(__e)
                            .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                            .#marker();
                        (&__property).__mirui_apply_with_transition(
                            __world,
                            __e,
                            #fname,
                            __v,
                            __mode,
                        );
                    },
                }
            }
            FieldForm::Forward(value) => {
                let slot = u16::try_from(slot)
                    .map_err(|_| Error::new(Span::call_site(), "widget field slot exceeds u16"))?;
                quote! {
                    if !::mirui::__macro_support::ForwardProp::__mirui_apply::<#ident, #value>(
                        __world,
                        __e,
                        #slot,
                        |__c| &mut __c.#access,
                        __v,
                        matches!(__mode, #p::PropMode::Set | #p::PropMode::Initialize),
                    ) {
                        return Err(__A::trap(#p::NativeTrap::MissingComponent));
                    }
                }
            }
        };
        thunks.push((
            format_ident!("__prop_{}", fname),
            quote! {
                const __S: usize = <#ty as #p::ApiType>::SLOTS;
                #p::__check_slots!(__A, __args => 2 + __S, __out => 0);
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                let __v: #ty = <#ty as #p::ApiValue>::read::<__A>(__cx, &__args[1..1 + __S], 1)?;
                let __mode = <#p::PropMode as #p::ApiValue>::read::<__A>(__cx, &__args[1 + __S..], 1 + __S)?;
                let _ = __mode;
                let __world = __A::world_mut(__cx)?;
                #write
                Ok(())
            },
        ));
    }
    if can_insert {
        thunks.push((format_ident!("__insert"),quote! {
                #p::__check_slots!(__A, __args => 1, __out => 0);
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                let __world = __A::world_mut(__cx)?;
                use ::mirui::__macro_support::CompleteComponent as _;
                ::mirui::ui::view::insert_component(__world, __e, <#ident as ::core::default::Default>::default())
                    .__mirui_defer(__world, __e);
                Ok(())
            }));
    }
    let marker = format_ident!("__native_widget_{}", ident);
    Ok(fragment_with(
        &marker,
        &syn::Generics::default(),
        quote!(#p::WidgetDesc),
        quote!(#p::WidgetDesc {
            name: #name,
            default_style:#style,can_spawn:#can_spawn,can_insert:#can_insert,
            props: &[#(#props),*],
        }),
        thunks,
        TokenStream::new(),
        &presence,
    ))
}

fn component_fragment(
    ident: &Ident,
    name: &str,
    args: &Args,
    in_place: &[FieldInfo],
    partial: bool,
    is_enum: bool,
) -> Result<TokenStream> {
    let p = p();
    let kind = if args.enchant {
        quote!(Enchant)
    } else {
        quote!(Component)
    };
    let id_ref = args.id_ref;
    let before_props = args.before_props;
    let mut thunks = Vec::new();
    let (mut params, builders, extra) = if args.builders {
        let b = format_ident!("__native_builders_{}", ident);
        (
            quote!(<#b as #p::NativeFragment>::DESC.ctor),
            quote!(<#b as #p::NativeFragment>::DESC.builders),
            quote! {
                const PREFIX: &'static [#p::Thunk<__A>] =
                    <#b as #p::__private::NativeThunks<__A>>::THUNKS;
            },
        )
    } else {
        let mut params = Vec::new();
        let mut decode = Vec::new();
        let mut slots = vec![quote!(0usize)];
        let mut inits = Vec::new();
        // Fields the constructor does not take keep their defaults.
        let rest = if partial {
            quote!(..::core::default::Default::default())
        } else {
            TokenStream::new()
        };
        for (fname, ty, access) in in_place {
            let tr = ty_ref(ty)?;
            params.push(quote!(#p::ParamDesc { name: #fname, ty: #tr }));
            slots.push(quote!(<#ty as #p::ApiType>::SLOTS));
            let var = format_ident!("__f_{}", fname);
            decode.push(quote! {
                let #var: #ty = <#ty as #p::ApiValue>::read::<__A>(
                    __cx, &__args[__at..__at + <#ty as #p::ApiType>::SLOTS], __at)?;
                __at += <#ty as #p::ApiType>::SLOTS;
            });
            inits.push(quote!(#access: #var));
        }
        thunks.push((
            format_ident!("__new"),
            quote! {
                #p::__check_slots!(
                    __A,
                    __args => #(#slots)+*,
                    __out => <#ident as #p::ApiType>::SLOTS,
                );
                #[allow(unused_mut, unused_assignments)]
                let mut __at = 0usize;
                #(#decode)*
                <#ident as #p::ApiValue>::write::<__A>(#ident { #(#inits,)* #rest }, __cx, __out)
            },
        ));
        (quote!(&[#(#params),*]), quote!(&[]), TokenStream::new())
    };
    if is_enum && !args.builders {
        // An enum component is built from its value.
        let self_ty: Type = syn::parse_quote!(#ident);
        let tr = ty_ref(&self_ty)?;
        thunks[0] = (
            format_ident!("__new"),
            quote! {
                #p::__check_slots!(
                    __A,
                    __args => <#ident as #p::ApiType>::SLOTS,
                    __out => <#ident as #p::ApiType>::SLOTS,
                );
                __out.copy_from_slice(__args);
                Ok(())
            },
        );
        params = quote!(&[#p::ParamDesc { name: "value", ty: #tr }]);
    }
    thunks.push((
        format_ident!("__insert"),
        quote! {
            #p::__check_slots!(__A, __args => 1 + <#ident as #p::ApiType>::SLOTS, __out => 0);
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
            let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
            __A::commands(__cx)?.insert(__e, __v);
            Ok(())
        },
    ));
    thunks.push((
        format_ident!("__remove"),
        quote! {
            #p::__check_slots!(__A, __args => 1, __out => 0);
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
            __A::commands(__cx)?.remove::<#ident>(__e);
            Ok(())
        },
    ));
    thunks.push((
        format_ident!("__get"),
        quote! {
            #p::__check_slots!(__A, __args => 1, __out => <#ident as #p::ApiType>::SLOTS);
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
            let __v: #ident = __A::world(__cx)?
                .get::<#ident>(__e)
                .cloned()
                .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?;
            <#ident as #p::ApiValue>::write::<__A>(__v, __cx, __out)
        },
    ));
    thunks.push((
        format_ident!("__write"),
        quote! {
            #p::__check_slots!(__A, __args => 1 + <#ident as #p::ApiType>::SLOTS, __out => 0);
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
            let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
            let __c = __A::world_mut(__cx)?
                .get_mut::<#ident>(__e)
                .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?;
            *__c = __v;
            Ok(())
        },
    ));
    thunks.push((
        format_ident!("__query"),
        quote! {
            #p::__check_slots!(__A, __args => 0, __out => 0);
            __A::component_type(__cx, ::core::any::TypeId::of::<#ident>())
        },
    ));
    thunks.push((
        format_ident!("__attach"),
        quote! {
            #p::__check_slots!(__A, __args => 1 + <#ident as #p::ApiType>::SLOTS, __out => 0);
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
            let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
            use ::mirui::__macro_support::CompleteComponent as _;
            let __world = __A::world_mut(__cx)?;
            ::mirui::ui::view::insert_component(__world, __e, __v).__mirui_defer(__world, __e);
            Ok(())
        },
    ));
    let mut field_descs = Vec::new();
    for (fname, ty, access) in in_place {
        let tr = ty_ref(ty)?;
        field_descs
            .push(quote!(#p::FieldDesc { name: #fname, ty: #tr, flags: #p::FieldFlags::NONE }));
        thunks.push((
            format_ident!("__field_{}", fname),
            quote! {
                #p::__check_slots!(__A, __args => 1, __out => <#ty as #p::ApiType>::SLOTS);
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                let __v: #ty = ::core::clone::Clone::clone(
                    &__A::world(__cx)?
                        .get::<#ident>(__e)
                        .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                        .#access,
                );
                <#ty as #p::ApiValue>::write::<__A>(__v, __cx, __out)
            },
        ));
        thunks.push((
            format_ident!("__set_field_{}", fname),
            quote! {
                #p::__check_slots!(__A, __args => 1 + <#ty as #p::ApiType>::SLOTS, __out => 0);
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                let __v: #ty = <#ty as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                __A::world_mut(__cx)?
                    .get_mut::<#ident>(__e)
                    .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                    .#access = __v;
                Ok(())
            },
        ));
    }
    let marker = format_ident!("__native_component_{}", ident);
    let fragment = fragment_with(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ComponentDesc),
        quote!(#p::ComponentDesc {
            name: #name,
            kind: #p::ComponentKind::#kind,
            params: #params,
            builders: #builders,
            supports_id_ref: #id_ref,
            run_before_props: #before_props,
            fields: &[#(#field_descs),*],
        }),
        thunks,
        extra,
        &[],
    );
    Ok(fragment)
}

// ---------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------

struct Manifest {
    vis: Visibility,
    name: Ident,
    namespace: Option<LitStr>,
    /// `mount = "crate::module"`: where a feature namespace's items appear.
    mount: Option<LitStr>,
    version: Expr,
    sections: Vec<(Ident, Vec<Type>)>,
    /// `alias = target`: a public re-export path and the defining path, both
    /// inside the crate.
    aliases: Vec<(Path, Path)>,
}

impl Parse for Manifest {
    fn parse(input: ParseStream) -> Result<Self> {
        let vis: Visibility = input.parse()?;
        let name: Ident = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut namespace = None;
        let mut mount = None;
        let mut version: Expr = syn::parse_quote!(0);
        let mut sections = Vec::new();
        let mut aliases = Vec::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "namespace" => {
                    input.parse::<Token![=]>()?;
                    namespace = Some(input.parse()?);
                }
                "mount" => {
                    input.parse::<Token![=]>()?;
                    mount = Some(input.parse()?);
                }
                "version" => {
                    input.parse::<Token![=]>()?;
                    version = input.parse()?;
                }
                "aliases" => {
                    input.parse::<Token![:]>()?;
                    let content;
                    syn::bracketed!(content in input);
                    while !content.is_empty() {
                        let alias: Path = content.parse()?;
                        content.parse::<Token![=]>()?;
                        let target: Path = content.parse()?;
                        aliases.push((alias, target));
                        if !content.is_empty() {
                            content.parse::<Token![,]>()?;
                        }
                    }
                }
                "types" | "impls" | "fns" | "consts" | "resources" | "commands" | "events"
                | "widgets" | "common_props" | "components" | "models" | "composes"
                | "type_aliases" | "traits" | "assets" => {
                    input.parse::<Token![:]>()?;
                    let content;
                    syn::bracketed!(content in input);
                    let list = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
                    sections.push((key, list.into_iter().collect()));
                }
                _ => return Err(Error::new(key.span(), "unknown manifest key")),
            }
            if !input.is_empty() {
                input.parse::<Token![;]>()?;
            }
        }
        Ok(Self {
            vis,
            name,
            namespace,
            mount,
            version,
            sections,
            aliases,
        })
    }
}

fn marker_path(ty: &Type, prefix: &str) -> Result<Type> {
    let mut ty = ty.clone();
    let Type::Path(tp) = &mut ty else {
        return Err(Error::new(ty.span(), "expected a path"));
    };
    let last = tp
        .path
        .segments
        .last_mut()
        .ok_or_else(|| Error::new(Span::call_site(), "empty path"))?;
    last.ident = format_ident!("__native_{}_{}", prefix, last.ident);
    Ok(ty)
}

pub fn expand_manifest(input: TokenStream) -> TokenStream {
    let result = syn::parse2::<Manifest>(input).and_then(|m| {
        let p = p();
        let ns = m
            .namespace
            .as_ref()
            .map(|l| l.value())
            .or_else(|| std::env::var("CARGO_CRATE_NAME").ok())
            .unwrap_or_else(|| "crate".into());
        let version = &m.version;
        let mount = m.mount.as_ref().map(|l| l.value()).unwrap_or_default();
        let section = |key: &str| -> Vec<Type> {
            m.sections
                .iter()
                .filter(|(k, _)| k == key)
                .flat_map(|(_, v)| v.clone())
                .collect()
        };
        let markers = |key: &str, prefix: &str| -> Result<Vec<Type>> {
            section(key)
                .iter()
                .map(|t| marker_path(t, prefix))
                .collect()
        };
        let types = markers("types", "type")?;
        let impls = markers("impls", "impl")?;
        let derived = markers("types", "derived")?;
        let mut modules = markers("fns", "fn")?;
        modules.extend(markers("consts", "const")?);
        let resources = markers("resources", "resource")?;
        let commands = markers("commands", "commands")?;
        let events = markers("events", "event")?;
        let widgets = markers("widgets", "widget")?;
        let common_props = markers("common_props", "common_props")?;
        let components = markers("components", "component")?;
        let models = markers("models", "model")?;
        let model_methods = markers("models", "model_methods")?;
        let composes = markers("composes", "compose")?;
        let type_aliases = markers("type_aliases", "type_alias")?;
        let traits = markers("traits", "trait")?;
        let assets = section("assets");

        let desc = |list: &[Type]| quote!(&[#(<#list as #p::NativeFragment>::DESC),*]);
        let types_d = desc(&types);
        let common_copy = common_props.iter().map(|c| {
            quote! {
                let src = <#c as #p::NativeFragment>::DESC;
                let mut i = 0;
                while i < src.len() {
                    out[at] = src[i];
                    at += 1;
                    i += 1;
                }
            }
        });
        let impls_len = impls.len();
        let impls_copy = derived.iter().map(|d| {
            quote! {
                let src = <#d as #p::NativeFragment>::DESC;
                let mut i = 0;
                while i < src.len() {
                    out[at] = src[i];
                    at += 1;
                    i += 1;
                }
            }
        });
        let impls_len_d = quote!(#impls_len #(+ <#derived as #p::NativeFragment>::DESC.len())*);
        let modules_d = desc(&modules);
        let resources_d = desc(&resources);
        let events_d = desc(&events);
        let widgets_d = desc(&widgets);
        let components_d = desc(&components);
        let composes_d = desc(&composes);
        let type_aliases_d = desc(&type_aliases);
        let traits_d = desc(&traits);
        let models_d = models.iter().zip(&model_methods).map(|(f, mm)| {
            quote!(#p::ModelDesc {
                methods: <#mm as #p::NativeFragment>::DESC.methods,
                constructors: <#mm as #p::NativeFragment>::DESC.constructors,
                prepared: <#mm as #p::NativeFragment>::DESC.prepared,
                ..<#f as #p::NativeFragment>::DESC
            })
        });
        let cmd_len = quote!(0usize #(+ <#commands as #p::NativeFragment>::DESC.len())*);
        let cmd_copy = commands.iter().map(|c| {
            quote! {
                let src = <#c as #p::NativeFragment>::DESC;
                let mut i = 0;
                while i < src.len() {
                    out[at] = src[i];
                    at += 1;
                    i += 1;
                }
            }
        });
        // Thunks in callable order: impls, fns, resources, commands, events,
        // widgets, components, models (fields then methods), composes.
        let mut order = Vec::new();
        order.extend(impls.iter().cloned());
        order.extend(derived.iter().cloned());
        order.extend(modules.iter().cloned());
        order.extend(resources.iter().cloned());
        order.extend(commands.iter().cloned());
        order.extend(events.iter().cloned());
        order.extend(widgets.iter().cloned());
        order.extend(common_props.iter().cloned());
        order.extend(components.iter().cloned());
        for (f, mm) in models.iter().zip(&model_methods) {
            order.push(f.clone());
            order.push(mm.clone());
        }
        order.extend(composes.iter().cloned());
        let path_str = |path: &Path| {
            path.segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        // A target written `::krate::path` is in the description whose
        // namespace is that crate's name.
        let alias_d: Vec<_> = m
            .aliases
            .iter()
            .map(|(alias, target)| {
                let a = path_str(alias);
                let (namespace, t) = match target.leading_colon {
                    Some(_) => {
                        let mut segments = target.segments.iter().map(|s| s.ident.to_string());
                        let krate = segments.next().unwrap_or_default();
                        let rest = segments.collect::<Vec<_>>().join("::");
                        (quote!(Some(#krate)), rest)
                    }
                    None => (quote!(None), path_str(target)),
                };
                quote!(#p::AliasDesc { path: #a, namespace: #namespace, target: #t })
            })
            .collect();
        // Both paths must name a real item: the alias in this crate, the
        // target in this crate or in the crate it names.
        let alias_checks = m.aliases.iter().map(|(alias, target)| {
            let target = match target.leading_colon {
                Some(_) => quote!(#target),
                None => quote!(crate::#target),
            };
            quote! {
                #[allow(unused_imports)]
                use crate::#alias as _;
                #[allow(unused_imports)]
                use #target as _;
            }
        });
        let vis = &m.vis;
        let name = &m.name;
        Ok(quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #vis struct #name;

            const _: () = {
                #(#alias_checks)*
                const COMMANDS_LEN: usize = #cmd_len;
                const COMMANDS: [#p::FnDesc; COMMANDS_LEN] = {
                    let mut out = [#p::__private::PLACEHOLDER_FN; COMMANDS_LEN];
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    let mut at = 0usize;
                    #(#cmd_copy)*
                    out
                };
                const COMMON_PROPS_LEN: usize =
                    0usize #(+ <#common_props as #p::NativeFragment>::DESC.len())*;
                const COMMON_PROPS: [#p::PropDesc; COMMON_PROPS_LEN] = {
                    let mut out = [#p::__private::PLACEHOLDER_PROP; COMMON_PROPS_LEN];
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    let mut at = 0usize;
                    #(#common_copy)*
                    out
                };
                const IMPLS_LEN: usize = #impls_len_d;
                const IMPLS: [#p::ImplDesc; IMPLS_LEN] = {
                    let mut out = [#p::__private::PLACEHOLDER_IMPL; IMPLS_LEN];
                    let explicit: [#p::ImplDesc; #impls_len] =
                        [#(<#impls as #p::NativeFragment>::DESC),*];
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    let mut at = 0usize;
                    while at < explicit.len() {
                        out[at] = explicit[at];
                        at += 1;
                    }
                    #(#impls_copy)*
                    out
                };
                const DESC: #p::ApiDescription = #p::ApiDescription {
                    namespace: #ns,
                    mount: #mount,
                    version: #version,
                    fingerprint: 0,
                    types: #types_d,
                    impls: &IMPLS,
                    modules: #modules_d,
                    aliases: &[#(#alias_d),*],
                    type_aliases: #type_aliases_d,
                    resources: #resources_d,
                    commands: &COMMANDS,
                    events: #events_d,
                    widgets: #widgets_d,
                    common_props: &COMMON_PROPS,
                    components: #components_d,
                    models: &[#(#models_d),*],
                    composes: #composes_d,
                    traits: #traits_d,
                }
                .sealed();

                const CALLS: usize = DESC.callable_count();
                impl<__A: #p::NativeAbi> #p::__private::NativeThunks<__A> for #name {
                    const THUNKS: &'static [#p::Thunk<__A>] =
                        &#p::__private::join_thunks::<__A, CALLS>(&[
                            #(
                                <#order as #p::__private::NativeThunks<__A>>::PREFIX,
                                <#order as #p::__private::NativeThunks<__A>>::THUNKS,
                            )*
                        ]);
                }
                impl #p::NativeApi for #name {
                    const BINDING: #p::NativeBinding = #p::NativeBinding {
                        description: &DESC,
                        policies: &DESC.call_policies::<CALLS>(),
                    };
                    fn thunks<__A: #p::NativeAbi>() -> &'static [#p::Thunk<__A>] {
                        <Self as #p::__private::NativeThunks<__A>>::THUNKS
                    }
                    fn module_assets() -> &'static [#p::ModuleAssetVtable] {
                        const { &[#(#p::module_asset_vtable::<#assets>()),*] }
                    }
                }
            };
        })
    });
    result.unwrap_or_else(Error::into_compile_error)
}

// ---------------------------------------------------------------------------
// `#[model(export)]`, `#[model]` impls and `#[compose(export)]`
// ---------------------------------------------------------------------------

/// A fragment whose codecs are checked where a manifest lists it: the marker
/// is generic over `__G` (defaulting to `()`), and every type that crosses
/// the boundary is a `Defer<__G, T>: Deferred<Value = T>` bound.
struct DeferredBounds<'a> {
    types: &'a [Type],
    handles: &'a [Type],
    props: &'a [Type],
}

fn deferred_fragment(
    marker: &Ident,
    desc_ty: TokenStream,
    desc: TokenStream,
    thunks: Vec<(Ident, TokenStream)>,
    types: &[Type],
    handles: &[Type],
    inherent: Vec<TokenStream>,
) -> TokenStream {
    deferred_fragment_with_bounds(
        marker,
        desc_ty,
        desc,
        thunks,
        DeferredBounds {
            types,
            handles,
            props: &[],
        },
        inherent,
    )
}

fn deferred_fragment_with_bounds(
    marker: &Ident,
    desc_ty: TokenStream,
    desc: TokenStream,
    thunks: Vec<(Ident, TokenStream)>,
    bounds: DeferredBounds<'_>,
    inherent: Vec<TokenStream>,
) -> TokenStream {
    let p = p();
    let mut seen = std::collections::BTreeSet::new();
    let mut preds: Vec<_> = bounds
        .types
        .iter()
        .filter(|t| seen.insert(quote!(#t).to_string()))
        .map(|t| quote!(#p::__private::Defer<__G, #t>: #p::__private::Deferred<Value = #t>))
        .collect();
    preds.extend(
        bounds.handles.iter().map(
            |t| quote!(#p::__private::Defer<__G, #t>: #p::__private::DeferredHandle<Value = #t>),
        ),
    );
    let mut prop_seen = std::collections::BTreeSet::new();
    preds.extend(
        bounds
            .props
            .iter()
            .filter(|t| prop_seen.insert(quote!(#t).to_string()))
            .map(
                |t| quote!(#p::__private::Defer<__G, #t>: #p::__private::DeferredProp<Value = #t>),
            ),
    );
    let thunk_items = thunks
        .iter()
        .map(|(ident, body)| thunk_fn(ident, body.clone()));
    let thunk_refs = thunks
        .iter()
        .map(|(ident, _)| quote!(Self::#ident::<__A> as #p::Thunk<__A>));
    quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        pub struct #marker<__G = ()>(::core::marker::PhantomData<fn() -> __G>);

        #[allow(non_snake_case, non_upper_case_globals, dead_code)]
        impl<__G: 'static> #marker<__G> where #(#preds,)* {
            #(#inherent)*
            #(#thunk_items)*
        }

        impl<__G: 'static> #p::NativeFragment for #marker<__G> where #(#preds,)* {
            type Desc = #desc_ty;
            const DESC: Self::Desc = #desc;
        }

        impl<__G: 'static, __A: #p::NativeAbi> #p::__private::NativeThunks<__A>
            for #marker<__G> where #(#preds,)*
        {
            const THUNKS: &'static [#p::Thunk<__A>] = &[#(#thunk_refs),*];
        }
    }
}

/// Whether `ty` holds a reference or a lifetime anywhere.
fn borrows(ty: &Type) -> bool {
    struct Find(bool);
    impl<'ast> syn::visit::Visit<'ast> for Find {
        fn visit_type_reference(&mut self, _: &'ast syn::TypeReference) {
            self.0 = true;
        }
        fn visit_lifetime(&mut self, _: &'ast syn::Lifetime) {
            self.0 = true;
        }
        fn visit_type_impl_trait(&mut self, _: &'ast syn::TypeImplTrait) {
            self.0 = true;
        }
    }
    let mut find = Find(false);
    syn::visit::Visit::visit_type(&mut find, ty);
    find.0
}

/// A parameter a thunk can pass: owned, or a plain `&T` / `&str` of an
/// owned `T`.
fn passable(ty: &Type) -> bool {
    match ty {
        Type::Reference(r) => r.lifetime.is_none() && r.mutability.is_none() && !borrows(&r.elem),
        _ => !borrows(ty) || into_target(ty).is_some_and(|t| !borrows(&t)),
    }
}

/// A `const` that fails compilation when a thunk using it is instantiated.
fn panic_gate(name: &Ident, block: &syn::Block, args: &Args) -> Option<(Ident, TokenStream)> {
    if !args.checks.is_empty() || args.no_panic.is_some() {
        return None;
    }
    let sites = crate::native_panic::panic_sites(block);
    let first = sites.first()?;
    let gate = format_ident!("__PANICS_{}", name);
    let msg = format!(
        "`{name}` is exported to dynamic modules and can panic on their input ({}); \
         declare `#[native(check = \"..\", trap = Kind)]`, justify it with \
         `#[native(no_panic = \"..\")]`, or mark it `#[native(skip)]`",
        first.what
    );
    Some((
        gate.clone(),
        quote!(const #gate: () = ::core::panic!(#msg);),
    ))
}

pub(crate) enum NativeModelField {
    Value {
        name: String,
        ty: Type,
        observed_index: Option<usize>,
    },
    OwnedChild {
        name: String,
        child_ty: Type,
    },
}

/// Native side of `#[model(export)]`: the handle crosses the boundary as an
/// opaque handle typed by the model, and every exported field gets a reader.
pub(crate) fn model_export(
    name: &Ident,
    handle: &Ident,
    singleton: bool,
    explicit_ns: Option<&str>,
    fields: &[NativeModelField],
) -> TokenStream {
    let p = p();
    let ns = explicit_ns
        .map(String::from)
        .unwrap_or_else(|| std::env::var("CARGO_CRATE_NAME").unwrap_or_else(|_| "crate".into()));
    let model_name = name.to_string();
    let mut descs = Vec::new();
    let mut thunks = Vec::new();
    let mut types = Vec::new();
    for entry in fields {
        match entry {
            NativeModelField::Value {
                name: fname,
                ty,
                observed_index,
            } => {
                let field = format_ident!("{}", fname);
                let tr = ty_ref_of(ty, true).unwrap_or_else(Error::into_compile_error);
                let flags = if observed_index.is_some() {
                    quote!(#p::FieldFlags::OBSERVED)
                } else {
                    quote!(#p::FieldFlags::NONE)
                };
                descs.push(quote!(#p::FieldDesc { name: #fname, ty: #tr, flags: #flags }));
                let (cd, sl) = (codec(ty, true), slots_of(ty, true));
                let read_expr = match observed_index {
                    Some(idx) => quote! {
                        ::mirui::core::model::ModelHandle::read_observed(&__h, #idx, |__d| {
                            #cd::clone_value(&__d.#field)
                        })
                    },
                    None => quote! {
                        ::mirui::core::model::ModelHandle::read(&__h, |__d| {
                            #cd::clone_value(&__d.#field)
                        })
                    },
                };
                thunks.push((
                    format_ident!("__get_{}", fname),
                    quote! {
                        #p::__check_slots!(__A, __args => 1, __out => #sl);
                        let __h = <#handle as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                        if !::mirui::core::model::ModelHandle::ready(&__h, false) {
                            return Err(__A::trap(#p::NativeTrap::InvalidHandle));
                        }
                        let __v: #ty = #read_expr;
                        #cd::write::<__A>(__v, __cx, __out)
                    },
                ));
                types.push(ty.clone());
            }
            NativeModelField::OwnedChild {
                name: fname,
                child_ty,
            } => {
                let field = format_ident!("{}", fname);
                let child_handle: Type =
                    syn::parse_quote!(<#child_ty as ::mirui::core::model::Model>::Handle);
                let tr = ty_ref_of(&child_handle, true).unwrap_or_else(Error::into_compile_error);
                descs.push(quote!(#p::FieldDesc {
                    name: #fname,
                    ty: #tr,
                    flags: #p::FieldFlags::OWNED_CHILD,
                }));
                let (cd, sl) = (codec(&child_handle, true), slots_of(&child_handle, true));
                thunks.push((
                    format_ident!("__get_{}", fname),
                    quote! {
                        #p::__check_slots!(__A, __args => 1, __out => #sl);
                        let __h = <#handle as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                        if !::mirui::core::model::ModelHandle::ready(&__h, false) {
                            return Err(__A::trap(#p::NativeTrap::InvalidHandle));
                        }
                        let __child: #child_handle = __h.#field();
                        #cd::write::<__A>(__child, __cx, __out)
                    },
                ));
                types.push(child_handle);
            }
        }
    }
    if singleton {
        thunks.push((
            format_ident!("__singleton"),
            quote! {
                #p::__check_slots!(__A, __args => 0, __out => 1);
                let __h: #handle = __A::world(__cx)?
                    .resource::<::mirui::core::model::HostSingletonModel<#name>>()
                    .map(|__s| ::core::clone::Clone::clone(__s.handle()))
                    .ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?;
                <#handle as #p::ApiValue>::write::<__A>(__h, __cx, __out)
            },
        ));
    }
    let model_flags = if singleton {
        quote!(#p::ModelFlags::HOST_SINGLETON)
    } else {
        quote!(#p::ModelFlags::NONE)
    };
    let marker = format_ident!("__native_model_{}", name);
    let frag = deferred_fragment(
        &marker,
        quote!(#p::ModelDesc),
        quote!(#p::ModelDesc {
            name: #model_name,
            generics: &[],
            fields: &[#(#descs),*],
            methods: &[],
            constructors: &[],
            prepared: &[],
            flags: #model_flags,
        }),
        thunks,
        &types,
        &[],
        Vec::new(),
    );
    quote! {
        impl #p::ApiType for #handle {
            const TY: #p::TyRef = #p::TyRef::Named(#p::TypePath {
                namespace: #ns,
                name: #model_name,
                args: &[],
            });
            const SLOTS: usize = 1;
        }

        impl #p::ApiValue for #handle {
            fn read<__A: #p::NativeAbi>(
                __cx: &mut __A::Cx<'_>,
                __slots: &[__A::Slot],
                _base: usize,
            ) -> ::core::result::Result<Self, __A::Trap> {
                __A::get_handle::<Self>(__cx, __slots[0])
            }
            fn write<__A: #p::NativeAbi>(
                self,
                __cx: &mut __A::Cx<'_>,
                __out: &mut [__A::Slot],
            ) -> ::core::result::Result<(), __A::Trap> {
                __out[0] = __A::put_handle::<Self>(__cx, self)?;
                Ok(())
            }
        }

        #frag
    }
}

/// The types whose codecs a model method's thunk uses: its parameters and
/// the arguments and result of a closure parameter.
fn push_param_types(c: &Callable, types: &mut Vec<Type>) {
    for param in &c.call_params {
        match param {
            Param::ByRef(t)
            | Param::ByValue(t)
            | Param::Slice(t, _)
            | Param::StaticSlice(t)
            | Param::IntoIter(t)
            | Param::InOut(t) => types.push(t.clone()),
            Param::Closure(args, ret) => {
                for arg in args {
                    match arg {
                        _ if is_str_ref(arg) => {}
                        Type::Reference(r) => types.push((*r.elem).clone()),
                        _ => types.push(arg.clone()),
                    }
                }
                if !c.is_generic(ret) {
                    types.push(ret.clone());
                }
            }
            Param::Ctx(_) | Param::Str | Param::StaticStr => {}
        }
    }
}

/// Native side of a `#[model]` impl: forwarded and derived methods, called
/// through the model handle. Methods whose signature cannot cross the
/// boundary (generic, borrowed results, `&mut` arguments) are left out.
pub(crate) fn model_methods(
    name: &Ident,
    raw: &Type,
    handle: &Type,
    methods: &[(syn::ImplItemFn, Args)],
) -> TokenStream {
    let p = p();
    let mut descs = Vec::new();
    let mut thunks = Vec::new();
    let mut types = vec![handle.clone()];
    let mut inherent = Vec::new();
    let mut ctor_descs = Vec::new();
    let mut ctor_thunks = Vec::new();
    let mut prepared_descs = Vec::new();
    let mut prepared_thunks = Vec::new();
    let raw_name = quote!(#raw).to_string();
    for (method, args) in methods {
        // Conditionally compiled methods stay native-only.
        let cfg = method.attrs.iter().any(|a| a.path().is_ident("cfg"));
        if args.skip || cfg {
            continue;
        }
        let extra = if args.io { IO } else { 0 };
        let typed = method.sig.inputs.iter().filter_map(|a| match a {
            FnArg::Typed(pt) => Some(&*pt.ty),
            FnArg::Receiver(_) => None,
        });
        let ret_borrows = matches!(&method.sig.output, ReturnType::Type(_, t) if borrows(t));
        if ret_borrows
            || typed
                .clone()
                .any(|t| !passable(t) && closure_sig(t).is_none())
        {
            continue;
        }
        let Ok(mut c) = analyze_sig(&method.sig, Some(raw), &[], extra) else {
            continue;
        };
        if c.recv == Recv::None {
            // A framework model constructor: `pub fn new(..) -> Self`.
            let ret = &c.ret;
            if quote!(#ret).to_string() != raw_name || !matches!(method.vis, Visibility::Public(_))
            {
                continue;
            }
            c.deferred = true;
            c.checks = args.checks.clone();
            if let Some((gate, item)) = panic_gate(&method.sig.ident, &method.block, args) {
                c.panic_gate = Some(gate);
                inherent.push(item);
            }
            push_param_types(&c, &mut types);
            let body = match thunk_body(&c, &Target::PreparedNew(Box::new(raw.clone())), None) {
                Ok(b) => b,
                Err(e) => return e.into_compile_error(),
            };
            c.ret = handle.clone();
            match fn_desc(&c) {
                Ok(d) => ctor_descs.push(d),
                Err(e) => return e.into_compile_error(),
            }
            ctor_thunks.push((format_ident!("__new_{}", method.sig.ident), body));
            continue;
        }
        if c.recv == Recv::Value {
            continue;
        }
        c.deferred = true;
        c.checks = args.checks.clone();
        c.caps |= if c.recv == Recv::RefMut {
            READ | WRITE
        } else {
            READ
        };
        if let Some((gate, item)) = panic_gate(&method.sig.ident, &method.block, args) {
            c.panic_gate = Some(gate);
            inherent.push(item);
        }
        push_param_types(&c, &mut types);
        if !c.is_generic(&c.ret) {
            types.push(c.ret.clone());
        }
        let desc = match fn_desc(&c) {
            Ok(d) => d,
            Err(e) => return e.into_compile_error(),
        };
        let body = match thunk_body(&c, &Target::Handle(Box::new(handle.clone())), None) {
            Ok(b) => b,
            Err(e) => return e.into_compile_error(),
        };
        let prepared_body = match thunk_body(&c, &Target::Prepared(Box::new(raw.clone())), None) {
            Ok(b) => b,
            Err(e) => return e.into_compile_error(),
        };
        let mut prepared = c;
        prepared.caps = 0;
        match fn_desc(&prepared) {
            Ok(d) => prepared_descs.push(d),
            Err(e) => return e.into_compile_error(),
        }
        prepared_thunks.push((
            format_ident!("__prepared_{}", method.sig.ident),
            prepared_body,
        ));
        descs.push(desc);
        thunks.push((format_ident!("__fn_{}", method.sig.ident), body));
    }
    let adoptable = !ctor_descs.is_empty();
    let handles: Vec<Type> = if adoptable {
        vec![raw.clone()]
    } else {
        Vec::new()
    };
    // Callable order: methods, constructors, prepared methods, adopt.
    thunks.extend(ctor_thunks);
    if adoptable {
        thunks.extend(prepared_thunks);
        thunks.push((
            format_ident!("__adopt"),
            quote! {
                #p::__check_slots!(__A, __args => 1, __out => 1);
                let __v: #raw = <#p::__private::Defer<__G, #raw> as #p::__private::DeferredHandle>::get::<__A>(__cx, __args[0])?;
                let __h = <<#raw as ::mirui::core::model::Model>::Persistence as
                    ::mirui::core::model::ModelRegistration<#raw>>::register(
                        __A::world_mut(__cx)?, __v, ::core::option::Option::None);
                <#p::__private::Defer<__G, #handle> as #p::__private::Deferred>::write::<__A>(__h, __cx, __out)
            },
        ));
    } else {
        prepared_descs.clear();
    }
    let marker = format_ident!("__native_model_methods_{}", name);
    deferred_fragment(
        &marker,
        quote!(#p::__private::ModelImplDesc),
        quote!(#p::__private::ModelImplDesc {
            methods: &[#(#descs),*],
            constructors: &[#(#ctor_descs),*],
            prepared: &[#(#prepared_descs),*],
        }),
        thunks,
        &types,
        &handles,
        inherent,
    )
}

/// One `#[compose(export)]` parameter as the native side passes it.
pub(crate) enum ComposeArg {
    /// Passed as is.
    Value(Type),
    /// `prop!(T)`: the value becomes a static `Prop<T>`.
    Prop(Type),
    /// `model!(T)` / `model!(optional T)`: the (optional) model handle.
    Model { handle: Type, optional: bool },
}

/// Native side of `#[compose(export)]`: a mount callable taking the parent
/// entity followed by the compose parameters and returning the mounted root,
/// plus one `ComposePropSet` thunk per `prop!(T)` parameter.
pub(crate) fn compose_export(
    func: &Ident,
    block: &syn::Block,
    params: &[(String, ComposeArg)],
) -> TokenStream {
    let p = p();
    let name = func.to_string();
    let mut descs = Vec::new();
    let mut types = Vec::new();
    let mut prop_types = Vec::new();
    let mut slots = vec![quote!(1usize)];
    let mut decode = Vec::new();
    let mut call = Vec::new();
    let mut attach_props = Vec::new();
    let mut after_call = Vec::new();
    let mut prop_thunks = Vec::new();
    for (i, (pname, arg)) in params.iter().enumerate() {
        let var = format_ident!("__p{}", i);
        match arg {
            ComposeArg::Value(ty) if is_static_str(ty) => {
                descs.push(quote!(#p::ParamDesc { name: #pname, ty: #p::TyRef::Str }));
                slots.push(quote!(1usize));
                decode.push(quote! {
                    let #var: &'static str = __A::get_static_str(__cx, __args[__at], __at)?;
                    __at += 1;
                });
                call.push(quote!(#var));
            }
            ComposeArg::Value(ty) if is_str_ref(ty) => {
                descs.push(quote!(#p::ParamDesc { name: #pname, ty: #p::TyRef::Str }));
                slots.push(quote!(1usize));
                decode.push(quote! {
                    let #var: ::mirui::__alloc::string::String =
                        __A::lend_str(__cx, __args[__at])?;
                    __at += 1;
                });
                call.push(quote!(&#var));
                after_call.push(quote!(__A::recycle_str(__cx, #var);));
            }
            ComposeArg::Value(Type::Reference(r))
                if r.lifetime.is_none() && r.mutability.is_none() && !borrows(&r.elem) =>
            {
                let inner = (*r.elem).clone();
                let inner_tr = match ty_ref_of(&inner, true) {
                    Ok(t) => t,
                    Err(e) => return e.into_compile_error(),
                };
                descs.push(quote!(#p::ParamDesc {
                    name: #pname,
                    ty: #p::TyRef::Ref(&#inner_tr),
                }));
                let (cd, sl) = (codec(&inner, true), slots_of(&inner, true));
                slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #inner = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                call.push(quote!(&#var));
                types.push(inner);
            }
            ComposeArg::Value(ty) if into_target(ty).is_some() => {
                let target = into_target(ty).expect("checked");
                let inner_tr = match ty_ref_of(&target, true) {
                    Ok(t) => t,
                    Err(e) => return e.into_compile_error(),
                };
                descs.push(quote!(#p::ParamDesc {
                    name: #pname,
                    ty: #p::TyRef::Into(&#inner_tr),
                }));
                let (cd, sl) = (codec(&target, true), slots_of(&target, true));
                slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #target = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                call.push(quote!(#var));
                types.push(target);
            }
            ComposeArg::Value(ty) => {
                let tr = match ty_ref_of(ty, true) {
                    Ok(t) => t,
                    Err(e) => return e.into_compile_error(),
                };
                descs.push(quote!(#p::ParamDesc { name: #pname, ty: #tr }));
                let (cd, sl) = (codec(ty, true), slots_of(ty, true));
                slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #ty = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                call.push(quote!(#var));
                types.push(ty.clone());
            }
            ComposeArg::Prop(ty) => {
                let tr = match ty_ref_of(ty, true) {
                    Ok(t) => t,
                    Err(e) => return e.into_compile_error(),
                };
                descs.push(quote!(#p::ParamDesc {
                    name: #pname,
                    ty: #p::TyRef::Named(#p::TypePath {
                        namespace: "mirui",
                        name: "Prop",
                        args: &[#tr],
                    }),
                }));
                let (cd, sl) = (codec(ty, true), slots_of(ty, true));
                let prop_cd =
                    quote!(<#p::__private::Defer<__G, #ty> as #p::__private::DeferredProp>);
                let sig_var = format_ident!("__sig{}", i);
                let param_index = i as u16;
                slots.push(sl.clone());
                decode.push(quote! {
                    let __init: #ty = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                    let (#var, #sig_var) = #prop_cd::make(__init);
                });
                attach_props.push(quote! {
                    #p::__private::push_compose_prop(__world, __e, #param_index, #sig_var);
                });
                call.push(quote!(#var));
                types.push(ty.clone());
                prop_types.push(ty.clone());

                let setter_ident = format_ident!("__prop_set_{}", i);
                let setter_body = quote! {
                    #p::__check_slots!(__A, __args => 3usize + #sl, __out => 1);
                    let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                    let __mode = <#p::PropMode as #p::ApiValue>::read::<__A>(__cx, &__args[1..2], 1)?;
                    let __slot = if __mode == #p::PropMode::BindInitial {
                        0u32
                    } else {
                        <u32 as #p::ApiValue>::read::<__A>(__cx, &__args[2..3], 2)?
                    };
                    let __val: #ty = #cd::read::<__A>(__cx, &__args[3..3 + #sl], 3)?;
                    let __world = __A::world_mut(__cx)?;
                    let __out_slot = #prop_cd::set(__world, __e, #param_index, __mode, __slot, __val);
                    <u32 as #p::ApiValue>::write::<__A>(__out_slot, __cx, __out)
                };
                prop_thunks.push((setter_ident, setter_body));
            }
            ComposeArg::Model { handle, optional } => {
                let ty: Type = if *optional {
                    syn::parse_quote!(::core::option::Option<#handle>)
                } else {
                    handle.clone()
                };
                let tr = match ty_ref_of(&ty, true) {
                    Ok(t) => t,
                    Err(e) => return e.into_compile_error(),
                };
                descs.push(quote!(#p::ParamDesc { name: #pname, ty: #tr }));
                let (cd, sl) = (codec(&ty, true), slots_of(&ty, true));
                slots.push(sl.clone());
                decode.push(quote! {
                    let #var: #ty = #cd::read::<__A>(__cx, &__args[__at..__at + #sl], __at)?;
                    __at += #sl;
                });
                if *optional {
                    decode.push(quote! {
                        if #var.as_ref().is_some_and(|h| !::mirui::core::model::ModelHandle::ready(h, false)) {
                            return Err(__A::trap(#p::NativeTrap::InvalidHandle));
                        }
                    });
                } else {
                    decode.push(quote! {
                        if !::mirui::core::model::ModelHandle::ready(&#var, false) {
                            return Err(__A::trap(#p::NativeTrap::InvalidHandle));
                        }
                    });
                }
                call.push(quote!(#var));
                types.push(ty);
            }
        }
    }
    let args = Args::default();
    let mut inherent = Vec::new();
    let gate = panic_gate(func, block, &args).map(|(gate, item)| {
        inherent.push(item);
        quote!(let () = Self::#gate;)
    });
    let body = quote! {
        #gate
        #p::__check_slots!(__A, __args => #(#slots)+*, __out => 1);
        let __parent = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
        #[allow(unused_mut, unused_assignments)]
        let mut __at = 1usize;
        #(#decode)*
        let __e = {
            let __build = #func(#(#call),*);
            let __world = __A::world_mut(__cx)?;
            if !__world.is_alive(__parent) {
                return Err(__A::trap(#p::NativeTrap::MissingComponent));
            }
            let __before = #p::__private::child_count(__world, __parent);
            let __e = {
                let mut __scope = ::mirui::__macro_support::new_scope(__world, __parent);
                __scope.__begin_composed_root();
                let __r = __build(&mut __scope);
                let __first = #p::__private::first_child_from(
                    ::mirui::__macro_support::ScopeWorldAccess::__mirui_world(&mut __scope),
                    __parent,
                    __before,
                );
                let __root = #p::__private::ComposeOutput::entity(
                    __r,
                    ::mirui::__macro_support::ScopeWorldAccess::__mirui_world(&mut __scope),
                    __parent,
                    __first,
                );
                __scope.__finish_composed_root(__root);
                __root
            };
            #(#attach_props)*
            __e
        };
        #(#after_call)*
        <#p::__private::Entity as #p::ApiValue>::write::<__A>(__e, __cx, __out)
    };
    let mut thunks = Vec::with_capacity(1 + prop_thunks.len());
    thunks.push((format_ident!("__mount"), body));
    thunks.extend(prop_thunks);
    let marker = format_ident!("__native_compose_{}", func);
    deferred_fragment_with_bounds(
        &marker,
        quote!(#p::ComposeDesc),
        quote!(#p::ComposeDesc { name: #name, params: &[#(#descs),*] }),
        thunks,
        DeferredBounds {
            types: &types,
            handles: &[],
            props: &prop_types,
        },
        inherent,
    )
}

/// Strip `#[native(..)]` from a `#[model]` impl method and return its options.
pub(crate) fn take_method_args(attrs: &mut Vec<Attribute>) -> Result<Args> {
    strip_native_attrs(attrs)
}

/// Whether a compose parameter of type `ty` can be decoded from slots and
/// passed to the compose function (role macros such as `prop!(T)` and
/// `model!(T)`, owned values, `&str`, plain `&T`, and `impl Into<T>`).
pub(crate) fn compose_passable(ty: &Type) -> bool {
    matches!(ty, Type::Macro(_)) || is_static_str(ty) || passable(ty)
}
