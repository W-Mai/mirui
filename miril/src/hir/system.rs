//! Which `#[system]` functions the typed pipeline owns: those whose
//! parameters are queries over components declared in the same file,
//! models declared there, described resources and commands on those
//! components. The role lowering keeps the others.

use std::collections::BTreeSet;

use syn::{Item, ItemFn};

use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};

/// The `#[component]` and `#[model]` structs of one file, by name.
#[derive(Default)]
pub struct Locals {
    components: BTreeSet<String>,
    models: BTreeSet<String>,
}

/// The structs of `items` a typed `#[system]` may name.
pub fn locals(items: &[Item]) -> Locals {
    let mut locals = Locals::default();
    for item in items {
        if let Item::Struct(s) = item {
            let name = s.ident.to_string();
            if super::has_attr(&s.attrs, "component") {
                locals.components.insert(name.clone());
            }
            if super::has_attr(&s.attrs, "model") {
                locals.models.insert(name);
            }
        }
    }
    locals
}

/// Whether `f` is a `#[system]` typed code compiles: no generics, no
/// result, and every parameter a `query!` over local components, a
/// `model!` of a local model, a `res!` the API catalog describes or a
/// `commands!` used only for local components.
pub fn typed(f: &ItemFn, locals: &Locals, resources: &BTreeSet<String>) -> bool {
    let named = |ty: &syn::Type, set: &BTreeSet<String>| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && set.contains(&p.path.segments[0].ident.to_string()))
    };
    let local = |ty: &syn::Type| named(ty, &locals.components);
    super::has_attr(&f.attrs, "system")
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != "system")
            .all(|r| !super::has_attr(&f.attrs, r))
        && f.sig.generics.params.is_empty()
        && matches!(f.sig.output, syn::ReturnType::Default)
        && f.sig.inputs.iter().all(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            match parse_role_type(&pt.ty) {
                Ok(ComposeParamKind::Query(q)) => {
                    q.items.iter().all(|item| match item {
                        QueryItemIr::Entity(_) => true,
                        QueryItemIr::Component { ty, optional, .. } => !optional && local(ty),
                    }) && q.filters.iter().all(|f| local(&f.ty))
                }
                Ok(ComposeParamKind::ModelRead(ty)) => named(&ty, &locals.models),
                Ok(ComposeParamKind::ResourceRead(ty)) => matches!(&ty, syn::Type::Path(p)
                    if p.path.segments.last().is_some_and(|s| resources.contains(&s.ident.to_string()))),
                Ok(ComposeParamKind::Commands) => match pt.pat.as_ref() {
                    syn::Pat::Ident(name) => local_commands(&f.block, &name.ident, &local),
                    _ => false,
                },
                _ => false,
            }
        })
}

/// Whether every use of the `commands!` parameter `name` in `body` is a
/// command typed code stages: `despawn(e)`, `insert(e, C ..)` and
/// `remove::<C>(e)` of a local component `C`.
fn local_commands(
    body: &syn::Block,
    name: &syn::Ident,
    local: &dyn Fn(&syn::Type) -> bool,
) -> bool {
    use syn::visit::Visit;
    struct Uses<'a> {
        name: &'a syn::Ident,
        local: &'a dyn Fn(&syn::Type) -> bool,
        uses: usize,
        staged: usize,
    }
    fn constructor(e: &syn::Expr) -> Option<&syn::Path> {
        match e {
            syn::Expr::Path(p) => Some(&p.path),
            syn::Expr::Call(c) => match c.func.as_ref() {
                syn::Expr::Path(p) => Some(&p.path),
                _ => None,
            },
            syn::Expr::Struct(s) => Some(&s.path),
            syn::Expr::Paren(p) => constructor(&p.expr),
            _ => None,
        }
    }
    impl<'ast> Visit<'ast> for Uses<'_> {
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            if p.path.is_ident(self.name) {
                self.uses += 1;
            }
        }
        fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
            if let syn::Expr::Path(p) = m.receiver.as_ref()
                && p.path.is_ident(self.name)
            {
                let types: Vec<&syn::Type> = m
                    .turbofish
                    .iter()
                    .flat_map(|t| &t.args)
                    .filter_map(|a| match a {
                        syn::GenericArgument::Type(t) => Some(t),
                        _ => None,
                    })
                    .collect();
                let staged = match (
                    m.method.to_string().as_str(),
                    m.args.len(),
                    types.as_slice(),
                ) {
                    ("despawn", 1, []) => true,
                    ("remove", 1, [ty]) => (self.local)(ty),
                    ("insert", 2, []) => constructor(&m.args[1]).is_some_and(|path| {
                        (self.local)(&syn::Type::Path(syn::TypePath {
                            qself: None,
                            path: path.clone(),
                        }))
                    }),
                    _ => false,
                };
                if staged {
                    self.staged += 1;
                }
            }
            syn::visit::visit_expr_method_call(self, m);
        }
    }
    let mut uses = Uses {
        name,
        local,
        uses: 0,
        staged: 0,
    };
    uses.visit_block(body);
    uses.uses == uses.staged
}

/// Whether a parameter of a typed `#[system]` is a `query!`, `res!` or
/// `commands!`, which are no parameters of the compiled function.
pub fn is_scheduled(input: &syn::FnArg) -> bool {
    matches!(input, syn::FnArg::Typed(pt)
    if matches!(
        parse_role_type(&pt.ty),
        Ok(ComposeParamKind::Query(_)
            | ComposeParamKind::ResourceRead(_)
            | ComposeParamKind::Commands)
    ))
}
