//! Attribute rules of one `ui!` widget, shared by `mirui-macros` and `mircc`.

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
    fields: std::collections::BTreeMap<&'static str, (Span, String)>,
}

impl<'widget> AttributeRules<'widget> {
    pub fn new(widget: &'widget str) -> Self {
        Self {
            widget,
            positional_consumed: false,
            fields: Default::default(),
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
            self.claim(name, channels.iter().copied(), span)?;
            if placeholder {
                return error("transform attributes do not support `@` binding".into());
            }

            return Ok(());
        }

        let builtin = widget_by_name(self.widget).is_some();
        if builtin && name == "id" && (attr.reactive || placeholder) {
            return error("`id` does not support reactive `$` or responsive `@` binding".into());
        }
        if matches!(name, "style" | "class") {
            return Ok(());
        }
        if name == "frame" {
            self.claim(name, ["width", "height"], span)?;
            if !attr.reactive
                && !placeholder
                && let Expr::Tuple(tuple) = &attr.value
                && tuple.elems.len() != 2
            {
                return Err(syn::Error::new_spanned(
                    tuple,
                    "`frame` tuple must have exactly two elements: (width, height)",
                ));
            }
            return Ok(());
        }
        if name == "inset" {
            self.claim(name, ["left", "right", "top", "bottom"], span)?;
            if !attr.reactive
                && !placeholder
                && let Expr::Tuple(tuple) = &attr.value
                && tuple.elems.len() != 2
            {
                return Err(syn::Error::new_spanned(
                    tuple,
                    "`inset` tuple must have exactly two elements: (horizontal, vertical)",
                ));
            }
            return Ok(());
        }
        if name == "aspect_ratio" {
            self.claim(name, ["aspect_ratio"], span)?;
            return Ok(());
        }
        if self.widget == "Grid" && matches!(name, "columns" | "row_height") {
            let field = if name == "columns" {
                "columns"
            } else {
                "row_height"
            };
            self.claim(name, [field], span)?;
            return Ok(());
        }
        if name == "col_span" {
            self.claim(name, ["col_span"], span)?;
            return Ok(());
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
            self.claim(name, ["border_color", "border_width"], span)?;
            if !matches!(&attr.value, Expr::Tuple(tuple) if tuple.elems.len() == 2) {
                return Err(syn::Error::new_spanned(
                    &attr.value,
                    "`border` must be a two-element tuple: (color, width)",
                ));
            }
            return Ok(());
        }
        if name == "outline" {
            if attr.reactive {
                return error(
                    "`outline` does not support reactive `$` binding; bind `outline_color` and `outline_width` separately".into(),
                );
            }
            if placeholder {
                return error(
                    "`outline` does not support layout-responsive `@` binding; bind `outline_color` and `outline_width` separately".into(),
                );
            }
            self.claim(name, ["outline_color", "outline_width"], span)?;
            if !matches!(&attr.value, Expr::Tuple(tuple) if tuple.elems.len() == 2) {
                return Err(syn::Error::new_spanned(
                    &attr.value,
                    "`outline` must be a two-element tuple: (color, width)",
                ));
            }
            return Ok(());
        }
        if matches!(name, "outline_color" | "outline_width") {
            let field = if name == "outline_color" {
                "outline_color"
            } else {
                "outline_width"
            };
            self.claim(name, [field], span)?;
            return Ok(());
        }
        self.claim(
            name,
            fields_by_name(name)
                .filter(|f| {
                    matches!(
                        f.target,
                        mirui_schema::style::StyleTarget::Layout
                            | mirui_schema::style::StyleTarget::Common
                    )
                })
                .map(|f| f.key),
            span,
        )?;
        if is_capacity_attr(self.widget, name) && (attr.reactive || placeholder) {
            return error(format!("`{name}` must be a compile-time constant"));
        }
        Ok(())
    }

    fn claim(
        &mut self,
        name: &str,
        fields: impl IntoIterator<Item = &'static str>,
        span: Span,
    ) -> syn::Result<()> {
        for field in fields {
            if let Some((at, source)) = self.fields.get(field) {
                let msg=match name {
                    "frame"=>"duplicate `width` or `height` attribute (conflicts with `frame`)".into(),
                    "inset"=>"duplicate `left`, `right`, `top`, or `bottom` attribute (conflicts with `inset`)".into(),
                    "border"=>"duplicate `border_color` or `border_width` attribute (conflicts with `border`)".into(),
                    "outline"=>"duplicate `outline_color` or `outline_width` attribute (conflicts with `outline`)".into(),
                    _ if !crate::anim::transform_fields(name).is_empty()=>"duplicate transform attribute".into(),
                    _ if source!=name=>format!("duplicate `{field}` attribute (already set by `{source}`)"),
                    _=>format!("duplicate `{field}` attribute"),
                };
                let mut error = syn::Error::new(span, msg);
                error.combine(syn::Error::new(
                    *at,
                    format!("first input for `{field}` here"),
                ));
                return Err(error);
            }
            self.fields.insert(field, (span, name.to_owned()));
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
