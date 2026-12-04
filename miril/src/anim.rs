//! Shared normalization of property transition declarations.

use mirui_schema::anim::{ANIM_SLOTS, AnimSlot};
use syn::{Expr, Ident, spanned::Spanned};
use xrune::ds_node::ds_attr::DsAttr;

/// Read the two static presence declarations shared by both UI backends.
pub fn parse_presence(attrs: &[DsAttr]) -> syn::Result<(Option<Expr>, Option<Expr>)> {
    let mut enter = None;
    let mut exit = None;
    for attr in attrs {
        let Some(name) = &attr.name else { continue };
        let target = if name == "enter" {
            &mut enter
        } else if name == "exit" {
            &mut exit
        } else {
            continue;
        };
        if target.is_some() {
            return Err(syn::Error::new(
                name.span(),
                format!("duplicate `{name}` attribute"),
            ));
        }
        if attr.reactive || crate::layout::is_layout_placeholder(&attr.value) {
            return Err(syn::Error::new(
                attr.value.span(),
                format!(
                    "`{name}` requires a static Rust expression without reactive or layout-responsive binding"
                ),
            ));
        }
        *target = Some(attr.value.clone());
    }
    Ok((enter, exit))
}

#[derive(Clone)]
pub struct TransitionIr {
    pub slots: Vec<AnimSlot>,
    pub key: Ident,
    pub value: Expr,
}

/// The `animate` declaration of one widget, with one error per rejected
/// declaration.
#[doc(hidden)]
pub fn parse_animate(attrs: &[DsAttr], custom: bool) -> (Vec<TransitionIr>, Vec<syn::Error>) {
    let mut transitions = Vec::new();
    let mut errors = Vec::new();
    let declarations = attrs
        .iter()
        .filter(|attr| attr.name.as_ref().is_some_and(|name| name == "animate"));
    for (index, attr) in declarations.enumerate() {
        match crate::ui_rules::check_animate_declaration(index > 0, attr)
            .and_then(|()| parse_transitions(&attr.value, custom))
        {
            Ok(entries) => transitions = entries,
            Err(error) => errors.push(error),
        }
    }
    (transitions, errors)
}

pub fn parse_transitions(value: &Expr, custom: bool) -> syn::Result<Vec<TransitionIr>> {
    let entries: Vec<&Expr> = match value {
        Expr::Paren(paren) => vec![&paren.expr],
        Expr::Tuple(tuple) => tuple.elems.iter().collect(),
        _ => {
            return Err(syn::Error::new(
                value.span(),
                "expected `animate: (key = transition, ...)`",
            ));
        }
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_slots = std::collections::BTreeSet::new();
    let mut transitions = Vec::new();
    for entry in entries {
        let Expr::Assign(assign) = entry else {
            return Err(syn::Error::new(entry.span(), "expected `key = transition`"));
        };
        let key = match assign.left.as_ref() {
            Expr::Path(path) if path.qself.is_none() => path.path.get_ident(),
            _ => None,
        }
        .ok_or_else(|| syn::Error::new(assign.left.span(), "expected an animation key"))?;
        let name = key.to_string();
        let slots: Vec<_> = ANIM_SLOTS
            .iter()
            .filter_map(|&(slot, canonical, aliases)| {
                (canonical == name || aliases.contains(&name.as_str())).then_some(slot)
            })
            .collect();
        if slots.is_empty() && !custom {
            return Err(syn::Error::new(
                key.span(),
                format!("unknown animation key `{key}`"),
            ));
        }
        if !seen.insert(name) || slots.iter().any(|&slot| !seen_slots.insert(slot)) {
            return Err(syn::Error::new(
                key.span(),
                format!("duplicate animation key `{key}`"),
            ));
        }
        transitions.push(TransitionIr {
            slots,
            key: key.clone(),
            value: (*assign.right).clone(),
        });
    }
    Ok(transitions)
}

pub fn validate_transform_attributes(attrs: &[DsAttr]) -> syn::Result<()> {
    if attrs
        .iter()
        .any(|attr| attr.name.as_ref().is_some_and(|name| name == "transform"))
        && let Some(name) = attrs
            .iter()
            .filter_map(|attr| attr.name.as_ref())
            .find(|name| {
                matches!(
                    name.to_string().as_str(),
                    "translate"
                        | "translate_x"
                        | "translate_y"
                        | "scale"
                        | "scale_x"
                        | "scale_y"
                        | "rotate"
                        | "rotate_deg"
                )
            })
    {
        return Err(syn::Error::new(
            name.span(),
            "`transform` cannot be combined with decomposed transform attributes",
        ));
    }
    Ok(())
}

/// Canonical transform channels, in bitmask order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransformChannel {
    TranslateX = 0,
    TranslateY = 1,
    ScaleX = 2,
    ScaleY = 3,
    RotateDeg = 4,
    Origin = 5,
    Opacity = 6,
}

impl TransformChannel {
    pub const ALL: [Self; 7] = [
        Self::TranslateX,
        Self::TranslateY,
        Self::ScaleX,
        Self::ScaleY,
        Self::RotateDeg,
        Self::Origin,
        Self::Opacity,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::TranslateX => "translate_x",
            Self::TranslateY => "translate_y",
            Self::ScaleX => "scale_x",
            Self::ScaleY => "scale_y",
            Self::RotateDeg => "rotate_deg",
            Self::Origin => "origin",
            Self::Opacity => "opacity",
        }
    }

    pub const fn rejects_float_literal(self) -> bool {
        matches!(self, Self::Origin | Self::Opacity)
    }

    pub const fn is_nonconstant_in_class(self) -> bool {
        matches!(self, Self::Origin)
    }

    pub fn from_field(field: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|channel| channel.name() == field)
    }
}

/// Canonical transform channel names, in bitmask order.
pub const TRANSFORM_CHANNELS: [&str; 7] = [
    TransformChannel::TranslateX.name(),
    TransformChannel::TranslateY.name(),
    TransformChannel::ScaleX.name(),
    TransformChannel::ScaleY.name(),
    TransformChannel::RotateDeg.name(),
    TransformChannel::Origin.name(),
    TransformChannel::Opacity.name(),
];

/// Position of a canonical transform channel in [`TRANSFORM_CHANNELS`].
pub fn transform_channel_index(field: &str) -> Option<usize> {
    TransformChannel::from_field(field).map(TransformChannel::index)
}

/// Whether any channel written by a transform attribute rejects bare float literals.
pub fn transform_attr_rejects_float(name: &str) -> bool {
    transform_fields(name)
        .iter()
        .filter_map(|field| TransformChannel::from_field(field))
        .any(TransformChannel::rejects_float_literal)
}

/// Whether a transform attribute cannot appear in a constant style class.
pub fn transform_attr_is_nonconstant_in_class(name: &str) -> bool {
    transform_fields(name)
        .iter()
        .filter_map(|field| TransformChannel::from_field(field))
        .any(TransformChannel::is_nonconstant_in_class)
}

/// Canonical fields written by a transform attribute, in axis order.
pub fn transform_fields(name: &str) -> &'static [&'static str] {
    match name {
        "translate" => &["translate_x", "translate_y"],
        "translate_x" => &["translate_x"],
        "translate_y" => &["translate_y"],
        "scale" => &["scale_x", "scale_y"],
        "scale_x" => &["scale_x"],
        "scale_y" => &["scale_y"],
        "rotate" | "rotate_deg" => &["rotate_deg"],
        "origin" => &["origin"],
        "opacity" => &["opacity"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn shorthands_normalize_into_distinct_builtin_slots() {
        let expression = syn::parse2(quote!((
            translate = A,
            scale = B,
            gap = C,
            frame = D,
            rotate = E
        )))
        .unwrap();
        let transitions = parse_transitions(&expression, false).unwrap();
        assert_eq!(
            transitions[0].slots,
            [AnimSlot::TranslateX, AnimSlot::TranslateY]
        );
        assert_eq!(transitions[1].slots, [AnimSlot::ScaleX, AnimSlot::ScaleY]);
        assert_eq!(
            transitions[2].slots,
            [AnimSlot::RowGap, AnimSlot::ColumnGap]
        );
        assert_eq!(transitions[3].slots, [AnimSlot::Width, AnimSlot::Height]);
        assert_eq!(transitions[4].slots, [AnimSlot::RotateDeg]);

        let expression = syn::parse2(quote!((scale = A, scale_x = B))).unwrap();
        assert!(parse_transitions(&expression, false).is_err());
        let expression = syn::parse2(quote!((yaw = A))).unwrap();
        assert!(parse_transitions(&expression, false).is_err());
        assert!(
            parse_transitions(&expression, true).unwrap()[0]
                .slots
                .is_empty()
        );
    }
}
