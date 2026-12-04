//! What the attributes of one `ui!` widget mean, shared by `mirui-macros` and
//! `mircc`. Both translate the entries; neither derives meaning from names.
//! Attribute expressions are borrowed as written.

use std::collections::BTreeSet;

use mirui_schema::style::{STYLE_FIELDS, StyleFieldId, StyleTarget, fields_by_name};
use mirui_schema::widget::{DefaultDirection, WidgetDescriptor, WidgetKind, widget_by_name};
use proc_macro2::Span;
use syn::Expr;
use xrune::ds_node::ds_attr::DsAttr;

use crate::layout::is_layout_placeholder;
use crate::ui_rules::AttributeRules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    Static,
    /// `$`
    Reactive,
    /// `@`
    Responsive,
}

/// What an authored value sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    LayoutField(StyleFieldId),
    VisualField(StyleFieldId),
    /// A channel of the widget transform, by its style field name.
    TransformChannel(&'static str),
}

impl Class {
    /// The `StyleField` the class writes.
    pub fn field_name(self) -> &'static str {
        match self {
            Self::LayoutField(id) | Self::VisualField(id) => STYLE_FIELDS[id as usize].key,
            Self::TransformChannel(name) => name,
        }
    }
}

/// One field written by an attribute. A shorthand yields one per field.
#[derive(Clone, Copy)]
pub struct Authored<'a> {
    pub class: Class,
    pub expr: &'a Expr,
    pub binding: Binding,
}

/// State a built-in widget starts with, as its descriptor declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetDefault {
    Direction(DefaultDirection),
    Grow,
    ZeroMinWidth,
    ZeroMinHeight,
    ClipChildren,
    HitTestTransparent,
    ScrollContainer,
}

/// A value implied by other attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inferred {
    /// `left` or `top` without `position`. Counts as authored.
    AbsolutePosition,
    /// A static `border_color` without any width. Presets and classes replace
    /// it.
    BorderWidth { px: i32 },
}

#[derive(Clone, Copy)]
pub enum Kind<'a> {
    Default(WidgetDefault),
    Authored(Authored<'a>),
    Inferred(Inferred),
}

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub kind: Kind<'a>,
    /// The attribute the entry comes from, or the call site for a default.
    pub span: Span,
}

/// Authored fields in source order, then what they imply, then widget defaults
/// the attributes leave open.
pub struct WidgetPlan<'a> {
    pub entries: Vec<Entry<'a>>,
}

impl WidgetPlan<'_> {
    /// Fields that presets and classes must leave alone.
    pub fn explicit_fields(&self) -> BTreeSet<&'static str> {
        self.entries
            .iter()
            .filter_map(|entry| match entry.kind {
                Kind::Authored(authored) => Some(authored.class.field_name()),
                Kind::Inferred(Inferred::AbsolutePosition) => Some("position"),
                Kind::Inferred(Inferred::BorderWidth { .. }) | Kind::Default(_) => None,
            })
            .collect()
    }
}

/// Paragraph sub-attributes accepted on text-capable widgets, in application order.
pub const PARAGRAPH_OVERRIDES: [(&str, mirui_schema::text::ParagraphKey); 5] = [
    ("text_align", mirui_schema::text::ParagraphKey::Align),
    ("text_wrap", mirui_schema::text::ParagraphKey::Wrap),
    ("overflow", mirui_schema::text::ParagraphKey::Overflow),
    ("max_lines", mirui_schema::text::ParagraphKey::MaxLines),
    ("line_height", mirui_schema::text::ParagraphKey::LineHeight),
];

/// Index into [`PARAGRAPH_OVERRIDES`] when `name` is a paragraph sub-attribute.
pub fn paragraph_override_index(name: &str) -> Option<usize> {
    PARAGRAPH_OVERRIDES
        .iter()
        .position(|(attr, _)| *attr == name)
}

/// Whether `left` / `top` place the target absolutely.
pub fn implies_absolute_position(has: impl Fn(&str) -> bool) -> bool {
    (has("left") || has("top")) && !has("position")
}

/// The direction and clipping a widget has before any attribute.
pub fn style_defaults(widget: &str) -> (DefaultDirection, bool) {
    widget_by_name(widget).map_or((DefaultDirection::Row, false), |desc| {
        (desc.default_direction, desc.clips_children)
    })
}

/// Resolve the attributes of one widget. `attrs` are in source order with
/// formatted text already expanded; attributes the rules reject are left out.
pub fn resolve<'a>(widget: &str, attrs: &'a [DsAttr], has_handlers: bool) -> WidgetPlan<'a> {
    let desc = widget_by_name(widget);
    let mut entries = authored(widget, desc.is_some(), attrs);
    let has = |entries: &[Entry<'_>], name: &str| {
        entries.iter().any(|entry| {
            matches!(entry.kind, Kind::Authored(authored) if authored.class.field_name() == name)
        })
    };

    let mut inferred = Vec::new();
    if implies_absolute_position(|name| has(&entries, name)) {
        let span = entries
            .iter()
            .find(|entry| {
                matches!(entry.kind, Kind::Authored(authored)
                    if matches!(authored.class.field_name(), "left" | "top"))
            })
            .map_or_else(Span::call_site, |entry| entry.span);
        inferred.push(Entry {
            kind: Kind::Inferred(Inferred::AbsolutePosition),
            span,
        });
    }
    let border_color = entries.iter().find(|entry| {
        matches!(
            entry.kind,
            Kind::Authored(Authored {
                class: Class::VisualField(StyleFieldId::BorderColor),
                binding: Binding::Static,
                ..
            })
        )
    });
    if let Some(color) = border_color
        && !has(&entries, "border_width")
    {
        inferred.push(Entry {
            kind: Kind::Inferred(Inferred::BorderWidth { px: 1 }),
            span: color.span,
        });
    }

    let defaults = desc.map_or_else(Vec::new, |desc| {
        defaults(desc, has_handlers, |name| has(&entries, name), &entries)
    });
    entries.extend(inferred);
    entries.extend(defaults.into_iter().map(|default| Entry {
        kind: Kind::Default(default),
        span: Span::call_site(),
    }));
    WidgetPlan { entries }
}

fn defaults(
    desc: &WidgetDescriptor,
    has_handlers: bool,
    has: impl Fn(&str) -> bool,
    entries: &[Entry<'_>],
) -> Vec<WidgetDefault> {
    let mut out = Vec::new();
    // A bound `direction` starts from the default until its first run.
    let static_direction = entries.iter().any(|entry| {
        matches!(
            entry.kind,
            Kind::Authored(Authored {
                class: Class::LayoutField(StyleFieldId::Direction),
                binding: Binding::Static,
                ..
            })
        )
    });
    if desc.default_direction != DefaultDirection::Row && !static_direction {
        out.push(WidgetDefault::Direction(desc.default_direction));
    }
    // A component declares its own viewport behaviour on its type.
    if desc.kind == WidgetKind::Layout && desc.greedy_viewport {
        for (field, default) in [
            ("grow", WidgetDefault::Grow),
            ("min_width", WidgetDefault::ZeroMinWidth),
            ("min_height", WidgetDefault::ZeroMinHeight),
        ] {
            if !has(field) {
                out.push(default);
            }
        }
    }
    if desc.clips_children && !has("clip_children") {
        out.push(WidgetDefault::ClipChildren);
    }
    if desc.ignore_hit_test_without_handlers && !has_handlers {
        out.push(WidgetDefault::HitTestTransparent);
    }
    if desc.scroll_container {
        out.push(WidgetDefault::ScrollContainer);
    }
    out
}

fn authored<'a>(widget: &str, builtin: bool, attrs: &'a [DsAttr]) -> Vec<Entry<'a>> {
    let mut rules = AttributeRules::new(widget);
    let mut entries = Vec::new();
    for attr in attrs {
        if attr.name.as_ref().is_some_and(|name| {
            name == "animate" || name == "enter" || name == "exit" || name == "container"
        }) {
            continue;
        }
        let Ok(name) = rules.name(attr) else {
            continue;
        };
        if rules.check(&name, attr).is_err() {
            continue;
        }
        let binding = if is_layout_placeholder(&attr.value) {
            Binding::Responsive
        } else if attr.reactive {
            Binding::Reactive
        } else {
            Binding::Static
        };
        let span = AttributeRules::span(attr);
        let mut push = |class, expr| {
            entries.push(Entry {
                kind: Kind::Authored(Authored {
                    class,
                    expr,
                    binding,
                }),
                span,
            });
        };
        let channels = if builtin {
            crate::anim::transform_fields(&name)
        } else {
            &[]
        };
        if !channels.is_empty() {
            for &channel in channels {
                push(Class::TransformChannel(channel), &attr.value);
            }
            continue;
        }
        let pair = match &attr.value {
            Expr::Tuple(tuple) if tuple.elems.len() == 2 => {
                Some((&tuple.elems[0], &tuple.elems[1]))
            }
            _ => None,
        };
        match name.as_str() {
            "frame" => {
                let (width, height) = pair.unwrap_or((&attr.value, &attr.value));
                push(Class::LayoutField(StyleFieldId::Width), width);
                push(Class::LayoutField(StyleFieldId::Height), height);
            }
            "border" => {
                if let Some((color, width)) = pair {
                    push(Class::VisualField(StyleFieldId::BorderColor), color);
                    push(Class::VisualField(StyleFieldId::BorderWidth), width);
                }
            }
            name => {
                for field in fields_by_name(name) {
                    let class = match field.target {
                        StyleTarget::Layout => Class::LayoutField(field.id),
                        StyleTarget::Common | StyleTarget::Text | StyleTarget::Button => {
                            Class::VisualField(field.id)
                        }
                    };
                    push(class, &attr.value);
                }
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    fn plan(widget: &str, attrs: proc_macro2::TokenStream, check: impl FnOnce(WidgetPlan<'_>)) {
        let attrs: xrune::ds_node::ds_attr::DsAttrs = syn::parse2(quote!((#attrs))).unwrap();
        check(resolve(widget, &attrs.attrs, false));
    }

    fn derived(plan: &WidgetPlan<'_>) -> (Vec<Inferred>, Vec<WidgetDefault>) {
        let mut inferred = Vec::new();
        let mut defaults = Vec::new();
        for entry in &plan.entries {
            match entry.kind {
                Kind::Inferred(value) => inferred.push(value),
                Kind::Default(value) => defaults.push(value),
                Kind::Authored(_) => {}
            }
        }
        (inferred, defaults)
    }

    #[test]
    fn offsets_and_a_bare_border_color_imply_values() {
        plan("View", quote!(left: 4, border_color: accent), |plan| {
            assert_eq!(
                derived(&plan).0,
                [Inferred::AbsolutePosition, Inferred::BorderWidth { px: 1 }]
            );
            assert_eq!(
                Vec::from_iter(plan.explicit_fields()),
                ["border_color", "left", "position"]
            );
        });
        plan(
            "View",
            quote!(top: 4, position: Position::Relative, border: (accent, 2)),
            |plan| assert!(derived(&plan).0.is_empty()),
        );
        plan(
            "View",
            quote!(border_color: ${ accent }, border_width: 2),
            |plan| assert!(derived(&plan).0.is_empty()),
        );
    }

    #[test]
    fn defaults_come_from_the_descriptor_and_yield_to_attributes() {
        use WidgetDefault as D;
        plan("Scroll", quote!(), |plan| {
            assert_eq!(
                derived(&plan).1,
                [
                    D::Direction(DefaultDirection::Column),
                    D::Grow,
                    D::ZeroMinWidth,
                    D::ZeroMinHeight,
                    D::ClipChildren,
                    D::ScrollContainer,
                ]
            );
        });
        plan(
            "Scroll",
            quote!(direction: d, grow: 2, clip_children: false, min_width: 1, min_height: 1),
            |plan| assert_eq!(derived(&plan).1, [D::ScrollContainer]),
        );
        plan("Row", quote!(), |plan| assert!(derived(&plan).1.is_empty()));
        plan("Spacer", quote!(grow: 1), |plan| {
            assert_eq!(
                derived(&plan).1,
                [D::ZeroMinWidth, D::ZeroMinHeight, D::HitTestTransparent]
            );
        });
    }

    #[test]
    fn shorthands_borrow_their_parts() {
        plan("View", quote!(frame: (w, h), gap: g), |plan| {
            let fields: Vec<_> = plan
                .entries
                .iter()
                .filter_map(|entry| match entry.kind {
                    Kind::Authored(authored) => Some((
                        authored.class.field_name(),
                        quote::ToTokens::to_token_stream(authored.expr).to_string(),
                    )),
                    Kind::Default(_) | Kind::Inferred(_) => None,
                })
                .collect();
            let expected = [
                ("width", "w"),
                ("height", "h"),
                ("row_gap", "g"),
                ("column_gap", "g"),
            ];
            assert_eq!(fields, expected.map(|(name, expr)| (name, expr.to_owned())));
        });
    }
}
