//! `impl Trait` in return position: the function's own body decides the
//! type, as in Rust, and callers see that type (monomorphized: there is no
//! dynamic dispatch). The body is checked once, when the signature is
//! first needed, and that lowering is the one the function keeps.
//!
//! A closure bound (`impl Fn(i32) -> i32`) gives the returned closure its
//! parameter types. Supported for functions without type parameters, whose
//! body alone fixes the type; returning an iterator needs iterator values.

use std::collections::HashMap;

use crate::diag::{Span, codes};
use crate::hir::{DefId, ItemNode};
use crate::thir::{Body, Ty};

use super::expr::FnCx;
use super::{Cx, FnSig, RecvKind};

type Key = (DefId, Option<Ty>);

/// How the body's result type starts.
enum Seed {
    /// A closure with these parameter and result types.
    Closure(Vec<Ty>, Ty),
    Any,
}

#[derive(Default)]
pub(crate) struct OpaqueReturns {
    types: HashMap<Key, Ty>,
    bodies: HashMap<Key, Body>,
    active: Vec<DefId>,
    /// Set for the body lowered next.
    seed: Option<Seed>,
    /// The result type of that body, once checked.
    resolved: Option<Ty>,
}

impl Cx<'_> {
    /// The type `impl Trait` stands for in the return type of `item`.
    pub(crate) fn opaque_return(
        &mut self,
        item: DefId,
        instance: Option<&Ty>,
        receiver: Option<RecvKind>,
        params: &[Ty],
        it: &syn::TypeImplTrait,
    ) -> Ty {
        let key = (item, instance.cloned());
        if let Some(t) = self.opaque.types.get(&key) {
            return t.clone();
        }
        let def = self.krate.def(item);
        let span = Span::of_node(def.file, it);
        let fail = |cx: &mut Self, msg: &str| {
            cx.error(codes::IMPL_TRAIT, span, msg.to_string());
            cx.opaque.types.insert(key.clone(), Ty::Error);
            Ty::Error
        };
        let ItemNode::Fn { body: Some(_), .. } = &def.node else {
            return fail(
                self,
                "`impl Trait` is only supported in the return type of a function with a body",
            );
        };
        if !self.generic_params(item).is_empty() {
            return fail(
                self,
                "`impl Trait` is not supported in the return type of a generic function",
            );
        }
        if self.opaque.active.contains(&item) {
            return fail(
                self,
                "the `impl Trait` return type of this function depends on itself",
            );
        }
        let mut seed = Seed::Any;
        for b in &it.bounds {
            let syn::TypeParamBound::Trait(tb) = b else {
                continue;
            };
            let Some(seg) = tb.path.segments.last() else {
                continue;
            };
            match seg.ident.to_string().as_str() {
                "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" | "IntoIterator" => {
                    let msg = "returning an iterator is not supported in dynamic modules; return a `Vec`, or consume the chain in the function";
                    return fail(self, msg);
                }
                "Fn" | "FnMut" | "FnOnce" => {
                    if let syn::PathArguments::Parenthesized(p) = &seg.arguments {
                        let self_ty = self.self_ty_of(item, instance);
                        let args = p
                            .inputs
                            .iter()
                            .map(|t| self.lower_ty(def.module, self_ty.as_ref(), t, def.file, None))
                            .collect();
                        let ret = match &p.output {
                            syn::ReturnType::Default => Ty::Unit,
                            syn::ReturnType::Type(_, t) => {
                                self.lower_ty(def.module, self_ty.as_ref(), t, def.file, None)
                            }
                        };
                        seed = Seed::Closure(args, ret);
                    }
                }
                _ => {}
            }
        }
        let sig = FnSig {
            receiver,
            params: params.to_vec(),
            ret: Ty::Error,
        };
        let resolved_self = self.self_ty_of(item, instance);
        self.opaque.active.push(item);
        self.opaque.seed = Some(seed);
        let body = super::expr::lower_fn_body(self, item, resolved_self, &sig);
        self.opaque.active.pop();
        self.opaque.seed = None;
        let ty = self.opaque.resolved.take().unwrap_or(Ty::Error);
        self.opaque.types.insert(key.clone(), ty.clone());
        self.opaque.bodies.insert(key, body);
        ty
    }

    /// The body checked for [`Self::opaque_return`], for the instance.
    pub(crate) fn take_opaque_body(&mut self, item: DefId, instance: Option<&Ty>) -> Option<Body> {
        self.opaque.bodies.remove(&(item, instance.cloned()))
    }
}

impl FnCx<'_, '_> {
    /// Start the result type of a body checked for its `impl Trait`.
    pub(crate) fn seed_opaque_return(&mut self) {
        match self.cx.opaque.seed.take() {
            Some(Seed::Closure(args, ret)) => {
                if let Some(t) = self.closure_ty(args, ret) {
                    self.ret_ty = t;
                }
            }
            Some(Seed::Any) => self.ret_ty = self.vars.general(),
            None => return,
        }
        self.opaque_ret = true;
    }

    /// Record the result type the body fixed.
    pub(crate) fn record_opaque_return(&mut self, span: Span) {
        if !self.opaque_ret {
            return;
        }
        let mut unresolved = false;
        let ty = self.vars.resolve(&self.ret_ty, &mut unresolved);
        if unresolved && !self.tainted() {
            self.error(
                codes::TYPE_ANNOTATIONS_NEEDED,
                span,
                "cannot infer the type behind this `impl Trait`",
            );
        }
        self.cx.opaque.resolved = Some(if unresolved { Ty::Error } else { ty });
    }
}

/// The top-level `impl Trait` of a return type.
pub(crate) fn return_impl_trait(t: &syn::Type) -> Option<&syn::TypeImplTrait> {
    match t {
        syn::Type::ImplTrait(it) => Some(it),
        syn::Type::Paren(p) => return_impl_trait(&p.elem),
        syn::Type::Group(g) => return_impl_trait(&g.elem),
        _ => None,
    }
}
