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

#[derive(Default)]
struct Args {
    opaque: bool,
    packed: bool,
    scalar: bool,
    ty_only: bool,
    resource: bool,
    writable: bool,
    event: bool,
    widget: bool,
    component: bool,
    enchant: bool,
    model: bool,
    compose: bool,
    io: bool,
    skip: bool,
    name: Option<String>,
    namespace: Option<String>,
    direction: Option<String>,
    children: Option<String>,
    primary: Option<String>,
    greedy: bool,
    events: Vec<String>,
    /// Event: host-emitted only, no emit callable.
    no_emit: bool,
    /// Component: constructor and builders come from a `#[native(builders)]` impl.
    /// Impl: the builder methods of a component.
    builders: bool,
    id_ref: bool,
    before_props: bool,
    /// Prechecks `(condition, NativeTrap variant)` run before the call.
    checks: Vec<(Expr, Expr)>,
    /// Reason a body with panic sites cannot panic on VM input.
    no_panic: Option<String>,
}

fn parse_args(tokens: TokenStream) -> Result<Args> {
    let mut args = Args::default();
    if tokens.is_empty() {
        return Ok(args);
    }
    let mut check: Option<Expr> = None;
    let mut trap: Option<Expr> = None;
    let parser = syn::meta::parser(|meta| {
        let key = meta
            .path
            .get_ident()
            .map(|i| i.to_string())
            .unwrap_or_default();
        let string = |meta: &syn::meta::ParseNestedMeta| -> Result<String> {
            Ok(meta.value()?.parse::<LitStr>()?.value())
        };
        match key.as_str() {
            "opaque" => args.opaque = true,
            "packed" => args.packed = true,
            "scalar" => args.scalar = true,
            "ty_only" => args.ty_only = true,
            "resource" => args.resource = true,
            "writable" => args.writable = true,
            "event" => args.event = true,
            "widget" => args.widget = true,
            "component" => args.component = true,
            "enchant" => args.enchant = true,
            "model" => args.model = true,
            "compose" => args.compose = true,
            "io" => args.io = true,
            "skip" => args.skip = true,
            "greedy" => args.greedy = true,
            "no_emit" => args.no_emit = true,
            "builders" => args.builders = true,
            "id_ref" => args.id_ref = true,
            "before_props" => args.before_props = true,
            "name" => args.name = Some(string(&meta)?),
            "namespace" => args.namespace = Some(string(&meta)?),
            "direction" => args.direction = Some(string(&meta)?),
            "children" => args.children = Some(string(&meta)?),
            "primary" => args.primary = Some(string(&meta)?),
            "no_panic" => args.no_panic = Some(string(&meta)?),
            "check" => {
                let lit = meta.value()?.parse::<LitStr>()?;
                check = Some(lit.parse::<Expr>()?);
            }
            "trap" => trap = Some(meta.value()?.parse::<Expr>()?),
            "events" => {
                meta.parse_nested_meta(|inner| {
                    let ident = inner
                        .path
                        .get_ident()
                        .ok_or_else(|| inner.error("expected an event name"))?;
                    args.events.push(ident.to_string());
                    Ok(())
                })?;
            }
            _ => return Err(meta.error("unknown `native` option")),
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, tokens.clone())?;
    match (check, trap) {
        (Some(c), Some(t)) => args.checks.push((c, t)),
        (None, None) => {}
        _ => {
            return Err(Error::new(
                tokens.span(),
                "`check` and `trap` are declared together",
            ));
        }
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
            Item::Struct(s) => expand_type(args, s.into()),
            Item::Enum(e) => expand_type(args, e.into()),
            Item::Impl(i) => expand_impl(args, i),
            Item::Fn(f) => expand_fn(args, f),
            other => Err(Error::new(
                other.span(),
                "`#[native]` applies to a struct, enum, impl block or function",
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

fn ty_ref(ty: &Type) -> Result<TokenStream> {
    let p = p();
    if is_str_ref(ty) {
        return Ok(quote!(#p::TyRef::Str));
    }
    if let Some(t) = into_target(ty) {
        return ty_ref(&t);
    }
    match ty {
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
    ByRef(Type),
    ByValue(Type),
}

fn classify(ty: &Type) -> Result<Param> {
    if is_str_ref(ty) {
        return Ok(Param::Str);
    }
    if let Some(t) = into_target(ty) {
        return Ok(Param::ByValue(t));
    }
    if let Type::Reference(r) = ty {
        if last_ident(&r.elem).is_some_and(|i| i == "World") {
            return Ok(Param::Ctx(if r.mutability.is_some() {
                Ctx::WorldMut
            } else {
                Ctx::World
            }));
        }
        if r.mutability.is_some() {
            return Err(Error::new(
                ty.span(),
                "`&mut` parameters other than `&mut World` cannot cross the native boundary; take the value and return the updated value",
            ));
        }
        return Ok(Param::ByRef((*r.elem).clone()));
    }
    if matches!(ty, Type::ImplTrait(_)) {
        return Err(Error::new(
            ty.span(),
            "only `impl Into<T>` parameters can be described",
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
    /// `commands.name(..)`.
    Commands,
    /// Exported model instance stored as a World resource.
    Model(Type),
}

struct Callable {
    name: String,
    recv: Recv,
    /// Decoded (non-context) params in order: (name, original type).
    params: Vec<(String, Type)>,
    /// Every param in call order.
    call_params: Vec<Param>,
    /// Source name of every param in call order.
    call_names: Vec<String>,
    /// Prechecks evaluated on the decoded arguments.
    checks: Vec<(Expr, Expr)>,
    ret: Type,
    caps: u8,
    is_const: bool,
}

fn analyze_sig(
    sig: &syn::Signature,
    self_ty: Option<&Type>,
    assoc: &[(Ident, Type)],
    extra_caps: u8,
) -> Result<Callable> {
    if !sig.generics.params.is_empty() {
        return Err(Error::new(
            sig.generics.span(),
            "generic functions have no single native thunk; mark them `#[native(skip)]`",
        ));
    }
    let mut sig = sig.clone();
    let placeholder: Type = syn::parse_quote!(Self);
    ReplaceSelf(self_ty.unwrap_or(&placeholder), assoc).visit_signature_mut(&mut sig);
    let mut recv = Recv::None;
    let mut params = Vec::new();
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
                    _ => params.push((name.clone(), (*pt.ty).clone())),
                }
                call_params.push(param);
                call_names.push(name);
            }
        }
    }
    let ret = match &sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, t) => (**t).clone(),
    };
    if matches!(ret, Type::ImplTrait(_) | Type::Reference(_)) {
        return Err(Error::new(
            ret.span(),
            "native thunks return owned values; mark this item `#[native(skip)]`",
        ));
    }
    Ok(Callable {
        name: sig.ident.to_string(),
        recv,
        params,
        call_params,
        call_names,
        checks: Vec::new(),
        ret,
        caps,
        is_const: sig.constness.is_some(),
    })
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
        .map(|(n, t)| {
            let tr = ty_ref(t)?;
            Ok(quote!(#p::ParamDesc { name: #n, ty: #tr }))
        })
        .collect::<Result<Vec<_>>>()?;
    let ret = ty_ref(&c.ret)?;
    let caps = caps_tokens(c.caps);
    let is_const = c.is_const;
    Ok(quote!(#p::FnDesc {
        name: #name,
        receiver: #p::Receiver::#recv,
        params: &[#(#params),*],
        ret: #ret,
        caps: #caps,
        is_const: #is_const,
    }))
}

/// Body of a thunk calling `c` through `target`.
fn thunk_body(c: &Callable, target: &Target, self_ty: Option<&Type>) -> Result<TokenStream> {
    let p = p();
    let mut decode = Vec::new();
    let mut arg_slots = vec![quote!(0usize)];
    let recv_ty = self_ty.cloned();
    let decoded_recv = matches!(target, Target::Path(_)) && c.recv != Recv::None;
    if decoded_recv {
        let st = recv_ty.as_ref().expect("receiver type");
        arg_slots.push(quote!(<#st as #p::ApiType>::SLOTS));
        decode.push(quote! {
            #[allow(unused_mut)]
            let mut __recv: #st = <#st as #p::ApiValue>::read::<__A>(
                __cx, &__args[__at..__at + <#st as #p::ApiType>::SLOTS], __at)?;
            __at += <#st as #p::ApiType>::SLOTS;
        });
    }
    let mut call_args = Vec::new();
    for (i, param) in c.call_params.iter().enumerate() {
        let var = format_ident!("__p{}", i);
        match param {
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
                        <::mirui::__alloc::string::String as #p::ApiValue>::read::<__A>(
                            __cx, &__args[__at..__at + 1], __at)?;
                    __at += 1;
                });
                call_args.push(quote!(&#var));
            }
            Param::ByRef(t) | Param::ByValue(t) => {
                arg_slots.push(quote!(<#t as #p::ApiType>::SLOTS));
                decode.push(quote! {
                    let #var: #t = <#t as #p::ApiValue>::read::<__A>(
                        __cx, &__args[__at..__at + <#t as #p::ApiType>::SLOTS], __at)?;
                    __at += <#t as #p::ApiType>::SLOTS;
                });
                if matches!(param, Param::ByRef(_)) {
                    call_args.push(quote!(&#var));
                } else {
                    call_args.push(quote!(#var));
                }
            }
        }
    }
    let checks = precheck_tokens(c, target)?;
    let name = format_ident!("{}", c.name);
    let ret = &c.ret;
    let call = match target {
        Target::Path(path) => {
            let recv = match c.recv {
                Recv::None => None,
                Recv::Value => Some(quote!(__recv)),
                Recv::Ref => Some(quote!(&__recv)),
                Recv::RefMut => Some(quote!(&mut __recv)),
            };
            let all = recv.into_iter().chain(call_args);
            quote!(#path::#name(#(#all),*))
        }
        Target::Free => quote!(#name(#(#call_args),*)),
        Target::Commands => quote!(__A::commands(__cx)?.#name(#(#call_args),*)),
        Target::Model(m) => {
            let access = if c.recv == Recv::RefMut {
                quote!(__A::world_mut(__cx)?.resource_mut::<#m>())
            } else {
                quote!(__A::world(__cx)?.resource::<#m>())
            };
            quote!(#access.ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?.#name(#(#call_args),*))
        }
    };
    let write_back = if decoded_recv && c.recv == Recv::RefMut {
        let st = recv_ty.as_ref().expect("receiver type");
        quote! {
            <#st as #p::ApiValue>::write::<__A>(__recv, __cx, &mut __out[..<#st as #p::ApiType>::SLOTS])?;
            __o = <#st as #p::ApiType>::SLOTS;
        }
    } else {
        quote!()
    };
    let out_recv = if decoded_recv && c.recv == Recv::RefMut {
        let st = recv_ty.as_ref().expect("receiver type");
        quote!(<#st as #p::ApiType>::SLOTS)
    } else {
        quote!(0usize)
    };
    Ok(quote! {
        #p::__check_slots::<__A>(#(#arg_slots)+*, __args.len())?;
        #p::__check_slots::<__A>(#out_recv + <#ret as #p::ApiType>::SLOTS, __out.len())?;
        #[allow(unused_mut, unused_variables, unused_assignments)]
        let mut __at = 0usize;
        #(#decode)*
        #checks
        let __r: #ret = #call;
        #[allow(unused_mut, unused_assignments)]
        let mut __o = 0usize;
        #write_back
        <#ret as #p::ApiValue>::write::<__A>(__r, __cx, &mut __out[__o..])?;
        Ok(())
    })
}

/// Rewrites a check expression over the decoded thunk variables.
struct CheckVars<'a> {
    names: &'a [String],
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
                let var = format_ident!("__p{}", i);
                *expr = syn::parse_quote!(#var);
                return;
            }
        }
        syn::visit_mut::visit_expr_mut(self, expr);
    }
}

fn precheck_tokens(c: &Callable, target: &Target) -> Result<TokenStream> {
    let p = p();
    let recv = match target {
        Target::Path(_) if c.recv != Recv::None => Some(quote!(__recv)),
        Target::Model(m) => Some(quote! {
            *__A::world(__cx)?
                .resource::<#m>()
                .ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?
        }),
        _ => None,
    };
    let mut out = Vec::new();
    for (cond, trap) in &c.checks {
        let mut cond = cond.clone();
        let mut vars = CheckVars {
            names: &c.call_names,
            recv: recv.clone(),
            error: None,
        };
        vars.visit_expr_mut(&mut cond);
        if let Some(e) = vars.error {
            return Err(e);
        }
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
    fragment_with(marker, generics, desc_ty, desc, thunks, TokenStream::new())
}

/// [`fragment`] with extra items in the `NativeFragment` impl.
fn fragment_with(
    marker: &Ident,
    generics: &syn::Generics,
    desc_ty: TokenStream,
    desc: TokenStream,
    thunks: Vec<(Ident, TokenStream)>,
    extra: TokenStream,
) -> TokenStream {
    let p = p();
    let type_params: Vec<_> = generics.type_params().map(|t| t.ident.clone()).collect();
    let phantom = if type_params.is_empty() {
        quote!(())
    } else {
        quote!(::core::marker::PhantomData<fn() -> (#(#type_params,)*)>)
    };
    let (impl_g, ty_g, where_g) = generics.split_for_impl();
    let thunk_items = thunks
        .iter()
        .map(|(ident, body)| thunk_fn(ident, body.clone()));
    let thunk_refs = thunks
        .iter()
        .map(|(ident, _)| quote!(Self::#ident::<__A> as #p::Thunk<__A>));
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
            fn thunks<__A: #p::NativeAbi>() -> &'static [#p::Thunk<__A>] {
                const { &[#(#thunk_refs),*] }
            }
            #extra
        }
    }
}

/// Generics without lifetimes, with `ApiValue + Clone + 'static` added to
/// every type parameter.
fn fragment_generics(generics: &syn::Generics) -> syn::Generics {
    let p = p();
    let mut g = generics.clone();
    g.params = g
        .params
        .into_iter()
        .filter(|param| !matches!(param, syn::GenericParam::Lifetime(_)))
        .collect();
    for param in g.type_params_mut() {
        param.bounds.push(syn::parse_quote!(#p::ApiValue));
        param.bounds.push(syn::parse_quote!(::core::clone::Clone));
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
    let is_commands = self_ident == "DeferredCommands";
    let trait_path: Option<Path> = item.trait_.as_ref().map(|(_, path, _)| path.clone());
    let marker_name = args.name.clone().unwrap_or_else(|| match &trait_path {
        Some(tp) => format!(
            "{}_for_{}",
            tp.segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default(),
            self_ident
        ),
        None => self_ident.to_string(),
    });
    let section = if is_commands {
        "commands"
    } else if args.builders {
        "builders"
    } else if args.model {
        "model_methods"
    } else {
        "impl"
    };
    let marker = format_ident!("__native_{}_{}", section, marker_name);
    let path_tokens = match &trait_path {
        Some(tp) => quote!(<#self_ty as #tp>),
        None => quote!(<#self_ty>),
    };
    let target = if is_commands {
        Target::Commands
    } else if args.model {
        Target::Model(self_ty.clone())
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
            consts.push(quote!(#p::ConstDesc { name: #name, ty: #tr }));
            let ident = &c.ident;
            let thunk = format_ident!("__const_{}", ident);
            thunks.push((
                thunk,
                quote! {
                    #p::__check_slots::<__A>(0, __args.len())?;
                    #p::__check_slots::<__A>(<#ty as #p::ApiType>::SLOTS, __out.len())?;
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
            let mut c = analyze_sig(&f.sig, Some(&self_ty), &assoc, extra)?;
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
            if args.model {
                c.caps |= match c.recv {
                    Recv::RefMut => READ | WRITE,
                    Recv::None => 0,
                    _ => READ,
                };
            }
            if args.builders {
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
            fns.push(fn_desc(&c)?);
            let body = thunk_body(&c, &target, Some(&self_ty))?;
            thunks.push((format_ident!("__fn_{}", f.sig.ident), body));
        }
    }
    if let Some(e) = panic_errors {
        return Err(e);
    }
    let generics = fragment_generics(&item.generics);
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
    let frag = if args.builders {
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
    } else if is_commands || args.model {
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
    if args.compose {
        // fn name(world: &mut World, parent: Entity, params..) -> Entity
        let mut c = analyze_sig(&item.sig, None, &[], extra)?;
        c.checks = args.checks.clone();
        if !matches!(c.call_params.first(), Some(Param::Ctx(Ctx::WorldMut))) || c.params.is_empty()
        {
            return Err(Error::new(
                item.sig.span(),
                "an exported compose takes `world: &mut World, parent: Entity` followed by its parameters",
            ));
        }
        let params = c.params[1..]
            .iter()
            .map(|(n, t)| {
                let tr = ty_ref(t)?;
                Ok(quote!(#p::ParamDesc { name: #n, ty: #tr }))
            })
            .collect::<Result<Vec<_>>>()?;
        let name = args.name.clone().unwrap_or_else(|| ident.to_string());
        let marker = format_ident!("__native_compose_{}", ident);
        let body = thunk_body(&c, &Target::Free, None)?;
        let frag = fragment(
            &marker,
            &syn::Generics::default(),
            quote!(#p::ComposeDesc),
            quote!(#p::ComposeDesc { name: #name, params: &[#(#params),*] }),
            vec![(format_ident!("__mount"), body)],
        );
        return Ok(quote! { #item #frag });
    }
    let mut c = analyze_sig(&item.sig, None, &[], extra)?;
    c.checks = args.checks.clone();
    let mut desc_c = Callable {
        name: args.name.clone().unwrap_or_else(|| ident.to_string()),
        ..c
    };
    let desc = fn_desc(&desc_c)?;
    desc_c.name = ident.to_string();
    let body = thunk_body(&desc_c, &Target::Free, None)?;
    let marker = format_ident!("__native_fn_{}", ident);
    let frag = fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::FnDesc),
        desc,
        vec![(format_ident!("__call"), body)],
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

fn field_list(fields: &Fields) -> Result<(TokenStream, TokenStream, Vec<FieldInfo>)> {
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
        descs.push(quote!(#p::FieldDesc { name: #name, ty: #tr }));
        list.push((name, f.ty.clone(), access));
    }
    Ok((shape, quote!(&[#(#descs),*]), list))
}

fn expand_type(args: Args, input: DeriveInput) -> Result<TokenStream> {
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
    let generic_names: Vec<String> = type_params.iter().map(|t| t.to_string()).collect();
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
            codec = if args.ty_only {
                quote!()
            } else {
                quote! {
                    impl #cg #p::ApiValue for #ident #ty_g #where_g {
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
                }
            };
        }
        Data::Struct(s) => {
            let (shape, fields_desc, list) = field_list(&s.fields)?;
            if args.packed {
                kind = quote!(#p::TypeKind::Packed { slots: 1, fields: #fields_desc });
                slots_expr = quote!(1usize);
                accessors = packed_accessors(ident, &list)?;
            } else {
                kind = quote!(#p::TypeKind::Struct { shape: #shape, fields: #fields_desc });
                let tys: Vec<_> = list.iter().map(|(_, t, _)| t.clone()).collect();
                slots_expr = quote!(#p::__private::sum_slots(&[#(<#tys as #p::ApiType>::SLOTS),*]));
                let reads = list.iter().map(|(_, t, access)| {
                    quote! {
                        #access: {
                            let v = <#t as #p::ApiValue>::read::<__A>(
                                __cx, &__slots[__at..__at + <#t as #p::ApiType>::SLOTS], __base + __at)?;
                            __at += <#t as #p::ApiType>::SLOTS;
                            v
                        }
                    }
                });
                let writes = list.iter().map(|(_, t, access)| {
                    quote! {
                        <#t as #p::ApiValue>::write::<__A>(
                            self.#access, __cx, &mut __out[__at..__at + <#t as #p::ApiType>::SLOTS])?;
                        __at += <#t as #p::ApiType>::SLOTS;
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
                let (shape, fields_desc, list) = field_list(&v.fields)?;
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
            generics: &[#(#generic_names),*],
            kind: #kind,
            derives: #derives_tokens,
        }),
        Vec::new(),
    ));

    let fields: Vec<(String, Type, TokenStream, bool)> = match &input.data {
        Data::Struct(s) => s
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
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
                (name, f.ty.clone(), access, is_pub(&f.vis))
            })
            .collect(),
        _ => Vec::new(),
    };

    if args.resource {
        out.extend(resource_fragment(ident, &args)?);
    }
    if args.event {
        out.extend(event_fragment(ident, &name, &args)?);
    }
    if args.widget {
        out.extend(widget_fragment(ident, &name, &args, &fields)?);
    }
    if args.component || args.enchant {
        out.extend(component_fragment(ident, &name, &args, &fields)?);
    }
    if args.model {
        out.extend(model_fragment(ident, &name, &fields)?);
    }

    let mut item = input;
    strip_field_attrs(&mut item);
    Ok(quote! {
        #item
        #out
    })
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

/// Getter `field(self)` and setter `set_field(&mut self, value)` callables for
/// a one-slot packed struct.
fn packed_accessors(ident: &Ident, list: &[FieldInfo]) -> Result<TokenStream> {
    let p = p();
    let self_ty: Type = syn::parse_quote!(#ident);
    let self_tr = ty_ref(&self_ty)?;
    let mut fns = Vec::new();
    let mut thunks = Vec::new();
    for (name, ty, access) in list {
        let tr = ty_ref(ty)?;
        let set_name = format!("set_{name}");
        fns.push(quote!(#p::FnDesc {
            name: #name, receiver: #p::Receiver::Value, params: &[],
            ret: #tr, caps: #p::Caps::PURE, is_const: true,
        }));
        fns.push(quote!(#p::FnDesc {
            name: #set_name, receiver: #p::Receiver::RefMut,
            params: &[#p::ParamDesc { name: "value", ty: #tr }],
            ret: #p::TyRef::Unit, caps: #p::Caps::PURE, is_const: false,
        }));
        thunks.push((
            format_ident!("__get_{}", name),
            quote! {
                #p::__check_slots::<__A>(1, __args.len())?;
                #p::__check_slots::<__A>(<#ty as #p::ApiType>::SLOTS, __out.len())?;
                let __v: #ident = <#ident as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                <#ty as #p::ApiValue>::write::<__A>(__v.#access, __cx, __out)
            },
        ));
        thunks.push((
            format_ident!("__set_{}", name),
            quote! {
                #p::__check_slots::<__A>(1 + <#ty as #p::ApiType>::SLOTS, __args.len())?;
                #p::__check_slots::<__A>(1, __out.len())?;
                let mut __v: #ident = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                __v.#access = <#ty as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                <#ident as #p::ApiValue>::write::<__A>(__v, __cx, __out)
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
    let mut thunks = vec![(
        format_ident!("__get"),
        quote! {
            #p::__check_slots::<__A>(0, __args.len())?;
            #p::__check_slots::<__A>(<#ident as #p::ApiType>::SLOTS, __out.len())?;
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
                #p::__check_slots::<__A>(<#ident as #p::ApiType>::SLOTS, __args.len())?;
                #p::__check_slots::<__A>(0, __out.len())?;
                let __v: #ident = <#ident as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                __A::world_mut(__cx)?.insert_resource(__v);
                Ok(())
            },
        ));
    }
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
            #p::__check_slots::<__A>(0, __args.len())?;
            #p::__check_slots::<__A>(<#ident as #p::ApiType>::SLOTS, __out.len())?;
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
                    #p::__check_slots::<__A>(1 + <#ident as #p::ApiType>::SLOTS, __args.len())?;
                    #p::__check_slots::<__A>(0, __out.len())?;
                    let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                    let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                    __A::commands(__cx)?.emit(__e, __v);
                    Ok(())
                },
            ),
        );
    }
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
        }),
        thunks,
    ))
}

fn prop_fields(
    fields: &[(String, Type, TokenStream, bool)],
) -> impl Iterator<Item = &(String, Type, TokenStream, bool)> {
    fields.iter().filter(|f| f.3)
}

fn widget_fragment(
    ident: &Ident,
    name: &str,
    args: &Args,
    fields: &[(String, Type, TokenStream, bool)],
) -> Result<TokenStream> {
    let p = p();
    let direction = match args.direction.as_deref().unwrap_or("row") {
        "row" => quote!(Row),
        "column" => quote!(Column),
        "stack" => quote!(Stack),
        other => {
            return Err(Error::new(
                Span::call_site(),
                format!("unknown direction `{other}`"),
            ));
        }
    };
    let children = match args.children.as_deref().unwrap_or("none") {
        "none" => quote!(None),
        "single" => quote!(Single),
        "many" => quote!(Many),
        other => {
            return Err(Error::new(
                Span::call_site(),
                format!("unknown children rule `{other}`"),
            ));
        }
    };
    let greedy = args.greedy;
    let primary = match &args.primary {
        Some(s) => quote!(Some(#s)),
        None => quote!(None),
    };
    let events = &args.events;
    let mut props = Vec::new();
    let mut thunks = vec![(
        format_ident!("__spawn"),
        quote! {
            #p::__check_slots::<__A>(1, __args.len())?;
            #p::__check_slots::<__A>(1, __out.len())?;
            let __parent = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
            let __e = #p::__private::spawn_widget::<#ident>(
                __A::world_mut(__cx)?,
                __parent,
                #p::__private::DefaultDirection::#direction,
                #greedy,
            );
            <#p::__private::Entity as #p::ApiValue>::write::<__A>(__e, __cx, __out)
        },
    )];
    for (fname, ty, access, _) in prop_fields(fields) {
        let tr = ty_ref(ty)?;
        props.push(
            quote!(#p::PropDesc { name: #fname, ty: #tr, reactive: true, responsive: false }),
        );
        thunks.push((
            format_ident!("__prop_{}", fname),
            quote! {
                #p::__check_slots::<__A>(1 + <#ty as #p::ApiType>::SLOTS, __args.len())?;
                #p::__check_slots::<__A>(0, __out.len())?;
                let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
                let __v: #ty = <#ty as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
                let __world = __A::world_mut(__cx)?;
                __world
                    .get_mut::<#ident>(__e)
                    .ok_or_else(|| __A::trap(#p::NativeTrap::MissingComponent))?
                    .#access = __v;
                __world.mark_subtree_dirty(__e);
                Ok(())
            },
        ));
    }
    let marker = format_ident!("__native_widget_{}", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::WidgetDesc),
        quote!(#p::WidgetDesc {
            name: #name,
            primary_prop: #primary,
            default_direction: #p::__private::DefaultDirection::#direction,
            greedy_viewport: #greedy,
            children: #p::ChildRule::#children,
            props: &[#(#props),*],
            events: &[#(#events),*],
        }),
        thunks,
    ))
}

fn component_fragment(
    ident: &Ident,
    name: &str,
    args: &Args,
    fields: &[(String, Type, TokenStream, bool)],
) -> Result<TokenStream> {
    let p = p();
    if !args.builders && fields.iter().any(|f| !f.3) {
        return Err(Error::new(
            ident.span(),
            "an exported component without `builders` constructs from all of its fields, so every field must be `pub`",
        ));
    }
    let kind = if args.enchant {
        quote!(Enchant)
    } else {
        quote!(Component)
    };
    let id_ref = args.id_ref;
    let before_props = args.before_props;
    let mut thunks = Vec::new();
    let (params, builders, extra) = if args.builders {
        let b = format_ident!("__native_builders_{}", ident);
        (
            quote!(<#b as #p::NativeFragment>::DESC.ctor),
            quote!(<#b as #p::NativeFragment>::DESC.builders),
            quote! {
                fn push_thunks<__A: #p::NativeAbi>(
                    out: &mut ::mirui::__alloc::vec::Vec<#p::Thunk<__A>>,
                ) {
                    <#b as #p::NativeFragment>::push_thunks::<__A>(out);
                    out.extend_from_slice(Self::thunks::<__A>());
                }
            },
        )
    } else {
        let mut params = Vec::new();
        let mut decode = Vec::new();
        let mut slots = vec![quote!(0usize)];
        let mut inits = Vec::new();
        for (fname, ty, access, _) in fields {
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
                #p::__check_slots::<__A>(#(#slots)+*, __args.len())?;
                #p::__check_slots::<__A>(<#ident as #p::ApiType>::SLOTS, __out.len())?;
                #[allow(unused_mut, unused_assignments)]
                let mut __at = 0usize;
                #(#decode)*
                <#ident as #p::ApiValue>::write::<__A>(#ident { #(#inits),* }, __cx, __out)
            },
        ));
        (quote!(&[#(#params),*]), quote!(&[]), TokenStream::new())
    };
    thunks.push((
        format_ident!("__insert"),
        quote! {
            #p::__check_slots::<__A>(1 + <#ident as #p::ApiType>::SLOTS, __args.len())?;
            #p::__check_slots::<__A>(0, __out.len())?;
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, &__args[..1], 0)?;
            let __v = <#ident as #p::ApiValue>::read::<__A>(__cx, &__args[1..], 1)?;
            __A::commands(__cx)?.insert(__e, __v);
            Ok(())
        },
    ));
    thunks.push((
        format_ident!("__remove"),
        quote! {
            #p::__check_slots::<__A>(1, __args.len())?;
            #p::__check_slots::<__A>(0, __out.len())?;
            let __e = <#p::__private::Entity as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
            __A::commands(__cx)?.remove::<#ident>(__e);
            Ok(())
        },
    ));
    let marker = format_ident!("__native_component_{}", ident);
    Ok(fragment_with(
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
        }),
        thunks,
        extra,
    ))
}

fn model_fragment(
    ident: &Ident,
    name: &str,
    fields: &[(String, Type, TokenStream, bool)],
) -> Result<TokenStream> {
    let p = p();
    let mut descs = Vec::new();
    let mut thunks = Vec::new();
    for (fname, ty, access, _) in prop_fields(fields) {
        let tr = ty_ref(ty)?;
        descs.push(quote!(#p::FieldDesc { name: #fname, ty: #tr }));
        thunks.push((
            format_ident!("__get_{}", fname),
            quote! {
                #p::__check_slots::<__A>(0, __args.len())?;
                #p::__check_slots::<__A>(<#ty as #p::ApiType>::SLOTS, __out.len())?;
                let __v: #ty = ::core::clone::Clone::clone(
                    &__A::world(__cx)?
                        .resource::<#ident>()
                        .ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?
                        .#access,
                );
                <#ty as #p::ApiValue>::write::<__A>(__v, __cx, __out)
            },
        ));
        thunks.push((
            format_ident!("__set_{}", fname),
            quote! {
                #p::__check_slots::<__A>(<#ty as #p::ApiType>::SLOTS, __args.len())?;
                #p::__check_slots::<__A>(0, __out.len())?;
                let __v: #ty = <#ty as #p::ApiValue>::read::<__A>(__cx, __args, 0)?;
                __A::world_mut(__cx)?
                    .resource_mut::<#ident>()
                    .ok_or_else(|| __A::trap(#p::NativeTrap::MissingResource))?
                    .#access = __v;
                Ok(())
            },
        ));
    }
    let marker = format_ident!("__native_model_{}", ident);
    Ok(fragment(
        &marker,
        &syn::Generics::default(),
        quote!(#p::ModelDesc),
        quote!(#p::ModelDesc { name: #name, fields: &[#(#descs),*], methods: &[] }),
        thunks,
    ))
}

// ---------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------

struct Manifest {
    vis: Visibility,
    name: Ident,
    namespace: Option<LitStr>,
    version: Expr,
    sections: Vec<(Ident, Vec<Type>)>,
}

impl Parse for Manifest {
    fn parse(input: ParseStream) -> Result<Self> {
        let vis: Visibility = input.parse()?;
        let name: Ident = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut namespace = None;
        let mut version: Expr = syn::parse_quote!(0);
        let mut sections = Vec::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "namespace" => {
                    input.parse::<Token![=]>()?;
                    namespace = Some(input.parse()?);
                }
                "version" => {
                    input.parse::<Token![=]>()?;
                    version = input.parse()?;
                }
                "types" | "impls" | "fns" | "resources" | "commands" | "events" | "widgets"
                | "components" | "models" | "composes" => {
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
            version,
            sections,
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
        let fns = markers("fns", "fn")?;
        let resources = markers("resources", "resource")?;
        let commands = markers("commands", "commands")?;
        let events = markers("events", "event")?;
        let widgets = markers("widgets", "widget")?;
        let components = markers("components", "component")?;
        let models = markers("models", "model")?;
        let model_methods = markers("models", "model_methods")?;
        let composes = markers("composes", "compose")?;

        let desc = |list: &[Type]| quote!(&[#(<#list as #p::NativeFragment>::DESC),*]);
        let types_d = desc(&types);
        let impls_d = desc(&impls);
        let fns_d = desc(&fns);
        let resources_d = desc(&resources);
        let events_d = desc(&events);
        let widgets_d = desc(&widgets);
        let components_d = desc(&components);
        let composes_d = desc(&composes);
        let models_d = models.iter().zip(&model_methods).map(|(f, mm)| {
            quote!(#p::ModelDesc {
                methods: <#mm as #p::NativeFragment>::DESC,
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
        order.extend(fns.iter().cloned());
        order.extend(resources.iter().cloned());
        order.extend(commands.iter().cloned());
        order.extend(events.iter().cloned());
        order.extend(widgets.iter().cloned());
        order.extend(components.iter().cloned());
        for (f, mm) in models.iter().zip(&model_methods) {
            order.push(f.clone());
            order.push(mm.clone());
        }
        order.extend(composes.iter().cloned());
        let vis = &m.vis;
        let name = &m.name;
        Ok(quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #vis struct #name;

            const _: () = {
                const COMMANDS_LEN: usize = #cmd_len;
                const COMMANDS: [#p::FnDesc; COMMANDS_LEN] = {
                    let mut out = [#p::__private::PLACEHOLDER_FN; COMMANDS_LEN];
                    #[allow(unused_mut, unused_variables, unused_assignments)]
                    let mut at = 0usize;
                    #(#cmd_copy)*
                    out
                };
                const DESC: #p::ApiDescription = #p::ApiDescription {
                    namespace: #ns,
                    version: #version,
                    fingerprint: 0,
                    types: #types_d,
                    impls: #impls_d,
                    fns: #fns_d,
                    resources: #resources_d,
                    commands: &COMMANDS,
                    events: #events_d,
                    widgets: #widgets_d,
                    components: #components_d,
                    models: &[#(#models_d),*],
                    composes: #composes_d,
                }
                .sealed();

                impl #p::NativeApi for #name {
                    fn description() -> &'static #p::ApiDescription {
                        &DESC
                    }
                    fn thunks<__A: #p::NativeAbi>() -> ::mirui::__alloc::vec::Vec<#p::Thunk<__A>> {
                        let mut out = ::mirui::__alloc::vec::Vec::new();
                        #(<#order as #p::NativeFragment>::push_thunks::<__A>(&mut out);)*
                        out
                    }
                }
            };
        })
    });
    result.unwrap_or_else(Error::into_compile_error)
}
