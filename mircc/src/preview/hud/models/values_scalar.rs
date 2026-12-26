//! Scalar & read-only [`InspectedValue`] row builders (`bool`, `char`, integers,
//! floats, `Fixed`, `String`, `TextDocument`, `Color`, `ColorToken`, `Dimension`).

use mirui::types::Fixed;
use mirvm::inspect::{DimensionKind, InspectedValue, ModelEditOp, ModelEditTarget, ScalarInput};

use super::values_composite::ScalarRowCtx;
use super::{InlineEditKind, InlineEditSession, ModelRowItem, RowKindTag, RowTapOp};

pub(super) fn try_build_scalar_row(
    ctx: &ScalarRowCtx<'_>,
    target: &ModelEditTarget,
    val: &InspectedValue,
) -> Option<ModelRowItem> {
    if !ctx.editable {
        return None;
    }
    let row_key = ctx.row_key;
    let indent_px = ctx.indent_px;
    let label = ctx.label;
    let type_name = ctx.type_name;
    let has_remove = ctx.has_remove;
    let remove_op = ctx.remove_op;
    let is_editing = ctx.is_editing;
    let color_tokens = ctx.color_tokens;
    match val {
        InspectedValue::Bool(b) => Some(ModelRowItem {
            key: row_key.to_string(),
            indent_px,
            kind_tag: RowKindTag::Bool,
            name: label.to_string(),
            type_badge: type_name.to_string(),
            bool_on: *b,
            has_remove,
            remove_op: remove_op.clone(),
            primary_op: RowTapOp::Edit {
                target: target.clone(),
                op: ModelEditOp::SetScalar(ScalarInput::Bool(!*b)),
            },
            ..ModelRowItem::default()
        }),
        InspectedValue::Char(ch) => {
            let s = ch.to_string();
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Text,
                name: label.to_string(),
                type_badge: "char".to_string(),
                display: format!("'{s}'"),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} (char)"),
                    placeholder: "single char".to_string(),
                    initial_text: s,
                    kind: InlineEditKind::Char {
                        target: target.clone(),
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Signed { width, value } => {
            let (min, max) = width.signed_bounds().unwrap_or((i64::MIN, i64::MAX));
            let prev = value.saturating_sub(1).clamp(min, max);
            let next = value.saturating_add(1).clamp(min, max);
            let disp = format!("{value}");
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Numeric,
                name: label.to_string(),
                type_badge: width.type_name().to_string(),
                display: disp.clone(),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Signed(prev)),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Signed(next)),
                },
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} ({} {min}..{max})", width.type_name()),
                    placeholder: "integer...".to_string(),
                    initial_text: disp,
                    kind: InlineEditKind::Signed {
                        target: target.clone(),
                        type_name: width.type_name(),
                        min,
                        max,
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Unsigned { width, value } => {
            let (_, max) = width.unsigned_bounds().unwrap_or((0, u64::MAX));
            let prev = value.saturating_sub(1);
            let next = value.saturating_add(1).min(max);
            let disp = format!("{value}");
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Numeric,
                name: label.to_string(),
                type_badge: width.type_name().to_string(),
                display: disp.clone(),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Unsigned(prev)),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Unsigned(next)),
                },
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} ({} 0..{max})", width.type_name()),
                    placeholder: "unsigned...".to_string(),
                    initial_text: disp,
                    kind: InlineEditKind::Unsigned {
                        target: target.clone(),
                        type_name: width.type_name(),
                        max,
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Float {
            width,
            bits,
            formatted,
        } => {
            let cur = f64::from_bits(*bits);
            let prev = if cur.is_finite() { cur - 0.25 } else { 0.0 };
            let next = if cur.is_finite() { cur + 0.25 } else { 0.0 };
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Numeric,
                name: label.to_string(),
                type_badge: width.type_name().to_string(),
                display: formatted.clone(),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Float(prev)),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Float(next)),
                },
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} ({})", width.type_name()),
                    placeholder: "float...".to_string(),
                    initial_text: formatted.clone(),
                    kind: InlineEditKind::Float {
                        target: target.clone(),
                        is_fixed: false,
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Fixed {
            raw_bits,
            formatted,
        } => {
            let prev = raw_bits.saturating_sub(64);
            let next = raw_bits.saturating_add(64);
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Numeric,
                name: label.to_string(),
                type_badge: "Fixed".to_string(),
                display: formatted.clone(),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::FixedBits(prev)),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::FixedBits(next)),
                },
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} (Fixed)"),
                    placeholder: "fixed...".to_string(),
                    initial_text: formatted.clone(),
                    kind: InlineEditKind::Float {
                        target: target.clone(),
                        is_fixed: true,
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::String(s) => Some(ModelRowItem {
            key: row_key.to_string(),
            indent_px,
            kind_tag: RowKindTag::Text,
            name: label.to_string(),
            type_badge: "String".to_string(),
            display: format!("\"{}\"", truncate_preview(s, 18)),
            is_editing,
            has_remove,
            remove_op: remove_op.clone(),
            primary_op: RowTapOp::Inline(InlineEditSession {
                row_key: row_key.to_string(),
                title: format!("EDIT {label} (String)"),
                placeholder: "text...".to_string(),
                initial_text: s.clone(),
                kind: InlineEditKind::String {
                    target: target.clone(),
                    original: s.clone(),
                },
            }),
            ..ModelRowItem::default()
        }),
        InspectedValue::TextDocument {
            text,
            len,
            capacity,
        } => {
            let cap_label = capacity.map_or_else(|| "∞".to_string(), |c| c.to_string());
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Text,
                name: label.to_string(),
                type_badge: format!("Doc {len}/{cap_label}"),
                display: format!("\"{}\"", truncate_preview(text, 16)),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} (TextDocument {len}/{cap_label} B)"),
                    placeholder: "document text...".to_string(),
                    initial_text: text.clone(),
                    kind: InlineEditKind::String {
                        target: target.clone(),
                        original: text.clone(),
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Color { r, g, b, a } => {
            let hex = format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Color,
                name: label.to_string(),
                type_badge: "Color".to_string(),
                display: hex.clone(),
                swatch_r: *r,
                swatch_g: *g,
                swatch_b: *b,
                swatch_a: *a,
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                primary_op: RowTapOp::Inline(InlineEditSession {
                    row_key: row_key.to_string(),
                    title: format!("EDIT {label} (Color #RRGGBBAA)"),
                    placeholder: "#rrggbbaa".to_string(),
                    initial_text: hex,
                    kind: InlineEditKind::Color {
                        target: target.clone(),
                        original: (*r, *g, *b, *a),
                    },
                }),
                ..ModelRowItem::default()
            })
        }
        InspectedValue::ColorToken {
            disc,
            name,
            custom_key,
        } if custom_key.is_none() && !color_tokens.is_empty() => {
            let total = color_tokens.len() as u32;
            let prev = (*disc + total - 1) % total;
            let next = (*disc + 1) % total;
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Cycle,
                name: label.to_string(),
                type_badge: "Token".to_string(),
                display: name.clone(),
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::ColorToken(prev)),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::ColorToken(next)),
                },
                primary_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::ColorToken(next)),
                },
                ..ModelRowItem::default()
            })
        }
        InspectedValue::Dimension {
            kind,
            raw_bits,
            formatted,
        } => {
            const KINDS: [DimensionKind; 5] = [
                DimensionKind::Px,
                DimensionKind::Percent,
                DimensionKind::Auto,
                DimensionKind::Content,
                DimensionKind::Em,
            ];
            let pos = KINDS.iter().position(|k| k == kind).unwrap_or(0);
            let prev_k = KINDS[(pos + 4) % 5];
            let next_k = KINDS[(pos + 1) % 5];
            let nz_bits = if *raw_bits == 0 {
                Fixed::from_int(16).to_bits()
            } else {
                *raw_bits
            };
            let bits_for = |k: DimensionKind| match k {
                DimensionKind::Auto | DimensionKind::Content => 0,
                DimensionKind::Px | DimensionKind::Percent | DimensionKind::Em => nz_bits,
            };
            let primary_op = match kind {
                DimensionKind::Px | DimensionKind::Percent | DimensionKind::Em => {
                    let num_str = format!("{:.2}", Fixed::from_bits(*raw_bits).to_f32());
                    RowTapOp::Inline(InlineEditSession {
                        row_key: row_key.to_string(),
                        title: format!("EDIT {label} (Dimension {})", kind.as_str()),
                        placeholder: "value...".to_string(),
                        initial_text: num_str,
                        kind: InlineEditKind::DimensionNum {
                            target: target.clone(),
                            kind: *kind,
                        },
                    })
                }
                DimensionKind::Auto | DimensionKind::Content => RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Dimension {
                        kind: next_k,
                        raw_bits: bits_for(next_k),
                    }),
                },
            };
            Some(ModelRowItem {
                key: row_key.to_string(),
                indent_px,
                kind_tag: RowKindTag::Cycle,
                name: label.to_string(),
                type_badge: "Dim".to_string(),
                display: formatted.clone(),
                is_editing,
                has_remove,
                remove_op: remove_op.clone(),
                dec_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Dimension {
                        kind: prev_k,
                        raw_bits: bits_for(prev_k),
                    }),
                },
                inc_op: RowTapOp::Edit {
                    target: target.clone(),
                    op: ModelEditOp::SetScalar(ScalarInput::Dimension {
                        kind: next_k,
                        raw_bits: bits_for(next_k),
                    }),
                },
                primary_op,
                ..ModelRowItem::default()
            })
        }
        _ => None,
    }
}

pub(super) fn truncate_preview(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push_str("..");
            break;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub(super) fn format_readonly(v: &InspectedValue) -> (String, u8, u8, u8, u8, bool) {
    match v {
        InspectedValue::Unit => ("()".to_string(), 0, 0, 0, 255, false),
        InspectedValue::Bool(b) => (format!("{b}"), 0, 0, 0, 255, false),
        InspectedValue::Char(c) => (format!("'{c}'"), 0, 0, 0, 255, false),
        InspectedValue::Signed { value, .. } => (format!("{value}"), 0, 0, 0, 255, false),
        InspectedValue::Unsigned { value, .. } => (format!("{value}"), 0, 0, 0, 255, false),
        InspectedValue::Float { formatted, .. } | InspectedValue::Fixed { formatted, .. } => {
            (formatted.clone(), 0, 0, 0, 255, false)
        }
        InspectedValue::Color { r, g, b, a } => (
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
            *r,
            *g,
            *b,
            *a,
            true,
        ),
        InspectedValue::ColorToken { name, .. } => (name.clone(), 0, 0, 0, 255, false),
        InspectedValue::Dimension { formatted, .. } | InspectedValue::Entity { formatted, .. } => {
            (formatted.clone(), 0, 0, 0, 255, false)
        }
        InspectedValue::String(s) | InspectedValue::StaticStr(s) => (
            format!("\"{}\"", truncate_preview(s, 18)),
            0,
            0,
            0,
            255,
            false,
        ),
        InspectedValue::TextDocument { text, .. } => (
            format!("\"{}\"", truncate_preview(text, 16)),
            0,
            0,
            0,
            255,
            false,
        ),
        InspectedValue::Opaque {
            type_name, summary, ..
        } => {
            let s = if summary.is_empty() {
                type_name.clone()
            } else {
                truncate_preview(summary, 20)
            };
            (s, 0, 0, 0, 255, false)
        }
        _ => ("..".to_string(), 0, 0, 0, 255, false),
    }
}
