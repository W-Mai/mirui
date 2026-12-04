//! Shared `ui! { ... }` frontend powered by `xrune` + `mirui-schema`.
//!
//! Produces a backend-agnostic normalized [`UiTreeIr`] that `mircc` compiles into
//! `MRVM` blueprints/bytecode and that shares widget classification and layout
//! preprocessing with `mirui-macros`.

use mirui_schema::event::{EventId, event_by_name};
use mirui_schema::prop::{PropId, reactive_prop, responsive_prop};
use mirui_schema::style::{StyleFieldSpec, fields_by_name};
use mirui_schema::widget::{WidgetId, is_reserved_layout_name, primary_attr_for, widget_by_name};
use proc_macro2::TokenStream;
use syn::spanned::Spanned;
use syn::{Expr, Ident, Pat};
use xrune::ds_node::ds_attr::DsAttr;
use xrune::ds_node::ds_match::DsMatchArm;
use xrune::ds_node::ds_on::DsOn;
use xrune::ds_node::node_enum::DsNode;
use xrune::ds_node::{DsTree, DsTreeRef};
use xrune::ds_rune::DsRune;
use xrune::ds_rune::decipher::decipher;

use crate::layout::{self, LayoutValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiWidgetKind {
    IllegalLowercase,
    Layout,
    Component,
}

pub fn classify_widget_name(name: &Ident) -> UiWidgetKind {
    let s = name.to_string();
    let first = s.chars().next().unwrap_or('_');
    if first.is_ascii_lowercase() {
        UiWidgetKind::IllegalLowercase
    } else if is_reserved_layout_name(&s) {
        UiWidgetKind::Layout
    } else {
        UiWidgetKind::Component
    }
}

#[derive(Clone)]
pub struct UiTreeIr {
    pub root: Option<Expr>,
    pub nodes: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub enum UiNodeIr {
    Widget(Box<WidgetNodeIr>),
    Compose(ComposeCallIr),
    If(IfNodeIr),
    Match(MatchNodeIr),
    Walk(Box<WalkNodeIr>),
    Niche(NicheNodeIr),
    CodeBlock(TokenStream),
}

#[derive(Clone)]
pub struct AttrExprIr {
    pub expr: Expr,
    pub reactive: bool,
}

#[derive(Clone)]
pub enum WidgetAttrIr {
    StyleField {
        spec: &'static StyleFieldSpec,
        attr_name: String,
        expr: Expr,
    },
    FrameSingle(Expr),
    FramePair(Expr, Expr),
    Border(Expr, Expr),
    Gap(Expr),
    ReactiveProp {
        attr_name: String,
        prop_name: String,
        prop_id: Option<PropId>,
        expr: Expr,
    },
    ResponsiveProp {
        attr_name: String,
        prop_name: String,
        prop_id: Option<PropId>,
        value: LayoutValue,
    },
    PrimaryText {
        expr: Expr,
        reactive: bool,
    },
    Capacity(Expr),
    PreeditCapacity(Expr),
    ComponentField {
        name: String,
        expr: Expr,
        reactive: bool,
    },
}

#[derive(Clone)]
pub struct EventHandlerIr {
    pub qualifier: Option<Ident>,
    pub name: Ident,
    pub event_id: Option<EventId>,
    pub options: Vec<Expr>,
    pub callback: Expr,
}

#[derive(Clone)]
pub struct WidgetNodeIr {
    pub name: Ident,
    pub widget_id: Option<WidgetId>,
    pub kind: UiWidgetKind,
    pub id: Option<Expr>,
    pub style_preset: Option<AttrExprIr>,
    pub classes: Option<AttrExprIr>,
    pub is_container: bool,
    pub enter: Option<Expr>,
    pub exit: Option<Expr>,
    pub transitions: Vec<crate::anim::TransitionIr>,
    pub attrs: Vec<WidgetAttrIr>,
    pub events: Vec<EventHandlerIr>,
    pub enchants: Vec<Expr>,
    pub children: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub struct ComposeCallIr {
    pub function: Ident,
    pub args: Vec<Expr>,
    pub children: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub struct BranchIr {
    pub condition: Option<Expr>,
    pub body: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub struct IfNodeIr {
    pub branches: Vec<BranchIr>,
    pub reactive: bool,
}

#[derive(Clone)]
pub struct MatchArmIr {
    pub pat: Pat,
    pub body: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub struct MatchNodeIr {
    pub scrutinee: Expr,
    pub reactive: bool,
    pub arms: Vec<MatchArmIr>,
}

#[derive(Clone)]
pub struct WalkNodeIr {
    pub iterable: Expr,
    pub variable: Ident,
    pub key: Option<Expr>,
    pub reactive: bool,
    pub body: Vec<UiNodeIr>,
}

#[derive(Clone)]
pub struct NicheNodeIr {
    pub name: Ident,
    pub is_declaration: bool,
    pub body: Vec<UiNodeIr>,
}

/// Normalize the positional format arguments of a Text widget into a reactive value.
pub fn formatted_text_attrs(widget_name: &str, attrs: &[DsAttr]) -> Option<Vec<DsAttr>> {
    if widget_name != "Text" {
        return None;
    }
    let mut positional = attrs.iter().filter(|attr| attr.name.is_none());
    let first = positional.next()?;
    let Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(format),
        ..
    }) = &first.value
    else {
        return None;
    };
    let args: Vec<_> = positional.map(|attr| &attr.value).collect();
    if first.reactive || args.is_empty() || !format.value().contains('{') {
        return None;
    }
    let mut found_format = false;
    Some(
        attrs
            .iter()
            .filter_map(|attr| {
                if attr.name.is_some() {
                    return Some(DsAttr {
                        name: attr.name.clone(),
                        value: attr.value.clone(),
                        reactive: attr.reactive,
                    });
                }
                if found_format {
                    return None;
                }
                found_format = true;
                Some(DsAttr {
                    name: None,
                    value: syn::parse_quote!({ format_args!(#format, #(#args),*) }),
                    reactive: true,
                })
            })
            .collect(),
    )
}

/// Parse a `ui! { ... }` token stream via `xrune` into a normalized [`UiTreeIr`].
pub fn parse_ui(input: TokenStream) -> syn::Result<UiTreeIr> {
    let preprocessed = layout::preprocess(input)?;
    let tree: DsTree = syn::parse2(preprocessed)?;
    let mut lowerer = UiLowerer {
        root: None,
        stack: vec![Vec::new()],
        error: None,
    };
    decipher(&tree.into_ref(), &mut lowerer);
    if let Some(error) = lowerer.error {
        return Err(error);
    }
    Ok(UiTreeIr {
        root: lowerer.root,
        nodes: lowerer.stack.pop().unwrap_or_default(),
    })
}

struct UiLowerer {
    root: Option<Expr>,
    stack: Vec<Vec<UiNodeIr>>,
    error: Option<syn::Error>,
}

/// Parse the shared static opt-in for a responsive layout container.
pub fn parse_container(attrs: &[DsAttr]) -> syn::Result<bool> {
    let mut found = false;
    for attr in attrs
        .iter()
        .filter(|attr| attr.name.as_ref().is_some_and(|name| name == "container"))
    {
        if found {
            return Err(syn::Error::new_spanned(
                &attr.value,
                "duplicate `container` attribute",
            ));
        }
        if attr.reactive
            || layout::is_layout_placeholder(&attr.value)
            || !matches!(&attr.value, Expr::Lit(syn::ExprLit { lit: syn::Lit::Bool(value), .. }) if value.value)
        {
            return Err(syn::Error::new_spanned(
                &attr.value,
                "`container` only accepts static `true`",
            ));
        }
        found = true;
    }
    Ok(found)
}

impl UiLowerer {
    fn record_error(&mut self, error: syn::Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    fn collect_children(&mut self, children: &[DsTreeRef]) -> Vec<UiNodeIr> {
        self.stack.push(Vec::new());
        for child in children {
            decipher(child, self);
        }
        self.stack.pop().unwrap_or_default()
    }

    fn lower_widget_attrs(
        &mut self,
        widget_name: &str,
        attrs: &[DsAttr],
    ) -> (
        Option<Expr>,
        Option<AttrExprIr>,
        Option<AttrExprIr>,
        Vec<WidgetAttrIr>,
    ) {
        let formatted = formatted_text_attrs(widget_name, attrs);
        let attrs = formatted.as_deref().unwrap_or(attrs);
        let mut id = None;
        let mut style_preset = None;
        let mut classes = None;
        let mut out = Vec::new();
        let mut positional_consumed = false;

        for attr in attrs {
            let name = match &attr.name {
                Some(ident) => ident.to_string(),
                None => match (primary_attr_for(widget_name), positional_consumed) {
                    (Some(primary), false) => {
                        positional_consumed = true;
                        primary.to_string()
                    }
                    (Some(_), true) => {
                        self.record_error(syn::Error::new(
                            attr.value.span(),
                            format!(
                                "{widget_name} accepts only one positional argument; pass extra fields by name"
                            ),
                        ));
                        continue;
                    }
                    (None, _) => {
                        self.record_error(syn::Error::new(
                            attr.value.span(),
                            format!(
                                "{widget_name} does not accept positional arguments; use `name: value` form"
                            ),
                        ));
                        continue;
                    }
                },
            };

            let span = attr
                .name
                .as_ref()
                .map_or_else(|| attr.value.span(), Ident::span);

            match name.as_str() {
                "animate" | "enter" | "exit" | "container" => continue,
                "id" => {
                    if id.is_some() {
                        self.record_error(syn::Error::new(span, "duplicate `id` attribute"));
                    } else if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`id` does not support reactive `$` or responsive `@` binding",
                        ));
                    } else {
                        id = Some(attr.value.clone());
                    }
                    continue;
                }
                "style" => {
                    if style_preset.is_some() {
                        self.record_error(syn::Error::new(span, "duplicate `style` attribute"));
                    } else if layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`style` does not support layout-responsive `@` binding",
                        ));
                    } else {
                        style_preset = Some(AttrExprIr {
                            expr: attr.value.clone(),
                            reactive: attr.reactive,
                        });
                    }
                    continue;
                }
                "class" => {
                    if classes.is_some() {
                        self.record_error(syn::Error::new(span, "duplicate `class` attribute"));
                    } else if layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`class` does not support layout-responsive `@` binding",
                        ));
                    } else {
                        classes = Some(AttrExprIr {
                            expr: attr.value.clone(),
                            reactive: attr.reactive,
                        });
                    }
                    continue;
                }
                "capacity" => {
                    if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`capacity` must be a static constant",
                        ));
                    } else {
                        out.push(WidgetAttrIr::Capacity(attr.value.clone()));
                    }
                    continue;
                }
                "preedit_capacity" => {
                    if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`preedit_capacity` must be a static constant",
                        ));
                    } else {
                        out.push(WidgetAttrIr::PreeditCapacity(attr.value.clone()));
                    }
                    continue;
                }
                "frame" => {
                    if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`frame` shorthand does not support `$` or `@` (use `width`/`height`)",
                        ));
                        continue;
                    }
                    if let Expr::Tuple(tuple) = &attr.value {
                        if tuple.elems.len() != 2 {
                            self.record_error(syn::Error::new(
                                tuple.span(),
                                "`frame` tuple must have exactly two elements: (width, height)",
                            ));
                            continue;
                        }
                        out.push(WidgetAttrIr::FramePair(
                            tuple.elems[0].clone(),
                            tuple.elems[1].clone(),
                        ));
                    } else {
                        out.push(WidgetAttrIr::FrameSingle(attr.value.clone()));
                    }
                    continue;
                }
                "border" => {
                    if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`border` shorthand does not support `$` or `@` (use `border_color`/`border_width`)",
                        ));
                        continue;
                    }
                    if let Expr::Tuple(tuple) = &attr.value
                        && tuple.elems.len() == 2
                    {
                        out.push(WidgetAttrIr::Border(
                            tuple.elems[0].clone(),
                            tuple.elems[1].clone(),
                        ));
                    } else {
                        self.record_error(syn::Error::new(
                            attr.value.span(),
                            "`border` must be a two-element tuple: (color, width)",
                        ));
                    }
                    continue;
                }
                "gap" => {
                    if attr.reactive || layout::is_layout_placeholder(&attr.value) {
                        self.record_error(syn::Error::new(
                            span,
                            "`gap` shorthand does not support `$` or `@` (use `row_gap`/`column_gap`)",
                        ));
                    } else {
                        out.push(WidgetAttrIr::Gap(attr.value.clone()));
                    }
                    continue;
                }
                _ => {}
            }

            if layout::is_layout_placeholder(&attr.value) {
                match responsive_prop(widget_name, &name) {
                    Some(prop) => match LayoutValue::parse_expr(&attr.value) {
                        Ok(Some(value)) => out.push(WidgetAttrIr::ResponsiveProp {
                            attr_name: name,
                            prop_name: prop.rust_name.to_string(),
                            prop_id: Some(prop.id),
                            value,
                        }),
                        Ok(None) => {}
                        Err(err) => self.record_error(err),
                    },
                    None => self.record_error(syn::Error::new(
                        span,
                        format!("`{name}` does not support layout-responsive `@` binding"),
                    )),
                }
                continue;
            }

            if attr.reactive {
                let is_text_or_button = matches!(widget_name, "Text" | "Button");
                if !(name == "text" && !is_text_or_button)
                    && let Some(prop) = reactive_prop(widget_name, &name)
                {
                    out.push(WidgetAttrIr::ReactiveProp {
                        attr_name: name,
                        prop_name: prop.rust_name.to_string(),
                        prop_id: Some(prop.id),
                        expr: attr.value.clone(),
                    });
                } else {
                    out.push(WidgetAttrIr::ComponentField {
                        name,
                        expr: attr.value.clone(),
                        reactive: true,
                    });
                }
                continue;
            }

            if name == "text" && matches!(widget_name, "Text" | "Button") {
                out.push(WidgetAttrIr::PrimaryText {
                    expr: attr.value.clone(),
                    reactive: false,
                });
                continue;
            }

            let style_specs: Vec<_> = fields_by_name(&name).collect();
            if !style_specs.is_empty() {
                for spec in style_specs {
                    out.push(WidgetAttrIr::StyleField {
                        spec,
                        attr_name: name.clone(),
                        expr: attr.value.clone(),
                    });
                }
            } else {
                out.push(WidgetAttrIr::ComponentField {
                    name,
                    expr: attr.value.clone(),
                    reactive: false,
                });
            }
        }

        (id, style_preset, classes, out)
    }
}

impl DsRune for UiLowerer {
    fn inscribe_root(&mut self, root: &Expr) {
        self.root = Some(root.clone());
    }

    fn inscribe_widget(
        &mut self,
        name: &Ident,
        attrs: &[DsAttr],
        enchants: &[Expr],
        on_handlers: &[DsOn],
        children: &[DsTreeRef],
    ) {
        let kind = classify_widget_name(name);
        if kind == UiWidgetKind::IllegalLowercase {
            let mut args = Vec::new();
            for attr in attrs {
                if let Some(attr_name) = &attr.name {
                    self.record_error(syn::Error::new(
                        attr_name.span(),
                        "compose function calls accept positional arguments only",
                    ));
                    continue;
                }
                args.push(attr.value.clone());
            }
            if !enchants.is_empty() || !on_handlers.is_empty() {
                self.record_error(syn::Error::new(
                    name.span(),
                    "compose function calls accept no handlers or attachments",
                ));
            }
            let call_children = self.collect_children(children);
            self.stack
                .last_mut()
                .unwrap()
                .push(UiNodeIr::Compose(ComposeCallIr {
                    function: name.clone(),
                    args,
                    children: call_children,
                }));
            return;
        }

        let widget_name = name.to_string();
        let widget_id = widget_by_name(&widget_name).map(|d| d.id);
        if widget_id.is_some()
            && let Err(error) = crate::anim::validate_transform_attributes(attrs)
        {
            self.record_error(error);
        }
        let (enter, exit) = match crate::anim::parse_presence(attrs) {
            Ok(presence) => presence,
            Err(error) => {
                self.record_error(error);
                (None, None)
            }
        };
        let mut transitions = None;
        for attr in attrs
            .iter()
            .filter(|attr| attr.name.as_ref().is_some_and(|name| name == "animate"))
        {
            let result = if transitions.is_some() {
                Err(syn::Error::new(
                    attr.value.span(),
                    "duplicate `animate` attribute",
                ))
            } else if attr.reactive {
                Err(syn::Error::new(
                    attr.value.span(),
                    "`animate` requires static declarations",
                ))
            } else {
                crate::anim::parse_transitions(
                    &attr.value,
                    widget_id.is_none() && kind == UiWidgetKind::Component,
                )
            };
            match result {
                Ok(value) => transitions = Some(value),
                Err(error) => self.record_error(error),
            }
        }
        let (id, style_preset, classes, parsed_attrs) =
            self.lower_widget_attrs(&widget_name, attrs);

        let mut events = Vec::new();
        for handler in on_handlers {
            let mut options = handler.get_args().to_vec();
            let callback = if let Some(body) = handler.get_body() {
                syn::parse_quote!(move |event| {
                    let _ = event;
                    #body
                })
            } else {
                let Some(cb) = options.pop() else {
                    self.record_error(syn::Error::new(
                        handler.get_name().span(),
                        "event bindings require a block or callback argument",
                    ));
                    continue;
                };
                cb
            };
            let event_name = handler.get_name().to_string();
            events.push(EventHandlerIr {
                qualifier: handler.get_qualifier().cloned(),
                name: handler.get_name().clone(),
                event_id: event_by_name(&event_name).map(|d| d.id),
                options,
                callback,
            });
        }

        let is_container = match parse_container(attrs) {
            Ok(value) => value,
            Err(error) => {
                self.record_error(error);
                false
            }
        };
        let children = self.collect_children(children);
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::Widget(Box::new(WidgetNodeIr {
                name: name.clone(),
                widget_id,
                kind,
                id,
                style_preset,
                classes,
                is_container,
                enter,
                exit,
                transitions: transitions.unwrap_or_default(),
                attrs: parsed_attrs,
                events,
                enchants: enchants.to_vec(),
                children,
            })));
    }

    fn inscribe_if(
        &mut self,
        condition: &Expr,
        reactive: bool,
        children: &[DsTreeRef],
        else_branch: Option<&DsTreeRef>,
    ) {
        let mut branches = vec![BranchIr {
            condition: Some(condition.clone()),
            body: self.collect_children(children),
        }];
        let mut next = else_branch.cloned();
        while let Some(tree) = next {
            let node_children = tree.borrow().get_children().to_vec();
            let chain_next = tree.borrow().get_else_branch().cloned();
            let cond = match tree.borrow().get_node() {
                DsNode::If(if_node) => Some(if_node.get_condition().clone()),
                _ => None,
            };
            branches.push(BranchIr {
                condition: cond,
                body: self.collect_children(&node_children),
            });
            next = chain_next;
        }
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::If(IfNodeIr { branches, reactive }));
    }

    fn inscribe_iter(
        &mut self,
        iterable: &Expr,
        variable: &Ident,
        reactive: bool,
        key: Option<&Expr>,
        children: &[DsTreeRef],
    ) {
        let body = self.collect_children(children);
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::Walk(Box::new(WalkNodeIr {
                iterable: iterable.clone(),
                variable: variable.clone(),
                key: key.cloned(),
                reactive,
                body,
            })));
    }

    fn inscribe_niche(&mut self, name: &Ident, is_declaration: bool, children: &[DsTreeRef]) {
        let body = self.collect_children(children);
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::Niche(NicheNodeIr {
                name: name.clone(),
                is_declaration,
                body,
            }));
    }

    fn inscribe_match(&mut self, scrutinee: &Expr, reactive: bool, arms: &[DsMatchArm]) {
        let arms = arms
            .iter()
            .map(|arm| MatchArmIr {
                pat: arm.get_pat().clone(),
                body: self.collect_children(arm.get_children()),
            })
            .collect();
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::Match(MatchNodeIr {
                scrutinee: scrutinee.clone(),
                reactive,
                arms,
            }));
    }

    fn inscribe_code_block(&mut self, tokens: &TokenStream) {
        self.stack
            .last_mut()
            .unwrap()
            .push(UiNodeIr::CodeBlock(tokens.clone()));
    }

    fn seal(self) -> TokenStream {
        TokenStream::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::{ToTokens, quote};

    #[test]
    fn container_requires_a_single_static_true() {
        let tree = parse_ui(quote!(View(container: true))).unwrap();
        let UiNodeIr::Widget(view) = &tree.nodes[0] else {
            panic!("expected a View");
        };
        assert!(view.is_container);
        assert!(view.attrs.is_empty());
        for input in [
            quote!(View(container: false)),
            quote!(View(container: ${ true })),
            quote!(View(container: @width { true })),
        ] {
            let error = parse_ui(input).err().unwrap().to_string();
            assert!(error.contains("only accepts static"), "{error}");
        }
        let error = parse_ui(quote!(View(container: true, container: true)))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("duplicate `container`"), "{error}");
    }

    #[test]
    fn parses_static_widget_presence_and_rejects_duplicate_and_bound_values() {
        let ir =
            parse_ui(quote!(View(enter: SNAPPY.fade(), exit: SNAPPY.slide_px(0, 12)))).unwrap();
        let UiNodeIr::Widget(view) = &ir.nodes[0] else {
            panic!("expected a View");
        };
        assert_eq!(
            view.enter.as_ref().unwrap().to_token_stream().to_string(),
            quote!(SNAPPY.fade()).to_string()
        );
        assert_eq!(
            view.exit.as_ref().unwrap().to_token_stream().to_string(),
            quote!(SNAPPY.slide_px(0, 12)).to_string()
        );
        assert!(view.attrs.is_empty());
        for (input, diagnostic) in [
            (quote!(View(enter: a, enter: b)), "duplicate `enter`"),
            (quote!(View(exit: a, exit: b)), "duplicate `exit`"),
            (
                quote!(View(exit: ${ a })),
                "`exit` requires a static Rust expression",
            ),
            (
                quote!(View(enter: @width { width })),
                "`enter` requires a static Rust expression",
            ),
        ] {
            let error = parse_ui(input).err().unwrap().to_string();
            assert!(error.contains(diagnostic), "{error}");
        }
    }

    #[test]
    fn parses_nested_widgets_reactive_props_layout_and_events() {
        let ir = parse_ui(quote! {
            Column (padding: 12, gap: 8, width: @width { width / 2 }) {
                Text (text: ${ format_args!("Count: {}", count) }, capacity: 16)
                Button ("+1", id: "inc") on Tap { inc(); }
                if ${ active } {
                    View (frame: (20, 20), bg_color: ColorToken::Primary)
                }
            }
        })
        .unwrap();
        assert_eq!(ir.nodes.len(), 1);
        let UiNodeIr::Widget(col) = &ir.nodes[0] else {
            panic!("expected root Column widget");
        };
        assert_eq!(col.widget_id, Some(WidgetId::Column));
        assert_eq!(col.children.len(), 3);
        assert!(col.attrs.iter().any(|attr| matches!(
            attr,
            WidgetAttrIr::ResponsiveProp {
                prop_id: Some(PropId::Width),
                ..
            }
        )));
    }
}
