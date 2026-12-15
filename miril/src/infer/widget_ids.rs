//! Literal widget ids occupy the same registry across compose calls. Keep a
//! summary per tree so repeated calls point to the two instantiations.
use std::collections::{BTreeMap, btree_map::Entry};

use crate::diag::{Diagnostic, Diagnostics, SourceMap, Span, codes};
use crate::thir::{ExprKind, FnId, Program, UiNode};

#[derive(Clone, Copy)]
struct Binding {
    site: Span,
    declaration: Span,
}
type Ids<'a> = BTreeMap<&'a str, Binding>;

pub(super) fn check(program: &Program, sources: &SourceMap, diags: &mut Diagnostics) {
    let mut trees = Trees {
        program,
        sources,
        diags,
        known: BTreeMap::new(),
    };
    for id in program.fn_ids() {
        trees.summarize(id);
    }
}

struct Trees<'a, 'd> {
    program: &'a Program,
    sources: &'a SourceMap,
    diags: &'d mut Diagnostics,
    known: BTreeMap<FnId, Ids<'a>>,
}

impl<'a> Trees<'a, '_> {
    fn summarize(&mut self, id: FnId) {
        let mut body = &self.program.func(id).body.value.kind;
        if let ExprKind::Block(block) = body
            && let Some(tail) = &block.tail
        {
            body = &tail.kind;
        }
        let ExprKind::Ui(tree) = body else { return };
        // A recursive edge cannot establish a new unconditional binding.
        let Entry::Vacant(entry) = self.known.entry(id) else {
            return;
        };
        entry.insert(Ids::new());
        let mut ids = Ids::new();
        self.collect(&tree.nodes, &mut ids);
        self.known.insert(id, ids);
    }

    fn collect(&mut self, nodes: &'a [UiNode], ids: &mut Ids<'a>) {
        for node in nodes {
            match node {
                UiNode::Widget(widget) => {
                    if let Some((name, span)) = &widget.literal_id {
                        register(
                            ids,
                            name,
                            Binding {
                                site: *span,
                                declaration: *span,
                            },
                            self.sources,
                            self.diags,
                        );
                    }
                    self.collect(&widget.children, ids);
                }
                UiNode::Compose(call) => {
                    self.summarize(call.callee);
                    if let Some(bindings) = self.known.get(&call.callee) {
                        for (&name, binding) in bindings {
                            register(
                                ids,
                                name,
                                Binding {
                                    site: call.span,
                                    ..*binding
                                },
                                self.sources,
                                self.diags,
                            );
                        }
                    }
                }
                // Conditional arms and walk iterations may never mount. Check
                // each subtree internally and let the registry check actual reuse.
                UiNode::Branches(branches) => {
                    for arm in &branches.arms {
                        self.collect(arm, &mut Ids::new());
                    }
                }
                UiNode::Walk(w) => self.collect(&w.body, &mut Ids::new()),
                UiNode::ListWalk(w) => self.collect(&w.body, &mut Ids::new()),
                UiNode::NativeCompose(_) => {}
            }
        }
    }
}

fn register<'a>(
    ids: &mut Ids<'a>,
    name: &'a str,
    next: Binding,
    sources: &SourceMap,
    diags: &mut Diagnostics,
) {
    let previous = match ids.entry(name) {
        Entry::Occupied(entry) => *entry.get(),
        Entry::Vacant(entry) => {
            entry.insert(next);
            return;
        }
    };
    let at = |s: Span| format!("{}:{}:{}", sources.path(s.file), s.line, s.col);
    let mut diagnostic = Diagnostic::error(
        codes::DUPLICATE_WIDGET_ID,
        next.site,
        format!(
            "duplicate widget id `{name}`, first registered at {}",
            at(previous.site)
        ),
    );
    if next.declaration != next.site {
        diagnostic = diagnostic.note(format!("id declared at {}", at(next.declaration)));
    }
    diags.push(diagnostic);
}
