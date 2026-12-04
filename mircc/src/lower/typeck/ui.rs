//! Expressions written inside `ui!`.

use std::collections::BTreeSet;

use miril::resolve::Class;
use miril::ui::{UiNodeIr, WidgetNodeIr};
use syn::{Block, Expr, Stmt};

use super::Checker;
use super::ty::Ty;
use crate::error::CompileError;

impl Checker<'_> {
    /// Check a `#[compose]` body: its prologue, then the tree.
    pub(super) fn composition(&mut self, body: &Block) -> Result<(), CompileError> {
        self.result = Ty::Any;
        for stmt in &body.stmts {
            match stmt {
                Stmt::Local(local) => self.let_binding(local)?,
                Stmt::Expr(expr, _) => {
                    self.infer(expr, None)?;
                }
                Stmt::Macro(call) => {
                    self.macro_call(&call.mac)?;
                }
                Stmt::Item(_) => {}
            }
        }
        Ok(())
    }

    pub(super) fn ui_macro(&mut self, mac: &syn::Macro) -> Result<(), CompileError> {
        // Syntax errors are reported by lowering.
        let Ok(mut tree) = miril::ui::parse_ui(mac.tokens.clone()) else {
            return Ok(());
        };
        // `${ name }` reads a `prop!` parameter or an `animated!` binding.
        let props: BTreeSet<String> = self
            .locals
            .iter()
            .filter(|(_, ty)| matches!(ty, Ty::Prop(_)))
            .map(|(name, _)| name.clone())
            .collect();
        super::super::niche::read_reactive_props(&mut tree.nodes, &props);
        if let Some(root) = &tree.root {
            self.infer(root, None)?;
        }
        self.nodes(&tree.nodes)
    }

    pub(super) fn nodes(&mut self, nodes: &[UiNodeIr]) -> Result<(), CompileError> {
        for node in nodes {
            self.node(node)?;
        }
        Ok(())
    }

    fn node(&mut self, node: &UiNodeIr) -> Result<(), CompileError> {
        match node {
            UiNodeIr::Widget(widget) => self.widget(widget)?,
            UiNodeIr::Compose(call) => {
                let params = self.items.composes.get(&call.function.to_string()).cloned();
                let params = params.filter(|params| params.len() == call.args.len());
                for (index, arg) in call.args.iter().enumerate() {
                    match params.as_ref().and_then(|params| params[index].as_ref()) {
                        // A `$` argument passes the source of a property on.
                        Some(ty) if !arg.reactive => {
                            self.expect(&arg.expr, ty)?;
                        }
                        _ => {
                            self.infer(&arg.expr, None)?;
                        }
                    }
                }
                self.nodes(&call.children)?;
            }
            UiNodeIr::If(branches) => {
                for branch in &branches.branches {
                    let scope = self.scope();
                    if let Some(condition) = &branch.condition {
                        self.expect(condition, &Ty::Bool)?;
                    }
                    self.nodes(&branch.body)?;
                    self.close(scope);
                }
            }
            UiNodeIr::Match(select) => {
                let scrutinee = self.infer(&select.scrutinee, None)?;
                for arm in &select.arms {
                    let scope = self.scope();
                    self.pattern(&arm.pat, &scrutinee)?;
                    self.nodes(&arm.body)?;
                    self.close(scope);
                }
            }
            UiNodeIr::Walk(walk) => {
                let source = self.infer(&walk.iterable, None)?;
                let scope = self.scope();
                let item = self.element(&source);
                self.bind(walk.variable.to_string(), item);
                if let Some(key) = &walk.key {
                    self.infer(key, None)?;
                }
                self.nodes(&walk.body)?;
                self.close(scope);
            }
            UiNodeIr::Niche(niche) => self.nodes(&niche.body)?,
            UiNodeIr::CodeBlock(tokens) => {
                if let Ok(expr) = syn::parse2::<Expr>(tokens.clone()) {
                    self.infer(&expr, None)?;
                }
            }
        }
        Ok(())
    }

    fn widget(&mut self, widget: &WidgetNodeIr) -> Result<(), CompileError> {
        let plan = widget.resolve();
        // Identity and style sources first, so their errors are reported first.
        let leading =
            |class: &Class<'_>| matches!(class, Class::Id | Class::Preset | Class::Classes);
        let declared = plan
            .authored()
            .filter(|(authored, _)| leading(&authored.class))
            .map(|(authored, _)| authored.value)
            .chain(widget.enter.as_ref())
            .chain(widget.exit.as_ref())
            .chain(&widget.enchants);
        // The macro converts a float literal in an attribute to the property's type;
        // an error leaves the flag set, but also ends the check.
        let outer = std::mem::replace(&mut self.attribute_value, true);
        for expr in declared {
            self.infer(expr, None)?;
        }
        for (authored, _) in plan.authored() {
            match &authored.class {
                Class::Id | Class::Preset | Class::Classes => {}
                Class::Frame {
                    width,
                    height,
                    shared: false,
                } => {
                    self.infer(width, None)?;
                    self.infer(height, None)?;
                }
                Class::Border { color, width } => {
                    self.infer(color, None)?;
                    self.infer(width, None)?;
                }
                Class::Responsive(_, value) => {
                    let mut value = value.clone();
                    let replacements: Vec<_> = value
                        .dependencies
                        .iter()
                        .enumerate()
                        .map(|(index, dependency)| {
                            let name = format!("__mirui_layout_dep_{index}");
                            let ident = syn::Ident::new(&name, dependency.span);
                            (dependency.binding_key(), ident)
                        })
                        .collect();
                    if value.rewrite_body(&replacements).is_ok() {
                        let scope = self.scope();
                        for (_, ident) in &replacements {
                            self.bind(ident.to_string(), Ty::Any);
                        }
                        self.block(&value.body, None)?;
                        self.close(scope);
                    }
                }
                Class::Frame { shared: true, .. }
                | Class::Capacity { .. }
                | Class::Gap
                | Class::Style(_)
                | Class::Paragraph
                | Class::ParagraphPart(_)
                | Class::Transform(_)
                | Class::Bound(_)
                | Class::BoundField
                | Class::Property(_)
                | Class::PrimaryText
                | Class::TextPath
                | Class::ComponentSetter
                | Class::Image
                | Class::LayoutText
                | Class::Field
                | Class::Unknown => {
                    self.infer(authored.value, None)?;
                }
            }
        }
        self.attribute_value = outer;
        for event in &widget.events {
            for option in &event.options {
                self.infer(option, None)?;
            }
            // The handler's own value is discarded, whatever the closure returns.
            match &event.callback {
                Expr::Closure(_) => {
                    self.infer(&event.callback, None)?;
                }
                Expr::Block(body) => {
                    self.block(&body.block, None)?;
                }
                callback => {
                    self.infer(callback, None)?;
                }
            }
        }
        self.nodes(&widget.children)
    }
}
