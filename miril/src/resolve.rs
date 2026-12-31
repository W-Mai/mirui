//! What the attributes of one `ui!` widget mean, shared by `mirui-macros` and
//! `mircc`. Both translate the entries; neither derives meaning from names.
//! Attribute expressions are borrowed as written.

use std::collections::BTreeSet;

use mirui_schema::prop::{PropDescriptor, reactive_prop, responsive_prop};
use mirui_schema::style::{StyleFieldId, StyleFieldSpec, StyleTarget, fields_by_name};
use mirui_schema::text::ParagraphKey;
use mirui_schema::widget::{WidgetDescriptor, is_component_style_field, widget_by_name};
use proc_macro2::Span;
use syn::Expr;
use xrune::ds_node::ds_attr::DsAttr;

use crate::layout::{Axis, LayoutValue, Source, is_layout_placeholder};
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

/// A single static outline attribute (`outline_color` or `outline_width`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineAttr {
    Color,
    Width,
}

/// Canonical outline fields written by an outline attribute.
pub fn outline_fields(name: &str) -> &'static [&'static str] {
    match name {
        "outline" => &["outline_color", "outline_width"],
        "outline_color" => &["outline_color"],
        "outline_width" => &["outline_width"],
        _ => &[],
    }
}

/// What an authored attribute sets.
#[derive(Clone)]
pub enum Class<'a> {
    /// A static `id`.
    Id,
    /// `style` (static or reactive `$`)
    Preset,
    /// `style: @(...)`
    ResponsivePreset(Box<LayoutValue>),
    /// `class` (static or reactive `$`)
    Classes,
    /// `class: @(...)`
    ResponsiveClasses(Box<LayoutValue>),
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
    /// `inset`: uniform (`shared: true`) or `(horizontal, vertical)`.
    Inset {
        horizontal: &'a Expr,
        vertical: &'a Expr,
        shared: bool,
    },
    /// Static `aspect_ratio`.
    AspectRatio,
    /// Static `columns` on `Grid`.
    GridColumns,
    /// Static `row_height` on `Grid`.
    GridRowHeight,
    /// Static `col_span` on a grid child.
    ColSpan,
    /// `border: (color, width)`
    Border {
        color: &'a Expr,
        width: &'a Expr,
    },
    /// `outline: (color, width)`
    OutlineShorthand {
        color: &'a Expr,
        width: &'a Expr,
    },
    /// Static `outline_color` or `outline_width`.
    Outline(OutlineAttr),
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
            Class::Bound(_) | Class::Responsive(..) if self.name == "frame" => {
                (&["width", "height"], false)
            }
            Class::Inset { .. } => (&["left", "right", "top", "bottom"], false),
            Class::Bound(_) | Class::Responsive(..) if self.name == "inset" => {
                (&["left", "right", "top", "bottom"], false)
            }
            Class::AspectRatio => (&["aspect_ratio"], false),
            Class::Bound(_) | Class::Responsive(..) if self.name == "aspect_ratio" => {
                (&["aspect_ratio"], false)
            }
            Class::GridColumns | Class::GridRowHeight | Class::ColSpan => (&[], false),
            Class::Border { .. } => (&["border_color", "border_width"], false),
            Class::OutlineShorthand { .. } => (&["outline_color", "outline_width"], false),
            Class::Outline(OutlineAttr::Color) => (&["outline_color"], false),
            Class::Outline(OutlineAttr::Width) => (&["outline_width"], false),
            Class::Transform(_) => (crate::anim::transform_fields(&self.name), false),
            Class::Bound(_) if !outline_fields(&self.name).is_empty() => {
                (outline_fields(&self.name), false)
            }
            Class::Id
            | Class::Preset
            | Class::ResponsivePreset(_)
            | Class::Classes
            | Class::ResponsiveClasses(_)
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
    ScrollContainer,
    GridContainer,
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
/// follow the style fields in [`crate::anim::transform_channel_index`]
/// order, followed by `outline_color` and `outline_width`.
pub fn style_bits(name: &str) -> u64 {
    let transforms = crate::anim::transform_fields(name)
        .iter()
        .filter_map(|field| crate::anim::transform_channel_index(field))
        .fold(0, |mask, index| {
            mask | 1 << (mirui_schema::style::STYLE_FIELDS.len() + index)
        });
    let outlines = outline_fields(name).iter().fold(transforms, |mask, field| {
        let offset = match *field {
            "outline_color" => crate::anim::TRANSFORM_CHANNELS.len(),
            "outline_width" => crate::anim::TRANSFORM_CHANNELS.len() + 1,
            _ => return mask,
        };
        mask | 1 << (mirui_schema::style::STYLE_FIELDS.len() + offset)
    });
    let aspect = if name == "aspect_ratio" {
        outlines
            | 1 << (mirui_schema::style::STYLE_FIELDS.len()
                + crate::anim::TRANSFORM_CHANNELS.len()
                + 2)
    } else {
        outlines
    };
    let inset = if name == "inset" {
        aspect | style_bits("left") | style_bits("right") | style_bits("top") | style_bits("bottom")
    } else {
        aspect
    };
    fields_by_name(name).fold(inset, |mask, field| mask | field.id.raw_bit())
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

/// Whether `left` / `right` / `top` / `bottom` / `inset` place the target absolutely.
pub fn implies_absolute_position(has: impl Fn(&str) -> bool) -> bool {
    (has("left") || has("right") || has("top") || has("bottom")) && !has("position")
}

/// Resolve the attributes of one widget. `attrs` are in source order with
/// formatted text already expanded.
pub fn resolve<'a>(widget: &str, widget_span: Span, attrs: &'a [DsAttr]) -> WidgetPlan<'a> {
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

    if let Some(required) = desc.and_then(WidgetDescriptor::required_input)
        && !entries.iter().any(|e| {
            matches!(&e.kind, Kind::Authored(a) if a.name == required && a.binding == Binding::Static)
        })
    {
        errors.push(syn::Error::new(
            widget_span,
            format!("`{widget}` requires a static `{required}` input"),
        ));
    }
    let mut inferred = Vec::new();
    if implies_absolute_position(|name| has(&entries, name)) {
        let span = entries
            .iter()
            .find(|entry| {
                matches!(&entry.kind, Kind::Authored(authored)
                    if authored.written_fields().any(|field| matches!(field, "left" | "right" | "top" | "bottom")))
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

    entries.extend(inferred);
    if desc.is_some_and(|d| d.scroll_container) {
        entries.push(Entry {
            kind: Kind::Default(WidgetDefault::ScrollContainer),
            span: Span::call_site(),
        });
    }
    if desc.is_some_and(WidgetDescriptor::is_grid_container) {
        entries.push(Entry {
            kind: Kind::Default(WidgetDefault::GridContainer),
            span: Span::call_site(),
        });
    }
    WidgetPlan { entries, errors }
}

/// Attribute names a built-in widget may be given, for suggestions.
pub fn attribute_names() -> impl Iterator<Item = &'static str> {
    mirui_schema::style::common_field_names().chain([
        "frame",
        "border",
        "outline",
        "outline_color",
        "outline_width",
        "text",
        "image",
        "id",
        "style",
        "class",
        "col_span",
    ])
}

fn authored<'a>(
    widget: &str,
    desc: Option<&'static WidgetDescriptor>,
    attrs: &'a [DsAttr],
    errors: &mut Vec<syn::Error>,
) -> Vec<Entry<'a>> {
    let mut rules = AttributeRules::new(widget);
    let mut inputs = std::collections::BTreeMap::new();
    let mut entries = Vec::new();
    let mut properties = BTreeSet::new();
    for attr in attrs {
        if attr
            .name
            .as_ref()
            .is_some_and(|name| name == "animate" || name == "enter" || name == "exit")
        {
            continue;
        }
        let name = match rules.name(attr) {
            Ok(name) => name,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let span = AttributeRules::span(attr);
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
        let class = match classify(widget, desc, &name, &attr.value, binding, span) {
            Ok(class) => class,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let component_field = matches!(class, Class::Field | Class::BoundField)
            || matches!(class,Class::Style(field) if matches!(field.target,StyleTarget::Text | StyleTarget::Button));
        if let Some(&previous) = inputs.get(&name) {
            let mut error = if component_field {
                duplicate_property(&name, span)
            } else {
                duplicate_attribute(&name, span)
            };
            if !matches!(name.as_str(), "id" | "paragraph") {
                error.combine(syn::Error::new(
                    previous,
                    format!("first `{name}` input here"),
                ));
            }
            errors.push(error);
            continue;
        }
        inputs.insert(name.clone(), span);
        if component_field {
            properties.insert(name.clone());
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
        "style" => {
            if binding == Binding::Responsive {
                let layout = LayoutValue::parse_expr(value)?.expect("a layout placeholder");
                return Ok(Class::ResponsivePreset(Box::new(layout)));
            }
            return Ok(Class::Preset);
        }
        "class" => {
            if binding == Binding::Responsive {
                let layout = LayoutValue::parse_expr(value)?.expect("a layout placeholder");
                return Ok(Class::ResponsiveClasses(Box::new(layout)));
            }
            return Ok(Class::Classes);
        }
        "frame" if binding == Binding::Static => {
            let (width, height) = pair.unwrap_or((value, value));
            return Ok(Class::Frame {
                width,
                height,
                shared: pair.is_none(),
            });
        }
        "inset" if binding == Binding::Static => {
            let (horizontal, vertical) = pair.unwrap_or((value, value));
            return Ok(Class::Inset {
                horizontal,
                vertical,
                shared: pair.is_none(),
            });
        }
        "border" => {
            let (color, width) = pair.expect("the attribute rules require a two-element tuple");
            return Ok(Class::Border { color, width });
        }
        "outline" => {
            let (color, width) = pair.expect("the attribute rules require a two-element tuple");
            return Ok(Class::OutlineShorthand { color, width });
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
        check_self_axis_cycle(name, &layout)?;
        return Ok(Class::Responsive(prop, Box::new(layout)));
    }
    if binding == Binding::Static
        && (name == "scroll_offset"
            || (name == "transform" && desc.is_some())
            || (name == "spans" && desc.is_some_and(WidgetDescriptor::is_content_widget))
            || (name == "nine_slice" && widget == "Image"))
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
    if name == "outline_color" {
        return Ok(Class::Outline(OutlineAttr::Color));
    }
    if name == "outline_width" {
        return Ok(Class::Outline(OutlineAttr::Width));
    }
    if name == "aspect_ratio" {
        return Ok(Class::AspectRatio);
    }
    if desc.is_some_and(WidgetDescriptor::is_grid_container) {
        if name == "columns" {
            return Ok(Class::GridColumns);
        }
        if name == "row_height" {
            return Ok(Class::GridRowHeight);
        }
    }
    if name == "col_span" {
        return Ok(Class::ColSpan);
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

/// Reject direct same-axis self-dependencies on sizing attributes (e.g.,
/// `width: @width { ... }`), guiding authors to `@parent.width` / `@parent.height`.
fn check_self_axis_cycle(attr: &str, layout: &LayoutValue) -> syn::Result<()> {
    let (blocks_w, blocks_h) = match attr {
        "width" | "min_width" | "max_width" => (true, false),
        "height" | "min_height" | "max_height" => (false, true),
        "frame" => (true, true),
        _ => return Ok(()),
    };
    for dep in &layout.dependencies {
        if dep.source != Source::SelfNode {
            continue;
        }
        if blocks_w && blocks_h {
            return Err(syn::Error::new(
                dep.span,
                "`frame` cannot depend on its own `@width` or `@height`; use `@parent.width` / `@parent.height` instead",
            ));
        }
        if blocks_w && dep.axis == Axis::Width {
            return Err(syn::Error::new(
                dep.span,
                format!(
                    "`{attr}` cannot depend on its own `@width`; use `@parent.width` to read the parent's width, or `@height` for cross-axis sizing"
                ),
            ));
        }
        if blocks_h && dep.axis == Axis::Height {
            return Err(syn::Error::new(
                dep.span,
                format!(
                    "`{attr}` cannot depend on its own `@height`; use `@parent.height` to read the parent's height, or `@width` for cross-axis sizing"
                ),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/resolve.rs"]
mod tests;
