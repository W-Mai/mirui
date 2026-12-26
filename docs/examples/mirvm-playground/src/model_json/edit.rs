//! Path-addressed edit command parser and `MirvmAppExt::edit_model` dispatcher.

use mirui::app::{App, RendererFactory};
use mirui::surface::Surface;
use mirui::types::Fixed;
use mirvm::inspect::{
    DimensionKind, FieldPathSeg, ModelEditOp, ModelEditTarget, ScalarInput,
    builtin_color_token_decl_names, parse_hex_color,
};
use mirvm::{MirvmAppExt, ModelSlotId, ModuleId};

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    let s = hex.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = core::str::from_utf8(&bytes[i..i + 2]).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
        i += 2;
    }
    Some(out)
}

fn parse_path_segments(spec: &str) -> Option<Vec<FieldPathSeg>> {
    if spec.is_empty() {
        return Some(Vec::new());
    }
    let mut segs = Vec::new();
    for part in spec.split('/') {
        let seg = if part == "opt" {
            FieldPathSeg::OptionPayload
        } else if part == "res" {
            FieldPathSeg::ResultPayload
        } else if let Some(rest) = part.strip_prefix("f:") {
            FieldPathSeg::Field(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("off:") {
            FieldPathSeg::SlotOffset(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("s:") {
            FieldPathSeg::StructField(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("t:") {
            FieldPathSeg::TupleIndex(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("a:") {
            FieldPathSeg::ArrayIndex(rest.parse::<u32>().ok()?)
        } else if let Some(rest) = part.strip_prefix("v:") {
            FieldPathSeg::VecIndex(rest.parse::<u32>().ok()?)
        } else {
            let rest = part.strip_prefix("var:")?;
            FieldPathSeg::VariantField(rest.parse::<u16>().ok()?)
        };
        segs.push(seg);
    }
    Some(segs)
}

fn parse_dimension_input(raw: &str) -> Option<ScalarInput> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") {
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Auto,
            raw_bits: 0,
        });
    }
    if s.eq_ignore_ascii_case("content") {
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Content,
            raw_bits: 0,
        });
    }
    if let Some((kind_part, val_part)) = s.split_once(':') {
        let f = val_part
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())?;
        let raw_bits = Fixed::from_f32(f).to_bits();
        let kind = if kind_part.trim().eq_ignore_ascii_case("px") {
            DimensionKind::Px
        } else if kind_part.trim().eq_ignore_ascii_case("percent") || kind_part.trim() == "%" {
            DimensionKind::Percent
        } else if kind_part.trim().eq_ignore_ascii_case("em") {
            DimensionKind::Em
        } else {
            return None;
        };
        return Some(ScalarInput::Dimension { kind, raw_bits });
    }
    if let Some(num) = s.strip_suffix('%') {
        let f = num.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Percent,
            raw_bits: Fixed::from_f32(f).to_bits(),
        });
    }
    if let Some(num) = s.strip_suffix("em").or_else(|| s.strip_suffix("EM")) {
        let f = num.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Em,
            raw_bits: Fixed::from_f32(f).to_bits(),
        });
    }
    let num = s.strip_suffix("px").unwrap_or(s).trim();
    let f = num.parse::<f32>().ok().filter(|v| v.is_finite())?;
    Some(ScalarInput::Dimension {
        kind: DimensionKind::Px,
        raw_bits: Fixed::from_f32(f).to_bits(),
    })
}

/// Parse a compact `(path_spec, op_kind, raw_value)` edit request from WASM / tests
/// and apply it through `MirvmAppExt::edit_model`.
pub(crate) fn parse_and_apply_edit<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    module_id: ModuleId,
    slot: u32,
    generation: i64,
    path_spec: &str,
    op_kind: &str,
    raw_value: &str,
) -> bool {
    let slot_id = ModelSlotId(slot);
    let gen_opt = u32::try_from(generation).ok();

    if let Some(child_rest) = path_spec.strip_prefix("c:") {
        let Some(child_idx) = child_rest.parse::<u16>().ok() else {
            return false;
        };
        let target = ModelEditTarget::slot_only(slot_id, gen_opt);
        let op = match op_kind {
            "col_push" => ModelEditOp::CollectionPushDefault {
                child_idx,
                key: None,
            },
            "col_push_key" => ModelEditOp::CollectionPushDefault {
                child_idx,
                key: Some(String::from(raw_value)),
            },
            "col_remove_idx" => {
                let Some(index) = raw_value.trim().parse::<u32>().ok() else {
                    return false;
                };
                ModelEditOp::CollectionRemoveIndex { child_idx, index }
            }
            "col_remove_key" => {
                let Some(raw_key) = decode_hex_bytes(raw_value) else {
                    return false;
                };
                ModelEditOp::CollectionRemoveKey { child_idx, raw_key }
            }
            "col_clear" => ModelEditOp::CollectionClear { child_idx },
            _ => return false,
        };
        return app.edit_model(module_id, &target, op).unwrap_or(false);
    }

    let Some(path) = parse_path_segments(path_spec) else {
        return false;
    };
    let target = ModelEditTarget {
        slot: slot_id,
        generation: gen_opt,
        path,
    };
    let trimmed = raw_value.trim();
    let op = match op_kind {
        "bool" => ModelEditOp::SetScalar(ScalarInput::Bool(trimmed == "true" || trimmed == "1")),
        "char" => {
            let Some(ch) = raw_value.chars().next() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Char(ch))
        }
        "signed" => {
            let Some(v) = trimmed.parse::<i64>().ok() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Signed(v))
        }
        "unsigned" => {
            let Some(v) = trimmed.parse::<u64>().ok() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Unsigned(v))
        }
        "float" => {
            let Some(f) = trimmed.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Float(f))
        }
        "fixed" => {
            let Some(f) = trimmed.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::FixedFloat(f))
        }
        "color" => {
            let Some((r, g, b, a)) = parse_hex_color(trimmed) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Color { r, g, b, a })
        }
        "color_token" => {
            let disc = trimmed.parse::<u32>().ok().or_else(|| {
                builtin_color_token_decl_names()
                    .find(|(_, name)| name.eq_ignore_ascii_case(trimmed))
                    .map(|(d, _)| d)
            });
            let Some(disc) = disc else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::ColorToken(disc))
        }
        "dimension" => {
            let Some(input) = parse_dimension_input(trimmed) else {
                return false;
            };
            ModelEditOp::SetScalar(input)
        }
        "string" => ModelEditOp::SetString(String::from(raw_value)),
        "option_some" => ModelEditOp::SetOptionSome(trimmed == "true" || trimmed == "1"),
        "result_ok" => ModelEditOp::SetResultOk(trimmed == "true" || trimmed == "1"),
        "enum_variant" => {
            let Some(disc) = trimmed
                .strip_prefix('#')
                .unwrap_or(trimmed)
                .parse::<u32>()
                .ok()
            else {
                return false;
            };
            ModelEditOp::SetEnumVariant { disc }
        }
        "vec_push" => ModelEditOp::VecPushDefault,
        "vec_remove" => {
            let Some(index) = trimmed.parse::<u32>().ok() else {
                return false;
            };
            ModelEditOp::VecRemove { index }
        }
        "vec_clear" => ModelEditOp::VecClear,
        _ => return false,
    };
    app.edit_model(module_id, &target, op).unwrap_or(false)
}
