//! Items declared inside function bodies (`fn`, `struct`, `enum`, `const`,
//! `static`, `use`, `impl`, ...).
//!
//! Each block that declares items gets a hidden module holding them. Names
//! are looked up in the hidden module first, then in the enclosing blocks'
//! modules, then in the module of the function, as rustc scopes them;
//! `self` and `super` keep meaning the enclosing named module.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::Visit;

use super::{Builder, Crate, Def, DefAttrs, DefId, DefKind, ItemNode};
use crate::diag::{FileId, Span};

#[derive(Clone, Debug, Default)]
pub struct BlockScopes {
    /// The hidden module of each block declaring items, by the block's span.
    pub modules: BTreeMap<Span, DefId>,
    /// The enclosing scope of each hidden module: the hidden module of the
    /// enclosing block, or the module of the function.
    pub parents: BTreeMap<DefId, DefId>,
    /// Items moved into a hidden module, by span.
    pub items: BTreeSet<Span>,
}

impl Crate {
    /// The scope enclosing a hidden block module.
    pub fn lexical_parent(&self, module: DefId) -> Option<DefId> {
        self.blocks.parents.get(&module).copied()
    }

    /// The named module a scope belongs to (`module` itself unless it is
    /// a hidden block module).
    pub fn named_module(&self, mut module: DefId) -> DefId {
        while let Some(p) = self.lexical_parent(module) {
            module = p;
        }
        module
    }

    /// The hidden module of the block at `span`, if it declares items.
    pub fn block_module(&self, span: Span) -> Option<DefId> {
        self.blocks.modules.get(&span).copied()
    }

    /// `true` for an item declared in a block and moved into its hidden
    /// module.
    pub fn is_block_item(&self, span: Span) -> bool {
        self.blocks.items.contains(&span)
    }
}

/// The blocks directly nested in a statement, not inside items.
#[derive(Default)]
struct NestedBlocks<'a>(Vec<&'a syn::Block>);

impl<'a> Visit<'a> for NestedBlocks<'a> {
    fn visit_block(&mut self, b: &'a syn::Block) {
        self.0.push(b);
    }
    fn visit_item(&mut self, _: &'a syn::Item) {}
}

impl Builder<'_> {
    /// Give every block of the functions defined from `from` on that
    /// declares items its hidden module, including blocks of the functions
    /// declared that way.
    pub(super) fn collect_block_items(&mut self, from: usize, scopes: &mut BlockScopes) {
        let mut i = from;
        while i < self.defs.len() {
            if let ItemNode::Fn { body: Some(b), .. } = &self.defs[i].node {
                let b = b.clone();
                let (module, file) = (self.defs[i].module, self.defs[i].file);
                self.scan_block(DefId(self.def_offset + i as u32), module, file, &b, scopes);
            }
            i += 1;
        }
    }

    fn scan_block(
        &mut self,
        owner: DefId,
        outer: DefId,
        file: FileId,
        b: &syn::Block,
        scopes: &mut BlockScopes,
    ) {
        let items: Vec<syn::Item> = b
            .stmts
            .iter()
            .filter_map(|s| match s {
                syn::Stmt::Item(i) => Some(i.clone()),
                _ => None,
            })
            .collect();
        let scope = if items.is_empty() {
            outer
        } else {
            let span = Span::of_node(file, b);
            let id = self.new_def(Def {
                kind: DefKind::Mod,
                name: String::new(),
                parent: Some(owner),
                module: outer,
                file,
                span,
                public: false,
                attrs: DefAttrs::default(),
                node: ItemNode::Mod {
                    items: Vec::new(),
                    uses: Vec::new(),
                },
            });
            self.def_mut(id).module = id;
            scopes.modules.insert(span, id);
            scopes.parents.insert(id, outer);
            for item in &items {
                scopes.items.insert(Span::of_node(file, item));
            }
            let path = self.sources.path(file).to_string();
            self.collect_items(id, file, &path, items);
            id
        };
        let mut nested = NestedBlocks::default();
        for s in &b.stmts {
            if !matches!(s, syn::Stmt::Item(_)) {
                nested.visit_stmt(s);
            }
        }
        for inner in nested.0 {
            self.scan_block(owner, scope, file, inner, scopes);
        }
    }
}
