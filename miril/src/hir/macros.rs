//! `macro_rules!` definitions and expansion.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;

#[derive(Clone, Debug)]
pub struct MacroDef {
    pub name: String,
    pub body: TokenStream,
}

impl MacroDef {
    pub fn parse(name: String, body: &TokenStream) -> Result<Self, String> {
        Ok(Self {
            name,
            body: body.clone(),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct MacroTable {
    defs: BTreeMap<String, MacroDef>,
}

impl MacroTable {
    pub fn insert(&mut self, def: MacroDef) {
        self.defs.insert(def.name.clone(), def);
    }

    pub fn get(&self, name: &str) -> Option<&MacroDef> {
        self.defs.get(name)
    }

    pub fn expand(&self, name: &str, _input: &TokenStream) -> Result<TokenStream, String> {
        Err(format!("macro `{name}!` cannot be expanded yet"))
    }

    pub fn expand_items(&self, name: &str, input: &TokenStream) -> Result<Vec<syn::Item>, String> {
        let tokens = self.expand(name, input)?;
        syn::parse2::<syn::File>(tokens)
            .map(|f| f.items)
            .map_err(|e| format!("expansion of `{name}!` is not a list of items: {e}"))
    }
}
