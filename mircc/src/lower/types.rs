//! Shared lowering types, metadata tables, and AST/property utility helpers.

use std::collections::BTreeMap;

use miril::layout::{Axis, Dependency, Source};
use miril::style::StyleIr;
use miril::ui::UiNodeIr;
use mirui::types::{Color, Fixed};
use mirui_schema::color::ColorTokenId;
use mirui_schema::prop::{PropId, PropValueKind};
use mirvm::format::{FormatPart, ModuleBuilder};
use mirvm::val::Val;
use syn::{Expr, ExprLit, Lit, ReturnType, Stmt, Type};

use crate::error::CompileError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExprTy {
    Transition,
    Motion,
    StyleSheet,
    Transform,
    Transform3D,
    Unit,
    Bool,
    I32,
    U32,
    Fixed,
    Color,
    ColorToken,
    Dimension,
    Enum(u16),
    Str,
    Entity,
    Option,
    Result,
    Signal(SignalElem),
    Unknown,
}

/// Value type stored in a `Signal<T>`, as far as the compiler can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SignalElem {
    Bool,
    I32,
    U32,
    Fixed,
    Color,
    ColorToken,
    Dimension,
    Enum(u16),
    Str,
    Unknown,
}

impl SignalElem {
    pub(super) fn of(ty: ExprTy) -> Self {
        match ty {
            ExprTy::Bool => Self::Bool,
            ExprTy::I32 => Self::I32,
            ExprTy::U32 => Self::U32,
            ExprTy::Fixed => Self::Fixed,
            ExprTy::Color => Self::Color,
            ExprTy::ColorToken => Self::ColorToken,
            ExprTy::Dimension => Self::Dimension,
            ExprTy::Enum(type_id) => Self::Enum(type_id),
            ExprTy::Str => Self::Str,
            _ => Self::Unknown,
        }
    }

    pub(super) fn ty(self) -> ExprTy {
        match self {
            Self::Bool => ExprTy::Bool,
            Self::I32 => ExprTy::I32,
            Self::U32 => ExprTy::U32,
            Self::Fixed => ExprTy::Fixed,
            Self::Color => ExprTy::Color,
            Self::ColorToken => ExprTy::ColorToken,
            Self::Dimension => ExprTy::Dimension,
            Self::Enum(type_id) => ExprTy::Enum(type_id),
            Self::Str => ExprTy::Str,
            Self::Unknown => ExprTy::Unknown,
        }
    }
}

#[derive(Clone)]
pub(super) struct EnumMeta {
    pub(super) type_id: u16,
    pub(super) has_payloads: bool,
    pub(super) variants: BTreeMap<String, (u32, Option<ExprTy>)>,
}

#[derive(Clone)]
pub(super) enum ConstValue {
    Scalar(Val, ExprTy),
    Str(String),
    Array(Vec<ConstValue>),
    StylePreset(Box<StyleIr>),
    Presence(mirui_schema::anim::PresenceSpec),
}

pub(super) struct ModelMeta {
    pub(super) slot_index: u8,
    pub(super) fields: BTreeMap<String, (u16, ExprTy)>,
    pub(super) owned_children: BTreeMap<String, String>,
    pub(super) methods: BTreeMap<String, (u16, bool, ExprTy)>, // (fn_idx, mut_self, ret_ty)
}

#[derive(Clone, Copy)]
pub(super) struct FnMeta {
    pub(super) fn_idx: u16,
    pub(super) ret_ty: ExprTy,
}

#[derive(Clone)]
pub(super) enum ModelBinding {
    Local(String),
    Host(String, u16),
}

#[derive(Clone, Default)]
pub(super) struct ComposeEnv {
    pub(super) module_path: String,
    pub(super) model_params: BTreeMap<String, ModelBinding>,
    pub(super) plain_params: Vec<(String, ExprTy)>,
    pub(super) animated_params: BTreeMap<String, (u8, ExprTy)>,
    pub(super) const_overrides: BTreeMap<String, ConstValue>,
    pub(super) niche_overrides: BTreeMap<String, Vec<UiNodeIr>>,
}

pub(super) struct LoopTarget {
    pub(super) continue_pc: Option<usize>,
    pub(super) continue_jumps: Vec<usize>,
    pub(super) break_jumps: Vec<usize>,
}

pub(super) fn encode_layout_dep(builder: &mut ModuleBuilder, dep: &Dependency) -> (u8, u16) {
    let axis = match dep.axis {
        Axis::Width => 0u8,
        Axis::Height => 1u8,
    };
    let named_str = match &dep.source {
        Source::Nearest => u16::MAX,
        Source::Named(name) => builder.add_str(name),
    };
    (axis, named_str)
}

pub(super) fn extract_str_or_ident(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(s), ..
        }) => Some(s.value()),
        Expr::Path(p) => Some(path_to_string(&p.path)),
        Expr::Call(call) => {
            if let Some(arg) = call.args.first() {
                extract_str_or_ident(arg)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn path_to_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

pub(super) fn type_short_name(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => tp
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default(),
        Type::Tuple(t) if t.elems.is_empty() => "()".into(),
        Type::Reference(r) => format!("&{}", type_short_name(&r.elem)),
        _ => String::new(),
    }
}

pub(super) fn return_type_short_name(ret: &ReturnType) -> String {
    match ret {
        ReturnType::Default => "()".into(),
        ReturnType::Type(_, ty) => type_short_name(ty),
    }
}

pub(super) fn default_val_for_ty(ty: ExprTy) -> Val {
    match ty {
        ExprTy::Bool => Val::bool(false),
        ExprTy::I32 => Val::i32(0),
        ExprTy::U32 => Val::u32(0),
        ExprTy::Fixed => Val::fixed(Fixed::ZERO),
        ExprTy::Color => Val::color(Color::rgba(0, 0, 0, 0)),
        ExprTy::ColorToken => Val::builtin_color_token(ColorTokenId::Primary),
        ExprTy::Dimension => Val::dimension_auto(),
        ExprTy::Enum(type_id) => Val::enum_val(type_id, 0),
        ExprTy::Option => Val::NONE,
        _ => Val::UNIT,
    }
}

pub(super) fn expected_ty_for_prop(prop: PropId) -> ExprTy {
    match prop {
        PropId::Width
        | PropId::Height
        | PropId::MinWidth
        | PropId::MinHeight
        | PropId::MaxWidth
        | PropId::MaxHeight
        | PropId::Left
        | PropId::Top
        | PropId::RowGap
        | PropId::ColumnGap => ExprTy::Dimension,
        PropId::BorderWidth
        | PropId::BorderRadius
        | PropId::TranslateX
        | PropId::TranslateY
        | PropId::ScaleX
        | PropId::ScaleY
        | PropId::RotateDeg
        | PropId::SliderValue
        | PropId::SliderMin
        | PropId::SliderMax
        | PropId::TabBarIndicatorHeight
        | PropId::ProgressValue
        | PropId::LazyListExtent => ExprTy::Fixed,
        PropId::SwitchOn | PropId::CheckboxChecked | PropId::Visible => ExprTy::Bool,
        PropId::Direction
        | PropId::Opacity
        | PropId::LazyListItems
        | PropId::FontSize
        | PropId::Page
        | PropId::MirrorFade
        | PropId::TabBarCount
        | PropId::TabBarSelected
        | PropId::ImageCompositeMode => ExprTy::U32,
        PropId::BackgroundColor
        | PropId::BorderColor
        | PropId::TextColor
        | PropId::ButtonNormalColor
        | PropId::ButtonPressedColor
        | PropId::TabBarIndicatorColor
        | PropId::SliderTrackColor
        | PropId::SliderFillColor
        | PropId::SliderThumbColor
        | PropId::CheckboxUncheckedColor
        | PropId::CheckboxCheckedColor
        | PropId::SwitchOffColor
        | PropId::SwitchOnColor => ExprTy::Color,
        PropId::TextContent
        | PropId::ImageSource
        | PropId::Class
        | PropId::FontFamily
        | PropId::Paragraph
        | PropId::PageTransition
        | PropId::MirrorSource
        | PropId::IconPath => ExprTy::Str,
        _ => ExprTy::Unknown,
    }
}

pub(super) fn parse_format_spec_flags(fmt_part: &str) -> Result<(u8, u8), CompileError> {
    if fmt_part.is_empty() {
        return Ok((0, 0));
    }
    let mut rest = fmt_part;
    let mut flags: u8 = 0;

    if let Some(after) = rest.strip_prefix('+') {
        flags |= FormatPart::FMT_SIGN_PLUS;
        rest = after;
    }

    if let Some(before) = rest.strip_suffix('x') {
        flags |= FormatPart::FMT_KIND_LOWER_HEX;
        rest = before;
    } else if let Some(before) = rest.strip_suffix('X') {
        flags |= FormatPart::FMT_KIND_UPPER_HEX;
        rest = before;
    } else if let Some(before) = rest.strip_suffix('b') {
        flags |= FormatPart::FMT_KIND_BIN;
        rest = before;
    }

    let (width_part, prec_part) = match rest.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (rest, None),
    };

    if let Some(p_str) = prec_part {
        let prec: u8 = p_str.parse().map_err(|_| CompileError::Unsupported {
            detail: format!("unsupported format precision `:{fmt_part}`"),
        })?;
        if prec > 6 {
            return Err(CompileError::Unsupported {
                detail: format!("format precision `:.{prec}` exceeds maximum of 6 decimal places"),
            });
        }
        flags |= FormatPart::encode_precision(Some(prec));
    }

    let width = if width_part.is_empty() {
        0
    } else if let Some(after_zero) = width_part.strip_prefix('0') {
        flags |= FormatPart::FMT_ZERO_PAD;
        if after_zero.is_empty() {
            0
        } else {
            after_zero
                .parse::<u8>()
                .map_err(|_| CompileError::Unsupported {
                    detail: format!("unsupported format specifier `:{fmt_part}`"),
                })?
        }
    } else {
        width_part
            .parse::<u8>()
            .map_err(|_| CompileError::Unsupported {
                detail: format!("unsupported format specifier `:{fmt_part}`"),
            })?
    };

    Ok((width, flags))
}

pub(super) fn expected_ty_for_value_kind(kind: PropValueKind) -> ExprTy {
    match kind {
        PropValueKind::Bool => ExprTy::Bool,
        PropValueKind::U16 | PropValueKind::U32 | PropValueKind::U64 => ExprTy::U32,
        PropValueKind::Fixed => ExprTy::Fixed,
        PropValueKind::ThemedColor | PropValueKind::OptionalThemedColor => ExprTy::Color,
        PropValueKind::Dimension => ExprTy::Dimension,
        PropValueKind::FontSize => ExprTy::U32,
        PropValueKind::Str => ExprTy::Str,
        _ => ExprTy::Unknown,
    }
}

pub(super) fn coerce_const_for_value_kind(kind: PropValueKind, val: Val) -> Val {
    match kind {
        PropValueKind::Fixed => val
            .as_i32()
            .map(|i| Val::fixed(Fixed::from_int(i)))
            .unwrap_or(val),
        PropValueKind::U16 | PropValueKind::U32 | PropValueKind::U64 | PropValueKind::FontSize => {
            val.as_i32()
                .map(|i| Val::u32(i.max(0) as u32))
                .unwrap_or(val)
        }
        _ => val,
    }
}

pub(super) fn extract_localized_key(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Macro(m) if m.mac.path.is_ident("t") => {
            syn::parse2::<syn::LitStr>(m.mac.tokens.clone())
                .ok()
                .map(|s| s.value())
        }
        Expr::Call(call) => {
            if let Expr::Path(p) = call.func.as_ref() {
                let name = path_to_string(&p.path);
                if (name.ends_with("Localized::new") || name.ends_with("Localized::dynamic"))
                    && let Some(Expr::Lit(ExprLit {
                        lit: Lit::Str(s), ..
                    })) = call.args.first()
                {
                    return Some(s.value());
                }
            }
            None
        }
        _ => None,
    }
}

pub(super) fn extract_font_token_name(expr: &Expr) -> Option<String> {
    let e = unwrap_expr_wrappers(expr);
    if let Expr::Path(p) = e {
        let name = path_to_string(&p.path);
        return match name.as_str() {
            "FontToken::Default" | "Default" => Some("default".into()),
            "FontToken::Heading" | "Heading" => Some("heading".into()),
            "FontToken::Mono" | "Mono" => Some("mono".into()),
            _ => None,
        };
    }
    if let Expr::Call(call) = e
        && let Expr::Path(p) = call.func.as_ref()
    {
        let name = path_to_string(&p.path);
        if (name.ends_with("FontToken::dynamic") || name.ends_with("FontToken::custom"))
            && let Some(Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            })) = call.args.first()
        {
            return Some(s.value());
        }
    }
    None
}

pub(super) fn coerce_const_for_prop(prop: PropId, val: Val) -> Val {
    match prop {
        PropId::BorderWidth
        | PropId::BorderRadius
        | PropId::TranslateX
        | PropId::TranslateY
        | PropId::ScaleX
        | PropId::ScaleY
        | PropId::RotateDeg
        | PropId::SliderValue
        | PropId::ProgressValue
        | PropId::LazyListExtent => {
            if let Ok(i) = val.as_i32() {
                Val::fixed(Fixed::from_int(i))
            } else {
                val
            }
        }
        PropId::LazyListItems | PropId::FontSize => {
            if let Ok(i) = val.as_i32() {
                Val::u32(i.max(0) as u32)
            } else {
                val
            }
        }
        _ => val,
    }
}

pub(super) fn host_field_slot_hint(name: &str) -> u16 {
    (fnv1a64(name.as_bytes()) & 0xffff) as u16
}

pub(super) fn path_tail(expr: &Expr) -> Option<String> {
    if let Expr::Path(p) = unwrap_expr_wrappers(expr) {
        p.path.segments.last().map(|s| s.ident.to_string())
    } else {
        None
    }
}

pub(super) fn unwrap_expr_wrappers(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            Expr::Block(b)
                if b.label.is_none()
                    && b.block.stmts.len() == 1
                    && matches!(b.block.stmts[0], Stmt::Expr(_, None)) =>
            {
                if let Stmt::Expr(inner, None) = &b.block.stmts[0] {
                    expr = inner;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    expr
}

pub(super) fn collect_use_compose_aliases(
    uses: &[syn::ItemUse],
    out: &mut BTreeMap<String, (String, String)>,
) {
    fn walk(
        tree: &syn::UseTree,
        prefix: &mut Vec<String>,
        out: &mut BTreeMap<String, (String, String)>,
    ) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                walk(&p.tree, prefix, out);
                prefix.pop();
            }
            syn::UseTree::Name(n) => {
                let item = n.ident.to_string();
                record_alias(prefix, &item, &item, out);
            }
            syn::UseTree::Rename(r) => {
                let item = r.ident.to_string();
                let alias = r.rename.to_string();
                record_alias(prefix, &item, &alias, out);
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    walk(item, prefix, out);
                }
            }
            syn::UseTree::Glob(_) => {}
        }
    }

    fn record_alias(
        prefix: &[String],
        item: &str,
        alias: &str,
        out: &mut BTreeMap<String, (String, String)>,
    ) {
        let Some(first) = prefix.first() else {
            return;
        };
        if matches!(
            first.as_str(),
            "mirui" | "mirvm" | "mirx" | "core" | "alloc" | "std" | "self" | "super" | "crate"
        ) {
            return;
        }
        if !item.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
            return;
        }
        let ns = prefix.join("::");
        out.insert(alias.to_string(), (ns, item.to_string()));
    }

    let mut prefix = Vec::new();
    for item_use in uses {
        walk(&item_use.tree, &mut prefix, out);
    }
}

pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
