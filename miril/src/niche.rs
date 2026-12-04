//! `ui!(compose Name ...)` declarations shared by `mirui-macros` and `mircc`.

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, Token, Type};
use xrune::ds_node::{DsTree, DsTreeRef};

use crate::binding::{NICHE_ROLES, RoleKind};
use crate::ui::{UiNodeIr, lower_nodes};

/// The tokens after the leading `compose` keyword of a `ui!` invocation.
pub fn strip_compose_keyword(input: &TokenStream) -> Option<TokenStream> {
    let mut tokens = input.clone().into_iter();
    match tokens.next()? {
        TokenTree::Ident(keyword) if keyword == "compose" => Some(tokens.collect()),
        _ => None,
    }
}

/// One declaration parameter.
#[derive(Clone)]
pub struct NicheParam {
    pub name: Ident,
    /// The declared type; the inner type for a `prop!` parameter.
    pub ty: Type,
    pub prop: bool,
}

impl Parse for NicheParam {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let name: Ident = input.parse()?;
        input.parse::<Token![:]>()?;
        let ty: Type = input.parse()?;
        match NICHE_ROLES.classify(&ty, "ui!(compose ...)")? {
            Some((RoleKind::Prop, role)) => Ok(Self {
                name,
                ty: syn::parse2(role.mac.tokens.clone())?,
                prop: true,
            }),
            _ => Ok(Self {
                name,
                ty,
                prop: false,
            }),
        }
    }
}

/// A module-level declaration with its normalized template.
#[derive(Clone)]
pub struct NicheDeclIr {
    pub name: Ident,
    pub params: Vec<NicheParam>,
    pub nodes: Vec<UiNodeIr>,
}

/// Parse a `ui!(compose ...)` item.
pub fn parse_declaration(item: &syn::ItemMacro) -> syn::Result<NicheDeclIr> {
    let expected = || {
        syn::Error::new_spanned(
            &item.mac,
            "only `ui!(compose Name { .. })` declarations are accepted as module items",
        )
    };
    let tokens = strip_compose_keyword(&item.mac.tokens).ok_or_else(expected)?;
    match syn::parse2::<NicheInput>(tokens)? {
        NicheInput::Decl {
            name,
            params,
            children,
        } => Ok(NicheDeclIr {
            name,
            params,
            nodes: lower_nodes(&children)?,
        }),
        NicheInput::Expr(_) => Err(expected()),
    }
}

/// The body of `ui!(compose ...)`: a declaration or a reference to its view.
pub enum NicheInput {
    Decl {
        name: Ident,
        params: Vec<NicheParam>,
        children: Vec<DsTreeRef>,
    },
    Expr(Ident),
}

impl Parse for NicheInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let name: Ident = input.parse()?;
        if input.is_empty() {
            return Ok(Self::Expr(name));
        }

        let params = if input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            Punctuated::<NicheParam, Token![,]>::parse_terminated(&content)?
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };

        let body;
        syn::braced!(body in input);
        let mut children = Vec::new();
        while !body.is_empty() {
            let child = DsTree::parse(&body)?.into_ref();
            child.borrow_mut().set_parent(child.clone());
            children.push(child);
        }
        if children.is_empty() {
            return Err(syn::Error::new_spanned(
                &name,
                "`ui!(compose ...)` must declare at least one node (widget tree or `@@slot`)",
            ));
        }
        Ok(Self::Decl {
            name,
            params,
            children,
        })
    }
}
