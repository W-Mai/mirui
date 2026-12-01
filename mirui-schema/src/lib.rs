//! Shared `#![no_std]` schema tables for `mirui`, `mirui-macros`, `mirui-ir`, `mirc`, and `mirvm`.
//!
//! Defines stable numeric identifiers, bitmasks, descriptors, and deterministic ABI
//! fingerprints for built-in widgets, styles, reactive/responsive properties, events,
//! easing curves, colour tokens, binding roles, and external extensions.

#![no_std]

pub mod binding;
pub mod color;
pub mod ease;
pub mod event;
pub mod extension;
pub mod prop;
pub mod style;
pub mod widget;

/// Major schema wire version embedded in compiled bytecode module headers.
pub const SCHEMA_ABI_VERSION: u16 = 1;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const fn fnv_u8(mut hash: u64, byte: u8) -> u64 {
    hash ^= byte as u64;
    hash.wrapping_mul(FNV_PRIME)
}

const fn fnv_u16(hash: u64, value: u16) -> u64 {
    let bytes = value.to_le_bytes();
    let hash = fnv_u8(hash, bytes[0]);
    fnv_u8(hash, bytes[1])
}

const fn fnv_str(mut hash: u64, value: &str) -> u64 {
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash = fnv_u8(hash, bytes[i]);
        i += 1;
    }
    fnv_u8(hash, 0xff)
}

/// Deterministic 64-bit ABI fingerprint computed over all built-in schema tables.
///
/// Any change to built-in numeric IDs, widget descriptors, style fields, property
/// descriptors, event IDs, easing curves, or colour tokens changes this fingerprint,
/// allowing `mirvm` to reject mismatched bytecode modules before execution.
pub const fn schema_abi_fingerprint() -> u64 {
    let mut hash = fnv_u16(FNV_OFFSET_BASIS, SCHEMA_ABI_VERSION);

    let mut i = 0;
    while i < style::STYLE_FIELDS.len() {
        let field = &style::STYLE_FIELDS[i];
        hash = fnv_u8(hash, field.id as u8);
        hash = fnv_str(hash, field.key);
        hash = fnv_u8(hash, field.target as u8);
        hash = fnv_u8(hash, field.convert as u8);
        hash = fnv_u8(hash, field.change as u8);
        i += 1;
    }

    let mut i = 0;
    while i < widget::BUILTIN_WIDGETS.len() {
        let desc = &widget::BUILTIN_WIDGETS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u8(hash, desc.kind as u8);
        hash = fnv_u8(hash, desc.default_direction as u8);
        hash = fnv_u8(hash, desc.greedy_viewport as u8);
        hash = fnv_u8(hash, desc.clips_children as u8);
        i += 1;
    }

    let mut i = 0;
    while i < prop::BUILTIN_PROPS.len() {
        let desc = &prop::BUILTIN_PROPS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.rust_name);
        hash = fnv_str(hash, desc.attr_name);
        hash = fnv_u8(hash, desc.value_kind as u8);
        hash = fnv_u8(hash, desc.supports_reactive as u8);
        hash = fnv_u8(hash, desc.supports_responsive as u8);
        i += 1;
    }

    let mut i = 0;
    while i < event::BUILTIN_EVENTS.len() {
        let desc = &event::BUILTIN_EVENTS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u8(hash, desc.route as u8);
        i += 1;
    }

    let mut i = 0;
    while i < ease::BUILTIN_EASES.len() {
        let (id, name) = ease::BUILTIN_EASES[i];
        hash = fnv_u8(hash, id as u8);
        hash = fnv_str(hash, name);
        i += 1;
    }

    let mut i = 0;
    while i < color::BUILTIN_COLOR_TOKENS.len() {
        let (id, name) = color::BUILTIN_COLOR_TOKENS[i];
        hash = fnv_u8(hash, id as u8);
        hash = fnv_str(hash, name);
        i += 1;
    }

    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_nonzero_and_deterministic() {
        let first = schema_abi_fingerprint();
        let second = schema_abi_fingerprint();
        assert_ne!(first, 0);
        assert_eq!(first, second);
    }

    #[test]
    fn style_field_ids_fit_in_mask_and_are_unique() {
        let mut seen = style::StyleFieldMask::EMPTY;
        for field in style::STYLE_FIELDS {
            assert!((field.id as u8) < 64);
            let bit = field.id.bit();
            assert!(
                !seen.intersects(bit),
                "duplicate StyleFieldId for {}",
                field.key
            );
            seen = seen.union(bit);
        }
        assert_eq!(style::STYLE_FIELDS.len(), style::StyleFieldId::COUNT);
    }

    #[test]
    fn widget_prop_event_tables_have_unique_ids() {
        for (idx, widget) in widget::BUILTIN_WIDGETS.iter().enumerate() {
            assert_eq!(widget::widget_by_name(widget.name).unwrap().id, widget.id);
            assert_eq!(widget::widget_by_id(widget.id).unwrap().name, widget.name);
            for other in &widget::BUILTIN_WIDGETS[idx + 1..] {
                assert_ne!(widget.id, other.id);
                assert_ne!(widget.name, other.name);
            }
        }
        for (idx, prop) in prop::BUILTIN_PROPS.iter().enumerate() {
            assert_eq!(prop::prop_by_id(prop.id).unwrap().rust_name, prop.rust_name);
            for other in &prop::BUILTIN_PROPS[idx + 1..] {
                assert_ne!(prop.id, other.id);
                assert_ne!(prop.rust_name, other.rust_name);
            }
        }
        for (idx, event) in event::BUILTIN_EVENTS.iter().enumerate() {
            assert_eq!(event::event_by_id(event.id).unwrap().name, event.name);
            for other in &event::BUILTIN_EVENTS[idx + 1..] {
                assert_ne!(event.id, other.id);
                assert_ne!(event.name, other.name);
            }
        }
    }
}
