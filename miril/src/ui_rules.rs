//! Attribute rules of one `ui!` widget, shared by `mirui-macros` and `mircc`.

use std::collections::BTreeSet;

use mirui_schema::style::fields_by_name;
use mirui_schema::widget::{primary_attr_for, widget_by_name};
use proc_macro2::Span;
use syn::Expr;
use syn::spanned::Spanned;
use xrune::ds_node::ds_attr::DsAttr;

use crate::layout::is_layout_placeholder;

/// Tracks the attributes seen so far on one widget. Feed attributes in source
/// order, after formatted text has been expanded.
pub struct AttributeRules<'widget> {
    widget: &'widget str,
    positional_consumed: bool,
    transforms: BTreeSet<&'static str>,
    fields: BTreeSet<&'static str>,
    once: BTreeSet<String>,
    frame: bool,
    border: bool,
}

impl<'widget> AttributeRules<'widget> {
    pub fn new(widget: &'widget str) -> Self {
        Self {
            widget,
            positional_consumed: false,
            transforms: BTreeSet::new(),
            fields: BTreeSet::new(),
            once: BTreeSet::new(),
            frame: false,
            border: false,
        }
    }

    /// The attribute name, resolving a positional argument to the widget's
    /// primary attribute.
    pub fn name(&mut self, attr: &DsAttr) -> syn::Result<String> {
        if let Some(name) = &attr.name {
            return Ok(name.to_string());
        }
        let widget = self.widget;
        match (primary_attr_for(widget), self.positional_consumed) {
            (Some(primary), false) => {
                self.positional_consumed = true;
                Ok(primary.to_string())
            }
            (Some(_), true) => Err(syn::Error::new(
                attr.value.span(),
                format!("{widget} accepts only one positional argument; pass extra fields by name"),
            )),
            (None, _) => Err(syn::Error::new(
                attr.value.span(),
                format!("{widget} does not accept positional arguments; use `name: value` form"),
            )),
        }
    }

    pub fn span(attr: &DsAttr) -> Span {
        attr.name
            .as_ref()
            .map_or_else(|| attr.value.span(), syn::Ident::span)
    }

    /// Reject duplicates, conflicting shorthands and unsupported binding forms.
    pub fn check(&mut self, name: &str, attr: &DsAttr) -> syn::Result<()> {
        let span = Self::span(attr);
        let error = |message: String| Err(syn::Error::new(span, message));
        let placeholder = is_layout_placeholder(&attr.value);

        let channels = if widget_by_name(self.widget).is_some() {
            crate::anim::transform_fields(name)
        } else {
            &[]
        };
        if !channels.is_empty() {
            if channels.iter().any(|field| !self.transforms.insert(*field)) {
                return error("duplicate transform attribute".into());
            }
            if placeholder {
                return error("transform attributes do not support `@` binding".into());
            }
            self.fields.extend(channels.iter().copied());
            return Ok(());
        }

        let builtin = widget_by_name(self.widget).is_some();
        if builtin && name == "id" && (attr.reactive || placeholder) {
            return error("`id` does not support reactive `$` or responsive `@` binding".into());
        }
        if builtin && name == "gap" && (attr.reactive || placeholder) {
            return error(
                "`gap` shorthand does not support `$` or `@` (use `row_gap`/`column_gap`)".into(),
            );
        }
        if matches!(name, "style" | "class") {
            if placeholder {
                return error(format!(
                    "`{name}` does not support layout-responsive `@` binding"
                ));
            }
            if !self.once.insert(name.into()) {
                return error(format!("duplicate `{name}` attribute"));
            }
            return Ok(());
        }
        if name == "frame" {
            if attr.reactive {
                return error(
                    "`frame` does not support reactive `$` binding; bind `width` and `height` separately".into(),
                );
            }
            if placeholder {
                return error(
                    "`frame` does not support layout-responsive `@` binding; bind `width` and `height` separately".into(),
                );
            }
            if self.frame || self.fields.contains("width") || self.fields.contains("height") {
                return error(
                    "duplicate `width` or `height` attribute (conflicts with `frame`)".into(),
                );
            }
            self.frame = true;
            self.fields.extend(["width", "height"]);
            if let Expr::Tuple(tuple) = &attr.value
                && tuple.elems.len() != 2
            {
                return Err(syn::Error::new_spanned(
                    tuple,
                    "`frame` tuple must have exactly two elements: (width, height)",
                ));
            }
            return Ok(());
        }
        if self.frame && matches!(name, "width" | "height") {
            return error(format!(
                "duplicate `{name}` attribute (already set by `frame`)"
            ));
        }
        if name == "border" {
            if attr.reactive {
                return error(
                    "`border` does not support reactive `$` binding; bind `border_color` and `border_width` separately".into(),
                );
            }
            if placeholder {
                return error(
                    "`border` does not support layout-responsive `@` binding; bind `border_color` and `border_width` separately".into(),
                );
            }
            if self.border
                || self.fields.contains("border_color")
                || self.fields.contains("border_width")
            {
                return error(
                    "duplicate `border_color` or `border_width` attribute (conflicts with `border`)"
                        .into(),
                );
            }
            if !matches!(&attr.value, Expr::Tuple(tuple) if tuple.elems.len() == 2) {
                return Err(syn::Error::new_spanned(
                    &attr.value,
                    "`border` must be a two-element tuple: (color, width)",
                ));
            }
            self.border = true;
            self.fields.extend(["border_color", "border_width"]);
            return Ok(());
        }
        if self.border && matches!(name, "border_color" | "border_width") {
            return error(format!(
                "duplicate `{name}` attribute (already set by `border`)"
            ));
        }
        for field in fields_by_name(name) {
            if !self.fields.insert(field.key)
                && field.target == mirui_schema::style::StyleTarget::Layout
            {
                return error(format!("duplicate `{}` attribute", field.key));
            }
        }

        if is_capacity_attr(self.widget, name) {
            if self.once.contains(name) {
                return error(format!("duplicate `{name}`"));
            }
            if attr.reactive || placeholder {
                return error(format!("`{name}` must be a compile-time constant"));
            }
            self.once.insert(name.into());
        }
        Ok(())
    }
}

/// Whether `name` reserves text storage on `widget`. Elsewhere it is an
/// ordinary property name.
pub fn is_capacity_attr(widget: &str, name: &str) -> bool {
    (name == "preedit_capacity" && widget == "TextInput")
        || (name == "capacity" && matches!(widget, "Text" | "Button" | "TextInput"))
}

/// A widget takes at most one `animate` attribute, and it is static.
pub fn check_animate_declaration(seen: bool, attr: &DsAttr) -> syn::Result<()> {
    if seen || attr.reactive {
        return Err(syn::Error::new_spanned(
            &attr.value,
            "expected a single static `animate` declaration",
        ));
    }
    Ok(())
}
