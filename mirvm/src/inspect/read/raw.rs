//! Fallback raw-`Val` decoder (used for stripped modules and 1-slot `ColorToken`/`Dimension`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::types::Fixed;
use mirui::ui::widgets::text_document::TextDocumentHandle;

use crate::format::ModuleView;
use crate::inspect::types::{
    DimensionKind, FloatWidth, InspectedNamedValue, InspectedValue, IntWidth,
};
use crate::reflect::ReflectVariantStyle;
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{DimKind, HandleKind, Val, ValTag};

/// Decode a single VM [`Val`] without `SectionKind::ModelTypes` reflection.
pub fn decode_raw_val(
    rt: &VmRuntime,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    v: Val,
) -> (String, InspectedValue, bool) {
    match v.tag_enum() {
        Some(ValTag::Unit) => (String::from("()"), InspectedValue::Unit, false),
        Some(ValTag::Bool) => (
            String::from("bool"),
            InspectedValue::Bool(v.data != 0),
            true,
        ),
        Some(ValTag::I32) => (
            String::from("i32"),
            InspectedValue::Signed {
                width: IntWidth::I32,
                value: i64::from(v.data as i32),
            },
            true,
        ),
        Some(ValTag::U32) => (
            String::from("u32"),
            InspectedValue::Unsigned {
                width: IntWidth::U32,
                value: u64::from(v.data),
            },
            true,
        ),
        Some(ValTag::F32) => {
            let f = f32::from_bits(v.data);
            (
                String::from("f32"),
                InspectedValue::Float {
                    width: FloatWidth::F32,
                    bits: f64::from(f).to_bits(),
                    formatted: format_f32(f),
                },
                true,
            )
        }
        Some(ValTag::Fixed) => {
            let raw_bits = v.data as i32;
            let fx = Fixed::from_bits(raw_bits);
            (
                String::from("Fixed"),
                InspectedValue::Fixed {
                    raw_bits,
                    formatted: format!("{fx}"),
                },
                true,
            )
        }
        Some(ValTag::Color) => {
            let [r, g, b, a] = v.data.to_le_bytes();
            (
                String::from("Color"),
                InspectedValue::Color { r, g, b, a },
                true,
            )
        }
        Some(ValTag::BuiltinColorToken | ValTag::CustomColorToken) => {
            let (val, editable) = decode_1slot_color_token(view, v);
            (String::from("ColorToken"), val, editable)
        }
        Some(ValTag::Dimension) => {
            let (val, editable) = decode_1slot_dimension(v);
            (String::from("Dimension"), val, editable)
        }
        Some(ValTag::ConstStr) => {
            let s = String::from(view.get_str(v.flags).unwrap_or(""));
            (String::from("str"), InspectedValue::StaticStr(s), false)
        }
        Some(ValTag::Handle) if v.aux == HandleKind::StringSlot as u8 => {
            let s = String::from(rt.read_string_slot(v.data).unwrap_or(""));
            (String::from("String"), InspectedValue::String(s), true)
        }
        Some(ValTag::Handle) if v.aux == HandleKind::Opaque as u8 => {
            if let Some(rc) = rt.native_value(module_id, v)
                && let Some(handle) = rc.downcast_ref::<TextDocumentHandle>()
            {
                return (
                    String::from("TextDocument"),
                    InspectedValue::TextDocument {
                        text: handle.read(|s| String::from(s)),
                        len: handle.len(),
                        capacity: handle.capacity(),
                    },
                    true,
                );
            }
            (
                String::from("Opaque"),
                InspectedValue::Opaque {
                    type_name: String::from("Opaque"),
                    summary: format!("Opaque @{}", v.data),
                },
                false,
            )
        }
        Some(ValTag::Handle) => (
            String::from("Handle"),
            InspectedValue::Opaque {
                type_name: String::from("Handle"),
                summary: format!("Handle({}) @{}", v.aux, v.data),
            },
            false,
        ),
        Some(ValTag::Enum) => (
            String::from("enum"),
            InspectedValue::Enum {
                type_name: String::from("enum"),
                disc: v.data,
                variant_name: format!("Variant({})", v.data),
                style: ReflectVariantStyle::Unit,
                variants: Vec::new(),
                fields: Vec::new(),
            },
            false,
        ),
        Some(ValTag::EnumPayload) => {
            let inner = v.enum_unwrap_payload().unwrap_or(Val::UNIT);
            let (inner_ty, inner_val, _) = decode_raw_val(rt, module_id, view, inner);
            (
                String::from("enum"),
                InspectedValue::Enum {
                    type_name: String::from("enum"),
                    disc: u32::from(v.flags),
                    variant_name: format!("Variant({})", v.flags),
                    style: ReflectVariantStyle::Tuple,
                    variants: Vec::new(),
                    fields: alloc::vec![InspectedNamedValue {
                        name: String::from("0"),
                        type_name: inner_ty,
                        editable: false,
                        value: inner_val,
                    }],
                },
                false,
            )
        }
        Some(ValTag::None) => (
            String::from("Option"),
            InspectedValue::Option {
                is_some: false,
                inner_type: String::from("_"),
                value: None,
            },
            false,
        ),
        Some(ValTag::Entity) => {
            let raw = (u64::from(v.flags) << 32) | u64::from(v.data);
            (
                String::from("Entity"),
                InspectedValue::Entity {
                    raw,
                    formatted: format!("Entity({}:{})", v.data, v.flags),
                },
                false,
            )
        }
        Some(ValTag::Vec) => {
            let len = rt
                .heap
                .shape(module_id, v)
                .map_or(0, |(l, _, _)| l as usize);
            (
                String::from("Vec"),
                InspectedValue::Opaque {
                    type_name: String::from("Vec"),
                    summary: format!("Vec(len={len})"),
                },
                false,
            )
        }
        _ => (
            String::from("Val"),
            InspectedValue::Opaque {
                type_name: String::from("Val"),
                summary: format!("0x{:x}", v.data),
            },
            false,
        ),
    }
}

pub(super) fn decode_1slot_color_token(view: &ModuleView<'_>, v: Val) -> (InspectedValue, bool) {
    if v.tag_enum() == Some(ValTag::CustomColorToken) {
        let name = view
            .get_str(v.flags)
            .map(|s| format!("Custom({s:?})"))
            .unwrap_or_else(|| String::from("Custom"));
        return (
            InspectedValue::ColorToken {
                disc: 14,
                name,
                custom_key: None,
            },
            false,
        );
    }
    let disc = u32::from(v.aux);
    let name = mirui_schema::color::ColorTokenId::from_u16(v.aux as u16)
        .and_then(mirui_schema::color::color_token_by_id)
        .unwrap_or("Primary");
    (
        InspectedValue::ColorToken {
            disc,
            name: String::from(name),
            custom_key: None,
        },
        true,
    )
}

pub(super) fn decode_1slot_dimension(v: Val) -> (InspectedValue, bool) {
    let raw_bits = v.data as i32;
    let (kind, formatted) = match v.aux {
        x if x == DimKind::Px as u8 => (
            DimensionKind::Px,
            format!("{}px", Fixed::from_bits(raw_bits)),
        ),
        x if x == DimKind::Percent as u8 => (
            DimensionKind::Percent,
            format!("{}%", Fixed::from_bits(raw_bits)),
        ),
        x if x == DimKind::Em as u8 => (
            DimensionKind::Em,
            format!("{}em", Fixed::from_bits(raw_bits)),
        ),
        x if x == DimKind::Content as u8 => (DimensionKind::Content, String::from("Content")),
        _ => (DimensionKind::Auto, String::from("Auto")),
    };
    (
        InspectedValue::Dimension {
            kind,
            raw_bits: if matches!(
                kind,
                DimensionKind::Px | DimensionKind::Percent | DimensionKind::Em
            ) {
                raw_bits
            } else {
                0
            },
            formatted,
        },
        true,
    )
}

pub(super) fn format_f32(v: f32) -> String {
    if v.is_finite() && v == (v as i64 as f32) && v.abs() < 1e9 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

pub(super) fn format_f64(v: f64) -> String {
    if v.is_finite() && v == (v as i64 as f64) && v.abs() < 1e12 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}
