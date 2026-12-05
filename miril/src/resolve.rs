//! What the attributes of one `ui!` widget mean, shared by `mirui-macros` and
//! `mircc`. Both translate the entries; neither derives meaning from names.
//! Attribute expressions are borrowed as written.

use std::collections::BTreeSet;

use mirui_schema::prop::{PropDescriptor, reactive_prop, responsive_prop};
use mirui_schema::style::{StyleFieldId, StyleFieldSpec, StyleTarget, fields_by_name};
use mirui_schema::text::ParagraphKey;
use mirui_schema::widget::{
    DefaultDirection, WidgetDescriptor, WidgetKind, is_component_style_field, widget_by_name,
};
use proc_macro2::Span;
use syn::Expr;
use xrune::ds_node::ds_attr::DsAttr;

use crate::layout::{LayoutValue, is_layout_placeholder};
use crate::ui::{UiWidgetKind, widget_kind};
use crate::ui_rules::{AttributeRules, is_capacity_attr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    Static,
    /// `$`
    Reactive,
    /// `@`
    Responsive,
}

/// A transform attribute of a built-in widget.
#[derive(Clone, Copy, Debug)]
pub enum TransformAttr {
    Translate,
    Scale,
    Rotate,
    Origin,
    /// An attribute with a property of its own.
    Channel(&'static PropDescriptor),
}

impl TransformAttr {
    /// The name of the property the attribute applies through.
    pub fn prop_name(&self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Scale => "scale",
            Self::Rotate => "rotate_deg",
            Self::Origin => "origin",
            Self::Channel(prop) => prop.attr_name,
        }
    }
}

/// What an authored attribute sets.
#[derive(Clone)]
pub enum Class<'a> {
    /// A static `id`.
    Id,
    /// `style`
    Preset,
    /// `class`
    Classes,
    /// `capacity` / `preedit_capacity` on a widget that stores text.
    Capacity {
        preedit: bool,
    },
    /// `frame`. A single value is `shared` by both sides.
    Frame {
        width: &'a Expr,
        height: &'a Expr,
        shared: bool,
    },
    /// `border: (color, width)`
    Border {
        color: &'a Expr,
        width: &'a Expr,
    },
    /// `gap`, both gap fields.
    Gap,
    /// A static style field the widget takes.
    Style(&'static StyleFieldSpec),
    /// The static paragraph of a widget that shows text.
    Paragraph,
    /// A static override of one part of that paragraph.
    ParagraphPart(ParagraphKey),
    Transform(TransformAttr),
    /// An `@` value of a layout-responsive property.
    Responsive(&'static PropDescriptor, Box<LayoutValue>),
    /// A `$` value of a reactive property.
    Bound(&'static PropDescriptor),
    /// A `$` value of a component field.
    BoundField,
    /// A static value applied through its property.
    Property(&'static PropDescriptor),
    /// The static text of a widget that shows text.
    PrimaryText,
    /// The static path of a `Text`.
    TextPath,
    /// A static value the component takes through `with_<name>`.
    ComponentSetter,
    /// `image`
    Image,
    /// `text` on a layout widget.
    LayoutText,
    /// A static component field.
    Field,
    /// An attribute a layout widget does not have.
    Unknown,
}

/// One authored attribute. Shorthands stay one entry.
#[derive(Clone)]
pub struct Authored<'a> {
    /// The written name, or the primary attribute of a positional argument.
    pub name: String,
    pub class: Class<'a>,
    pub value: &'a Expr,
    pub binding: Binding,
}

impl Authored<'_> {
    /// The style fields and transform channels the attribute writes.
    pub fn written_fields(&self) -> impl Iterator<Item = &'static str> + '_ {
        let (fixed, named): (&[&'static str], bool) = match self.class {
            Class::Frame { .. } => (&["width", "height"], false),
            Class::Border { .. } => (&["border_color", "border_width"], false),
            Class::Transform(_) => (crate::anim::transform_fields(&self.name), false),
            Class::Id
            | Class::Preset
            | Class::Classes
            | Class::Capacity { .. }
            | Class::Gap
            | Class::Style(_)
            | Class::Paragraph
            | Class::ParagraphPart(_)
            | Class::Responsive(..)
            | Class::Bound(_)
            | Class::BoundField
            | Class::Property(_)
            | Class::PrimaryText
            | Class::TextPath
            | Class::ComponentSetter
            | Class::Image
            | Class::LayoutText
            | Class::Field
            | Class::Unknown => (&[], true),
        };
        fixed.iter().copied().chain(
            named
                .then(|| fields_by_name(&self.name).map(|field| field.key))
                .into_iter()
                .flatten(),
        )
    }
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

#[derive(Clone)]
pub enum Kind<'a> {
    Default(WidgetDefault),
    Authored(Authored<'a>),
    Inferred(Inferred),
}

#[derive(Clone)]
pub struct Entry<'a> {
    pub kind: Kind<'a>,
    /// The attribute the entry comes from, or the call site for a default.
    pub span: Span,
}

/// Authored attributes in source order, then what they imply, then widget
/// defaults the attributes leave open.
pub struct WidgetPlan<'a> {
    pub entries: Vec<Entry<'a>>,
    /// Rejected attributes. They have no entry.
    pub errors: Vec<syn::Error>,
}

impl<'a> WidgetPlan<'a> {
    pub fn authored(&self) -> impl Iterator<Item = (&Authored<'a>, Span)> {
        self.entries.iter().filter_map(|entry| match &entry.kind {
            Kind::Authored(authored) => Some((authored, entry.span)),
            Kind::Inferred(_) | Kind::Default(_) => None,
        })
    }

    /// Fields that presets and classes must leave alone.
    pub fn explicit_fields(&self) -> BTreeSet<&'static str> {
        self.entries
            .iter()
            .flat_map(|entry| {
                let (authored, inferred) = match &entry.kind {
                    Kind::Authored(authored) => (Some(authored.written_fields()), None),
                    Kind::Inferred(Inferred::AbsolutePosition) => (None, Some("position")),
                    Kind::Inferred(Inferred::BorderWidth { .. }) | Kind::Default(_) => (None, None),
                };
                authored.into_iter().flatten().chain(inferred)
            })
            .collect()
    }

    /// The `StyleField` mask of [`Self::explicit_fields`], the `explicit`
    /// argument of the style calls the native expansion makes.
    pub fn explicit_mask(&self) -> u64 {
        self.explicit_fields()
            .into_iter()
            .fold(0, |mask, name| mask | style_bits(name))
    }
}

/// `StyleField` bits named by a field or shorthand. Transform channels
/// follow the style fields, in [`crate::anim::transform_channel_index`]
/// order.
pub fn style_bits(name: &str) -> u64 {
    let transforms = crate::anim::transform_fields(name)
        .iter()
        .filter_map(|field| crate::anim::transform_channel_index(field))
        .fold(0, |mask, index| {
            mask | 1 << (mirui_schema::style::STYLE_FIELDS.len() + index)
        });
    fields_by_name(name).fold(transforms, |mask, field| mask | field.id.raw_bit())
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
/// formatted text already expanded.
pub fn resolve<'a>(widget: &str, attrs: &'a [DsAttr], has_handlers: bool) -> WidgetPlan<'a> {
    let desc = widget_by_name(widget);
    let mut errors = Vec::new();
    if desc.is_some()
        && let Err(error) = crate::anim::validate_transform_attributes(attrs)
    {
        errors.push(error);
    }
    let mut entries = authored(widget, desc, attrs, &mut errors);
    let has = |entries: &[Entry<'_>], name: &str| {
        entries.iter().any(|entry| {
            matches!(&entry.kind, Kind::Authored(authored)
                if authored.written_fields().any(|field| field == name))
        })
    };

    let mut inferred = Vec::new();
    if implies_absolute_position(|name| has(&entries, name)) {
        let span = entries
            .iter()
            .find(|entry| {
                matches!(&entry.kind, Kind::Authored(authored)
                    if authored.written_fields().any(|field| matches!(field, "left" | "top")))
            })
            .map_or_else(Span::call_site, |entry| entry.span);
        inferred.push(Entry {
            kind: Kind::Inferred(Inferred::AbsolutePosition),
            span,
        });
    }
    let border_color = entries.iter().find(|entry| {
        matches!(
            &entry.kind,
            Kind::Authored(Authored {
                class: Class::Style(spec),
                binding: Binding::Static,
                ..
            }) if spec.id == StyleFieldId::BorderColor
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
    WidgetPlan { entries, errors }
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
            &entry.kind,
            Kind::Authored(Authored {
                class: Class::Style(spec),
                binding: Binding::Static,
                ..
            }) if spec.id == StyleFieldId::Direction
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

/// Attribute names a built-in widget may be given, for suggestions.
pub fn attribute_names() -> impl Iterator<Item = &'static str> {
    mirui_schema::style::common_field_names()
        .chain(["frame", "border", "text", "image", "id", "style", "class"])
}

fn authored<'a>(
    widget: &str,
    desc: Option<&'static WidgetDescriptor>,
    attrs: &'a [DsAttr],
    errors: &mut Vec<syn::Error>,
) -> Vec<Entry<'a>> {
    let mut rules = AttributeRules::new(widget);
    let mut entries = Vec::new();
    let mut properties = BTreeSet::new();
    let mut overrides = BTreeSet::new();
    let mut single = BTreeSet::new();
    let shows_text = desc.is_some_and(|desc| desc.default_paragraph().is_some());
    for attr in attrs {
        if attr.name.as_ref().is_some_and(|name| {
            name == "animate" || name == "enter" || name == "exit" || name == "container"
        }) {
            continue;
        }
        let name = match rules.name(attr) {
            Ok(name) => name,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        if let Err(error) = rules.check(&name, attr) {
            errors.push(error);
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
        let class = match classify(widget, desc, &name, &attr.value, binding, span) {
            Ok(class) => class,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        // `id` and a widget's paragraph are written once, in any binding form.
        if (matches!(class, Class::Id) || (shows_text && name == "paragraph"))
            && !single.insert(name.clone())
        {
            errors.push(duplicate_attribute(&name, span));
            continue;
        }
        match class {
            // These all become fields of the component value.
            Class::Field | Class::BoundField => {
                if !properties.insert(name.clone()) {
                    errors.push(duplicate_property(&name, span));
                    continue;
                }
            }
            Class::Style(spec)
                if matches!(spec.target, StyleTarget::Text | StyleTarget::Button) =>
            {
                if !properties.insert(name.clone()) {
                    errors.push(duplicate_property(&name, span));
                    continue;
                }
            }
            Class::ParagraphPart(key) => {
                if !overrides.insert(key.name()) {
                    errors.push(duplicate_attribute(&name, span));
                    continue;
                }
            }
            Class::Id
            | Class::Preset
            | Class::Classes
            | Class::Capacity { .. }
            | Class::Frame { .. }
            | Class::Border { .. }
            | Class::Gap
            | Class::Style(_)
            | Class::Paragraph
            | Class::Transform(_)
            | Class::Responsive(..)
            | Class::Bound(_)
            | Class::Property(_)
            | Class::PrimaryText
            | Class::TextPath
            | Class::ComponentSetter
            | Class::Image
            | Class::LayoutText
            | Class::Unknown => {}
        }
        entries.push(Entry {
            kind: Kind::Authored(Authored {
                name,
                class,
                value: &attr.value,
                binding,
            }),
            span,
        });
    }
    // A content widget is built from its text and paragraph alone, so any other
    // field would be dropped without a word.
    if desc.is_some_and(WidgetDescriptor::is_content_widget) {
        errors.extend(properties.into_iter().map(|field| {
            syn::Error::new(
                Span::call_site(),
                format!("{widget} has no attribute `{field}`"),
            )
        }));
    }
    entries
}

fn duplicate_attribute(name: &str, span: Span) -> syn::Error {
    syn::Error::new(span, format!("duplicate `{name}` attribute"))
}

fn duplicate_property(name: &str, span: Span) -> syn::Error {
    syn::Error::new(span, format!("duplicate component property `{name}`"))
}

/// The meaning of one attribute. The order of the tests is the precedence.
fn classify<'a>(
    widget: &str,
    desc: Option<&'static WidgetDescriptor>,
    name: &str,
    value: &'a Expr,
    binding: Binding,
    span: Span,
) -> syn::Result<Class<'a>> {
    let component = widget_kind(widget) == UiWidgetKind::Component;
    let shows_text = desc.is_some_and(|desc| desc.default_paragraph().is_some());
    let property = |name: &str| reactive_prop(widget, name).expect("built-in property");

    if desc.is_some() && !crate::anim::transform_fields(name).is_empty() {
        return Ok(Class::Transform(match name {
            "translate" => TransformAttr::Translate,
            "scale" => TransformAttr::Scale,
            "rotate" => TransformAttr::Rotate,
            "origin" => TransformAttr::Origin,
            channel => TransformAttr::Channel(property(channel)),
        }));
    }
    let pair = match value {
        Expr::Tuple(tuple) if tuple.elems.len() == 2 => Some((&tuple.elems[0], &tuple.elems[1])),
        _ => None,
    };
    match name {
        "style" => return Ok(Class::Preset),
        "class" => return Ok(Class::Classes),
        "frame" => {
            let (width, height) = pair.unwrap_or((value, value));
            return Ok(Class::Frame {
                width,
                height,
                shared: pair.is_none(),
            });
        }
        "border" => {
            let (color, width) = pair.expect("the attribute rules require a two-element tuple");
            return Ok(Class::Border { color, width });
        }
        _ => {}
    }
    if is_capacity_attr(widget, name) {
        return Ok(Class::Capacity {
            preedit: name == "preedit_capacity",
        });
    }
    if binding == Binding::Responsive {
        let Some(prop) = responsive_prop(widget, name) else {
            return Err(syn::Error::new(
                span,
                format!("`{name}` does not support layout-responsive `@` binding"),
            ));
        };
        let layout = LayoutValue::parse_expr(value)?.expect("a layout placeholder");
        return Ok(Class::Responsive(prop, Box::new(layout)));
    }
    if binding == Binding::Static
        && (name == "scroll_offset" || (name == "transform" && desc.is_some()))
    {
        return Ok(Class::Property(property(name)));
    }
    // Comes before the static `text` routes, or a bound `text` would be frozen
    // as static content.
    if binding == Binding::Reactive {
        let unsupported = || {
            syn::Error::new(
                span,
                format!("`{name}` does not support reactive `$` binding"),
            )
        };
        // A component style field is set once, when the component is built.
        if is_component_style_field(widget, name) {
            return Err(unsupported());
        }
        let prop = reactive_prop(widget, name);
        if component && ((name == "text" && !shows_text) || prop.is_none()) {
            return Ok(Class::BoundField);
        }
        return prop.map(Class::Bound).ok_or_else(unsupported);
    }
    if shows_text {
        match name {
            "text" => return Ok(Class::PrimaryText),
            "paragraph" => return Ok(Class::Paragraph),
            _ => {}
        }
        if let Some(index) = paragraph_override_index(name) {
            return Ok(Class::ParagraphPart(PARAGRAPH_OVERRIDES[index].1));
        }
    }
    if name == "path" && desc.is_some_and(WidgetDescriptor::is_content_widget) {
        return Ok(Class::TextPath);
    }
    if is_component_style_field(widget, name) {
        return Ok(Class::ComponentSetter);
    }
    if name == "text" && component {
        return Ok(Class::Field);
    }
    if name == "gap" {
        return Ok(Class::Gap);
    }
    if let Some(spec) = fields_by_name(name).next()
        && (matches!(spec.target, StyleTarget::Common | StyleTarget::Layout)
            || desc.is_some_and(|desc| desc.supports_style_target(spec.target)))
    {
        return Ok(Class::Style(spec));
    }
    Ok(match name {
        "text" => Class::LayoutText,
        "image" => Class::Image,
        "id" => Class::Id,
        _ if component => Class::Field,
        _ => Class::Unknown,
    })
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
            let text = |expr: &Expr| quote::ToTokens::to_token_stream(expr).to_string();
            let entries: Vec<_> = plan.authored().collect();
            let Class::Frame {
                width,
                height,
                shared: false,
            } = entries[0].0.class
            else {
                panic!("expected a frame pair");
            };
            assert_eq!((text(width), text(height)), ("w".into(), "h".into()));
            assert!(matches!(entries[1].0.class, Class::Gap));
            assert_eq!(
                Vec::from_iter(plan.explicit_fields()),
                ["column_gap", "height", "row_gap", "width"]
            );
        });
    }

    #[test]
    fn one_name_means_different_things_by_widget_and_binding() {
        let class = |widget: &str, attrs: proc_macro2::TokenStream| {
            let mut found = String::new();
            plan(widget, attrs, |plan| {
                found = match plan.authored().next().map(|(authored, _)| &authored.class) {
                    Some(Class::PrimaryText) => "primary",
                    Some(Class::LayoutText) => "layout",
                    Some(Class::Field) => "field",
                    Some(Class::BoundField) => "bound field",
                    Some(Class::Bound(_)) => "bound",
                    Some(Class::Transform(_)) => "transform",
                    Some(Class::Style(_)) => "style",
                    Some(_) => "other",
                    None => "rejected",
                }
                .into();
            });
            found
        };
        assert_eq!(class("Button", quote!(text: t)), "primary");
        assert_eq!(class("View", quote!(text: t)), "layout");
        assert_eq!(class("Custom", quote!(text: t)), "field");
        assert_eq!(class("Custom", quote!(text: ${ t })), "bound field");
        assert_eq!(class("Text", quote!(text: ${ t })), "bound");
        assert_eq!(class("View", quote!(opacity: o)), "transform");
        assert_eq!(class("Custom", quote!(opacity: o)), "field");
        assert_eq!(class("Button", quote!(normal_color: c)), "style");
        assert_eq!(class("Image", quote!(normal_color: c)), "field");
        assert_eq!(class("View", quote!(bogus: ${ b })), "rejected");
    }

    #[test]
    fn rejected_attributes_have_no_entry() {
        for (widget, attrs, message) in [
            ("Custom", quote!(a: 1, a: 2), "duplicate component property"),
            ("View", quote!(id: "a", id: "b"), "duplicate `id` attribute"),
            (
                "Text",
                quote!(paragraph: a, paragraph: b),
                "duplicate `paragraph` attribute",
            ),
            (
                "Button",
                quote!(paragraph: a, paragraph: ${ b }),
                "duplicate `paragraph` attribute",
            ),
            (
                "Button",
                quote!(overflow: a, overflow: b),
                "duplicate `overflow` attribute",
            ),
            ("Text", quote!(other: 1), "Text has no attribute `other`"),
            (
                "TextInput",
                quote!(lines: ${ n }),
                "`lines` does not support reactive `$` binding",
            ),
        ] {
            plan(widget, attrs, |plan| {
                assert_eq!(plan.errors.len(), 1);
                assert!(plan.errors[0].to_string().contains(message), "{message}");
            });
        }
    }
}
