//! Modular Playground-Studio Live Model Inspector (`mircc/src/preview/hud/models/`).
//!
//! Decomposed into focused, small submodules:
//! - `mod.rs`: reactive `#[mirui::model]` rows (`ModelRowItem`, `ModelInspectorHud`),
//!   action payloads, and inline `TextDocument` validation/revert helpers.
//! - `tree.rs`: `ModelTreeController` structural/value FNV-1a fingerprinting and
//!   `ModelNodeSnapshot` / `InspectedChild` collection flattener.
//! - `values_scalar.rs` & `values_composite.rs`: type-aware `InspectedValue` row builders.
//! - `panel.rs` & `value_row.rs`: 100% `ColorToken`-driven `#[mirui::compose]` Studio sidebar.

mod panel;
mod tree;
mod value_row;
mod values_composite;
mod values_scalar;

use mirui::core::model::ModelList;
use mirui::types::Fixed;
use mirui::ui::widgets::TextDocument;
use mirvm::inspect::{DimensionKind, ModelEditOp, ModelEditTarget, ScalarInput};

use crate::preview::session::PreviewSession;

pub(crate) use panel::compose_models_sidebar;
pub(crate) use tree::ModelTreeController;

/// Visual & interactive control category of a flattened [`ModelRowItem`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowKindTag {
    #[default]
    ReadOnly,
    ModelHeader,
    ChildSection,
    ItemHeader,
    Bool,
    Toggle2,
    Numeric,
    Text,
    Color,
    Cycle,
    Composite,
}

/// Action executed when tapping a control on a [`ModelRowItem`].
#[derive(Clone, Debug)]
pub enum RowTapOp {
    None,
    ToggleCollapse(String),
    Edit {
        target: ModelEditTarget,
        op: ModelEditOp,
    },
    Inline(InlineEditSession),
}

/// Active inline `TextInput` session bound to `ModelInspectorHud.editor_doc`.
#[derive(Clone, Debug)]
pub struct InlineEditSession {
    pub row_key: String,
    pub title: String,
    pub placeholder: String,
    pub initial_text: String,
    pub kind: InlineEditKind,
}

#[derive(Clone, Debug)]
pub enum InlineEditKind {
    String {
        target: ModelEditTarget,
        original: String,
    },
    Char {
        target: ModelEditTarget,
    },
    Signed {
        target: ModelEditTarget,
        type_name: &'static str,
        min: i64,
        max: i64,
    },
    Unsigned {
        target: ModelEditTarget,
        type_name: &'static str,
        max: u64,
    },
    Float {
        target: ModelEditTarget,
        is_fixed: bool,
    },
    Color {
        target: ModelEditTarget,
        original: (u8, u8, u8, u8),
    },
    DimensionNum {
        target: ModelEditTarget,
        kind: DimensionKind,
    },
    CollectionInsertKey {
        target: ModelEditTarget,
        child_idx: u16,
    },
}

/// UI events dispatched from the Studio Model Inspector sidebar into `SharedHostState`.
#[derive(Clone, Debug)]
pub enum ModelUiAction {
    RowOp(RowTapOp),
    InlineTextChanged,
    CommitInlineEdit,
    CancelInlineEdit,
}

/// One reactive flattened row inside `ModelInspectorHud.rows`.
#[mirui::model]
#[derive(Clone)]
pub struct ModelRowItem {
    #[observe]
    pub key: String,
    #[observe]
    pub indent_px: i32,
    #[observe]
    pub kind_tag: RowKindTag,
    #[observe]
    pub has_caret: bool,
    #[observe]
    pub expanded: bool,
    #[observe]
    pub name: String,
    #[observe]
    pub type_badge: String,
    #[observe]
    pub display: String,
    #[observe]
    pub aux_badge: String,
    #[observe]
    pub bool_on: bool,
    #[observe]
    pub warn_left: bool,
    #[observe]
    pub left_label: &'static str,
    #[observe]
    pub right_label: &'static str,
    #[observe]
    pub can_add: bool,
    #[observe]
    pub can_clear: bool,
    #[observe]
    pub has_remove: bool,
    #[observe]
    pub is_editing: bool,
    #[observe]
    pub swatch_r: u8,
    #[observe]
    pub swatch_g: u8,
    #[observe]
    pub swatch_b: u8,
    #[observe]
    pub swatch_a: u8,
    pub primary_op: RowTapOp,
    pub dec_op: RowTapOp,
    pub inc_op: RowTapOp,
    pub add_op: RowTapOp,
    pub clear_op: RowTapOp,
    pub remove_op: RowTapOp,
}

impl Default for ModelRowItem {
    fn default() -> Self {
        Self {
            key: String::new(),
            indent_px: 0,
            kind_tag: RowKindTag::ReadOnly,
            has_caret: false,
            expanded: true,
            name: String::new(),
            type_badge: String::new(),
            display: String::new(),
            aux_badge: String::new(),
            bool_on: false,
            warn_left: false,
            left_label: "",
            right_label: "",
            can_add: false,
            can_clear: false,
            has_remove: false,
            is_editing: false,
            swatch_r: 0,
            swatch_g: 0,
            swatch_b: 0,
            swatch_a: 255,
            primary_op: RowTapOp::None,
            dec_op: RowTapOp::None,
            inc_op: RowTapOp::None,
            add_op: RowTapOp::None,
            clear_op: RowTapOp::None,
            remove_op: RowTapOp::None,
        }
    }
}

#[mirui::model]
impl ModelRowItem {
    pub fn apply_spec(&mut self, next: ModelRowItem) {
        macro_rules! sync {
            ($f:ident) => {
                if self.$f != next.$f {
                    self.$f = next.$f;
                }
            };
        }
        sync!(key);
        sync!(indent_px);
        sync!(kind_tag);
        sync!(has_caret);
        sync!(expanded);
        sync!(name);
        sync!(type_badge);
        sync!(display);
        sync!(aux_badge);
        sync!(bool_on);
        sync!(warn_left);
        sync!(left_label);
        sync!(right_label);
        sync!(can_add);
        sync!(can_clear);
        sync!(has_remove);
        sync!(is_editing);
        sync!(swatch_r);
        sync!(swatch_g);
        sync!(swatch_b);
        sync!(swatch_a);
        self.primary_op = next.primary_op;
        self.dec_op = next.dec_op;
        self.inc_op = next.inc_op;
        self.add_op = next.add_op;
        self.clear_op = next.clear_op;
        self.remove_op = next.remove_op;
    }
}

/// Root reactive model driving the Studio Model Inspector sidebar.
#[mirui::model]
pub struct ModelInspectorHud {
    #[observe]
    pub count_badge: String,
    #[observe]
    pub is_empty: bool,
    #[observe]
    pub editing_active: bool,
    #[observe]
    pub editing_title: String,
    #[observe]
    pub editing_error: String,
    pub editor_doc: mirui::model!(owned TextDocument),
    pub rows: mirui::model!(owned ModelList<ModelRowItem>),
}

impl Default for ModelInspectorHud {
    fn default() -> Self {
        let mut doc = TextDocument::new();
        let _ = doc.set_capacity(4096);
        Self {
            count_badge: "0".to_string(),
            is_empty: true,
            editing_active: false,
            editing_title: String::new(),
            editing_error: String::new(),
            editor_doc: doc.into(),
            rows: ModelList::new().into(),
        }
    }
}

#[mirui::model]
impl ModelInspectorHud {
    pub fn set_editor_banner(&mut self, active: bool, title: String, err: String) {
        if self.editing_active != active {
            self.editing_active = active;
        }
        if self.editing_title != title {
            self.editing_title = title;
        }
        if self.editing_error != err {
            self.editing_error = err;
        }
    }

    pub fn set_editing_error(&mut self, err: String) {
        if self.editing_error != err {
            self.editing_error = err;
        }
    }

    pub fn sync_rows(&mut self, count_badge: String, specs: Vec<ModelRowItem>) {
        let empty = specs.is_empty();
        if self.count_badge != count_badge {
            self.count_badge = count_badge;
        }
        if self.is_empty != empty {
            self.is_empty = empty;
        }

        let same_structure = self.rows.len() == specs.len()
            && self
                .rows
                .iter()
                .zip(specs.iter())
                .all(|(cur, next)| cur.key() == next.key && cur.kind_tag() == next.kind_tag);

        if same_structure {
            for (idx, spec) in specs.into_iter().enumerate() {
                if let Some(item) = self.rows.get_mut(idx) {
                    item.apply_spec(spec);
                }
            }
        } else {
            self.rows.clear();
            let _ = self.rows.reserve(specs.len());
            for spec in specs {
                let _ = self.rows.try_push(spec);
            }
        }
    }
}

pub(crate) fn parse_hex_rgba(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some((r, g, b, a))
        }
        _ => None,
    }
}

/// Apply or validate the text inside `inline_edit`.
pub(crate) fn apply_inline_edit(
    session: &mut PreviewSession,
    inline: &InlineEditSession,
    raw_text: &str,
    live_stream_only: bool,
) -> Result<bool, String> {
    match &inline.kind {
        InlineEditKind::String { target, .. } => {
            session.edit_model(target, ModelEditOp::SetString(raw_text.to_string()))
        }
        InlineEditKind::Color { target, .. } => {
            let Some((r, g, b, a)) = parse_hex_rgba(raw_text) else {
                return if live_stream_only {
                    Ok(false)
                } else {
                    Err("Expected #RRGGBB or #RRGGBBAA hex color".to_string())
                };
            };
            session.edit_model(
                target,
                ModelEditOp::SetScalar(ScalarInput::Color { r, g, b, a }),
            )
        }
        _ if live_stream_only => Ok(false),
        InlineEditKind::Char { target } => {
            let mut chars = raw_text.chars();
            let Some(ch) = chars.next() else {
                return Err("Expected 1 Unicode scalar character".to_string());
            };
            if chars.next().is_some() {
                return Err("Expected a single character".to_string());
            }
            session.edit_model(target, ModelEditOp::SetScalar(ScalarInput::Char(ch)))
        }
        InlineEditKind::Signed {
            target,
            type_name,
            min,
            max,
        } => {
            let val = raw_text
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("Invalid {type_name} integer"))?;
            if val < *min || val > *max {
                return Err(format!("Out of range for {type_name} ({min}..={max})"));
            }
            session.edit_model(target, ModelEditOp::SetScalar(ScalarInput::Signed(val)))
        }
        InlineEditKind::Unsigned {
            target,
            type_name,
            max,
        } => {
            let val = raw_text
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("Invalid {type_name} unsigned integer"))?;
            if val > *max {
                return Err(format!("Out of range for {type_name} (0..={max})"));
            }
            session.edit_model(target, ModelEditOp::SetScalar(ScalarInput::Unsigned(val)))
        }
        InlineEditKind::Float { target, is_fixed } => {
            let val = raw_text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| "Expected finite number".to_string())?;
            let input = if *is_fixed {
                ScalarInput::FixedFloat(val)
            } else {
                ScalarInput::Float(val)
            };
            session.edit_model(target, ModelEditOp::SetScalar(input))
        }
        InlineEditKind::DimensionNum { target, kind } => {
            let val = raw_text
                .trim()
                .strip_suffix('%')
                .or_else(|| raw_text.trim().strip_suffix("px"))
                .unwrap_or(raw_text.trim())
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| "Expected finite dimension number".to_string())?;
            session.edit_model(
                target,
                ModelEditOp::SetScalar(ScalarInput::Dimension {
                    kind: *kind,
                    raw_bits: Fixed::from_f32(val).to_bits(),
                }),
            )
        }
        InlineEditKind::CollectionInsertKey { target, child_idx } => {
            let trimmed = raw_text.trim();
            let key = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
            session.edit_model(
                target,
                ModelEditOp::CollectionPushDefault {
                    child_idx: *child_idx,
                    key,
                },
            )
        }
    }
}

/// Revert any live-streamed edits when the user cancels an inline editing session (`Esc` / `×`).
pub(crate) fn revert_inline_edit(session: &mut PreviewSession, inline: &InlineEditSession) -> bool {
    match &inline.kind {
        InlineEditKind::String { target, original } => session
            .edit_model(target, ModelEditOp::SetString(original.clone()))
            .unwrap_or(false),
        InlineEditKind::Color {
            target,
            original: (r, g, b, a),
        } => session
            .edit_model(
                target,
                ModelEditOp::SetScalar(ScalarInput::Color {
                    r: *r,
                    g: *g,
                    b: *b,
                    a: *a,
                }),
            )
            .unwrap_or(false),
        _ => false,
    }
}
