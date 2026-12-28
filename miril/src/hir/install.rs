//! `#[install] fn f(app: &mut Setup<'_>, ..) { body }` as typed code
//! compiles it: a function of its installation parameters whose
//! registrations on `app` are built-in calls the code generator turns into
//! the module's setup operations.
//!
//! - `app.add_system(path::system(args..))` and
//!   `app.add_timer(path::timer(args..))` register the module's `#[system]`
//!   or `#[timer]` at `path` with its installation arguments;
//! - `app.with_widget(ui!(compose Name))` registers nothing at run time:
//!   the module declares its niches when it loads;
//! - `app.with_style_sheet(sheet)` moves the native sheet into the
//!   module's installation.
//!
//! Chains (`app.add_system(a).add_timer(b)`) register in order. Unsupported
//! uses of `app` return `None` so downstream checking reports a diagnostic.

use quote::quote;
use syn::visit_mut::VisitMut;
use syn::{Expr, ItemFn};

use crate::compose::{ComposeParamKind, parse_role_type};

/// The function typed code compiles for the `#[install]` function `f`, when
/// it is one typed code compiles.
pub fn desugar(
    f: &ItemFn,
    locals: &super::system::Locals,
    described: &super::system::Described,
) -> Option<ItemFn> {
    if !super::has_attr(&f.attrs, "install")
        || super::ROLE_ATTRS
            .iter()
            .any(|r| *r != "install" && super::has_attr(&f.attrs, r))
        || !f.sig.generics.params.is_empty()
        || !matches!(f.sig.output, syn::ReturnType::Default)
    {
        return None;
    }
    let mut inputs = f.sig.inputs.iter();
    let syn::FnArg::Typed(first) = inputs.next()? else {
        return None;
    };
    let syn::Pat::Ident(setup) = first.pat.as_ref() else {
        return None;
    };
    let is_setup = matches!(first.ty.as_ref(), syn::Type::Reference(r)
        if r.mutability.is_some()
            && matches!(r.elem.as_ref(), syn::Type::Path(p)
                if p.path.segments.last().is_some_and(|s| s.ident == "Setup")));
    if !is_setup {
        return None;
    }
    let scalar = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.get_ident().is_some_and(|i| ["bool", "i32", "u32", "Fixed"].iter().any(|s| i == s)))
    };
    for input in inputs {
        let syn::FnArg::Typed(pt) = input else {
            return None;
        };
        let typed = match parse_role_type(&pt.ty) {
            Ok(ComposeParamKind::ModelRead(syn::Type::Path(p))) => {
                p.path
                    .get_ident()
                    .is_some_and(|i| locals.is_model(&i.to_string()))
                    || p.path
                        .segments
                        .last()
                        .is_some_and(|s| described.models.contains(&s.ident.to_string()))
            }
            Ok(ComposeParamKind::Plain(ty)) => {
                scalar(&ty) && matches!(pt.pat.as_ref(), syn::Pat::Ident(_))
            }
            _ => false,
        };
        if !typed {
            return None;
        }
    }
    let mut body = (*f.block).clone();
    let mut rewrite = Registrations {
        setup: &setup.ident,
        ok: true,
    };
    rewrite.visit_block_mut(&mut body);
    if !rewrite.ok || mentions(quote!(#body), &setup.ident.to_string()) {
        return None;
    }
    let mut out = f.clone();
    out.attrs.retain(|a| {
        !a.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "install")
    });
    out.sig.inputs = f.sig.inputs.iter().skip(1).cloned().collect();
    *out.block = body;
    Some(out)
}

struct Registrations<'a> {
    setup: &'a syn::Ident,
    ok: bool,
}

impl Registrations<'_> {
    /// The registrations of a method chain on `app`, in order.
    fn chain<'e>(&self, e: &'e Expr, out: &mut Vec<&'e syn::ExprMethodCall>) -> bool {
        match e {
            Expr::Path(p) => p.path.is_ident(self.setup),
            Expr::Paren(p) => self.chain(&p.expr, out),
            Expr::MethodCall(m) => {
                if !self.chain(&m.receiver, out) {
                    return false;
                }
                out.push(m);
                true
            }
            _ => false,
        }
    }

    fn registration(&mut self, m: &syn::ExprMethodCall) -> Expr {
        let sp = m.method.span();
        let factory = |kind: &str| -> Option<(syn::Path, Vec<Expr>)> {
            let [Expr::Call(call)] = m.args.iter().collect::<Vec<_>>()[..] else {
                return None;
            };
            let Expr::Path(p) = call.func.as_ref() else {
                return None;
            };
            let mut path = p.path.clone();
            let last = path.segments.pop()?.into_value();
            if last.ident != kind || path.segments.is_empty() {
                return None;
            }
            // `a::b::system` without the trailing `::`.
            let module = path.segments.pop()?.into_value();
            path.segments.push(module);
            Some((path, call.args.iter().cloned().collect()))
        };
        match m.method.to_string().as_str() {
            "add_system" | "add_timer" => {
                let kind = if m.method == "add_system" {
                    "system"
                } else {
                    "timer"
                };
                match factory(kind) {
                    Some((path, args)) => {
                        let kind = syn::Ident::new(kind, sp);
                        syn::parse_quote_spanned!(sp=> __mirui_setup!(#kind, #path #(, #args)*))
                    }
                    None => {
                        self.ok = false;
                        syn::parse_quote!(())
                    }
                }
            }
            "with_widget" => {
                // `ui!(compose Name)` registers niches at load time;
                // `path::view()` registers module `#[view]`s from Section 20
                // when the module loads.
                let is_niche = m.args.len() == 1
                    && matches!(&m.args[0], Expr::Macro(mac)
                        if mac.mac.path.segments.last().is_some_and(|s| s.ident == "ui"));
                let is_view = factory("view").is_some_and(|(_, args)| args.is_empty());
                if !is_niche && !is_view {
                    self.ok = false;
                }
                syn::parse_quote_spanned!(sp=> ())
            }
            "add_view" | "with_view" => {
                let is_view_call = factory("view").is_some_and(|(_, args)| args.is_empty());
                let is_view_path = m.args.len() == 1 && matches!(&m.args[0], Expr::Path(_));
                if !is_view_call && !is_view_path {
                    self.ok = false;
                }
                syn::parse_quote_spanned!(sp=> ())
            }
            "with_style_sheet" => {
                let args = &m.args;
                syn::parse_quote_spanned!(sp=> __mirui_setup!(style_sheet, #args))
            }
            _ => {
                self.ok = false;
                syn::parse_quote!(())
            }
        }
    }
}

impl VisitMut for Registrations<'_> {
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        let mut calls = Vec::new();
        if matches!(e, Expr::MethodCall(_)) && self.chain(e, &mut calls) {
            let calls: Vec<syn::ExprMethodCall> = calls.into_iter().cloned().collect();
            let mut regs: Vec<Expr> = Vec::new();
            for call in &calls {
                let mut call = call.clone();
                for arg in call.args.iter_mut() {
                    self.visit_expr_mut(arg);
                }
                regs.push(self.registration(&call));
            }
            *e = syn::parse_quote!({ #(#regs;)* });
            return;
        }
        syn::visit_mut::visit_expr_mut(self, e);
    }
}

/// Whether `tokens` name `ident` anywhere.
fn mentions(tokens: proc_macro2::TokenStream, ident: &str) -> bool {
    tokens.into_iter().any(|t| match t {
        proc_macro2::TokenTree::Ident(i) => i == ident,
        proc_macro2::TokenTree::Group(g) => mentions(g.stream(), ident),
        _ => false,
    })
}
