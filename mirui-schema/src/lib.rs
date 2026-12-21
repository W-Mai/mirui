//! Shared `#![no_std]` schema tables for `mirui`, `mirui-macros`, `miril`, `mircc`, and `mirvm`.
//!
//! Defines stable numeric identifiers, bitmasks, descriptors, and deterministic ABI
//! fingerprints for built-in widgets, styles, reactive/responsive properties, events,
//! easing curves, colour tokens, binding roles, and native API descriptions.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod anim;
pub mod api;
pub mod binding;
pub mod color;
pub mod ease;
pub mod ecs;
pub mod enchant;
pub mod event;
pub mod font;
pub mod icon;
pub mod input;
pub mod key;
pub mod layout;
pub mod prop;
pub mod render;
pub mod state;
pub mod style;
pub mod system;
pub mod text;
pub mod widget;
mod wire;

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
/// descriptors, event IDs, easing curves, colour tokens, wire enums, icon names, property
/// string forms, or ECS descriptors changes this fingerprint,
/// allowing `mirvm` to reject mismatched bytecode modules before execution.
pub const fn schema_abi_fingerprint() -> u64 {
    let mut hash = fnv_u16(FNV_OFFSET_BASIS, SCHEMA_ABI_VERSION);

    hash = fnv_str(hash, "STYLE_FIELDS");
    hash = fnv_u16(hash, style::STYLE_FIELDS.len() as u16);
    let mut i = 0;
    while i < style::STYLE_FIELDS.len() {
        let field = &style::STYLE_FIELDS[i];
        hash = fnv_u8(hash, field.id as u8);
        hash = fnv_str(hash, field.key);
        hash = fnv_u16(hash, field.aliases.len() as u16);
        let mut a = 0;
        while a < field.aliases.len() {
            hash = fnv_str(hash, field.aliases[a]);
            a += 1;
        }
        hash = fnv_u8(hash, field.target as u8);
        hash = fnv_str(hash, field.ty);
        hash = fnv_u8(hash, field.convert as u8);
        hash = match field.binding {
            style::StyleBinding::None => fnv_u8(hash, 0),
            style::StyleBinding::Reactive(name) => fnv_str(fnv_u8(hash, 1), name),
            style::StyleBinding::Responsive(name) => fnv_str(fnv_u8(hash, 2), name),
            style::StyleBinding::Both(name) => fnv_str(fnv_u8(hash, 3), name),
        };
        hash = fnv_u8(hash, field.change as u8);
        i += 1;
    }

    hash = fnv_str(hash, "PRESENCE");
    hash = fnv_u8(hash, anim::PresencePhase::Enter as u8);
    hash = fnv_u8(hash, anim::PresencePhase::Exit as u8);
    hash = fnv_u8(hash, anim::PresenceSpec::TX);
    hash = fnv_u8(hash, anim::PresenceSpec::TY);
    hash = fnv_u8(hash, anim::PresenceSpec::SX);
    hash = fnv_u8(hash, anim::PresenceSpec::SY);
    hash = fnv_u8(hash, anim::PresenceSpec::ROTATE);
    hash = fnv_u8(hash, anim::PresenceSpec::OPACITY);
    hash = fnv_u8(hash, anim::PresenceSpec::ALL_MASK);
    hash = fnv_u8(hash, anim::PresenceSpec::IS_EXIT);
    hash = fnv_u8(hash, anim::PresenceSpec::IS_UI_LAYER);

    hash = fnv_str(hash, "ANIM_SLOTS");
    hash = fnv_u8(hash, anim::AnimTransitionSpec::SPRING);
    hash = fnv_u16(hash, anim::ANIM_SLOTS.len() as u16);
    let mut i = 0;
    while i < anim::ANIM_SLOTS.len() {
        let (slot, key, aliases) = anim::ANIM_SLOTS[i];
        hash = fnv_u8(hash, slot as u8);
        hash = fnv_str(hash, key);
        hash = fnv_u16(hash, aliases.len() as u16);
        let mut a = 0;
        while a < aliases.len() {
            hash = fnv_str(hash, aliases[a]);
            a += 1;
        }
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_WIDGETS");
    hash = fnv_u16(hash, widget::BUILTIN_WIDGETS.len() as u16);
    let mut i = 0;
    while i < widget::BUILTIN_WIDGETS.len() {
        let desc = &widget::BUILTIN_WIDGETS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u8(hash, desc.kind as u8);
        hash = fnv_u8(hash, desc.default_style as u8);
        hash = match desc.primary_attr {
            Some(attr) => fnv_str(fnv_u8(hash, 1), attr),
            None => fnv_u8(hash, 0),
        };
        hash = fnv_u16(hash, desc.component_style_fields.len() as u16);
        let mut f = 0;
        while f < desc.component_style_fields.len() {
            hash = fnv_str(hash, desc.component_style_fields[f]);
            f += 1;
        }
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_PROPS");
    hash = fnv_u16(hash, prop::BUILTIN_PROPS.len() as u16);
    let mut i = 0;
    while i < prop::BUILTIN_PROPS.len() {
        let desc = &prop::BUILTIN_PROPS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.rust_name);
        hash = fnv_str(hash, desc.attr_name);
        hash = fnv_u16(hash, desc.widgets.len() as u16);
        let mut w = 0;
        while w < desc.widgets.len() {
            hash = fnv_str(hash, desc.widgets[w]);
            w += 1;
        }
        hash = fnv_u8(hash, desc.value_kind as u8);
        hash = fnv_u8(hash, desc.effect_role as u8);
        hash = fnv_u8(hash, desc.marker as u8);
        hash = fnv_u8(hash, desc.supports_reactive as u8);
        hash = fnv_u8(hash, desc.supports_responsive as u8);
        i += 1;
    }

    hash = hash_enchants(hash, enchant::BUILTIN_ENCHANTS);

    hash = fnv_str(hash, "BUILTIN_EVENTS");
    hash = fnv_u16(hash, event::BUILTIN_EVENTS.len() as u16);
    let mut i = 0;
    while i < event::BUILTIN_EVENTS.len() {
        let desc = &event::BUILTIN_EVENTS[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u8(hash, desc.route as u8);
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_EASES");
    hash = fnv_u16(hash, ease::BUILTIN_EASES.len() as u16);
    let mut i = 0;
    while i < ease::BUILTIN_EASES.len() {
        let (id, name) = ease::BUILTIN_EASES[i];
        hash = fnv_u8(hash, id as u8);
        hash = fnv_str(hash, name);
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_COLOR_TOKENS");
    hash = fnv_u16(hash, color::BUILTIN_COLOR_TOKENS.len() as u16);
    let mut i = 0;
    while i < color::BUILTIN_COLOR_TOKENS.len() {
        let (id, name) = color::BUILTIN_COLOR_TOKENS[i];
        hash = fnv_u8(hash, id as u8);
        hash = fnv_str(hash, name);
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_BINDING_ROLES");
    hash = fnv_u16(hash, binding::BUILTIN_BINDING_ROLES.len() as u16);
    let mut i = 0;
    while i < binding::BUILTIN_BINDING_ROLES.len() {
        let (role, name) = binding::BUILTIN_BINDING_ROLES[i];
        hash = fnv_u8(hash, role as u8);
        hash = fnv_str(hash, name);
        i += 1;
    }

    hash = hash_wire_enums(hash);

    hash_ecs(hash, ecs::BUILTIN_ECS_COMPS, ecs::BUILTIN_ECS_RESOURCES)
}

const fn hash_names(mut hash: u64, label: &str, names: &[&str]) -> u64 {
    hash = fnv_str(hash, label);
    hash = fnv_u16(hash, names.len() as u16);
    let mut i = 0;
    while i < names.len() {
        hash = fnv_str(hash, names[i]);
        i += 1;
    }
    hash
}

/// Enums whose discriminants or string spellings appear in compiled modules.
const fn hash_wire_enums(mut hash: u64) -> u64 {
    macro_rules! names {
        ($($ty:path),+ $(,)?) => {
            $(hash = hash_names(hash, stringify!($ty), <$ty>::NAMES);)+
        };
    }
    macro_rules! tokens {
        ($($ty:path),+ $(,)?) => {
            $(
                hash = hash_names(hash, stringify!($ty), <$ty>::NAMES);
                hash = hash_names(hash, "TOKENS", <$ty>::TOKENS);
            )+
        };
    }
    names!(
        anim::PlayMode,
        input::PointerFocus,
        input::TouchAction,
        input::ScrollAxis,
        key::PhysicalKey,
        layout::FlexDirection,
        layout::FlexWrap,
        layout::JustifyContent,
        layout::AlignItems,
        layout::Position,
        state::UserState,
        state::InteractionState,
        state::MotionPolicy,
        state::ScrollEndReason,
        state::PressCancelReason,
        system::SystemSlot,
    );
    tokens!(
        font::BuiltinFontToken,
        render::CompositeMode,
        text::ParagraphBase,
        text::ParagraphKey,
        text::TextWrap,
        text::TextAlign,
        text::TextVerticalAlign,
        text::TextOverflow,
        text::TextDirection,
        text::PageTransitionKind,
        text::PageDirection,
    );
    let mut i = 0;
    hash = fnv_str(hash, "ICONS");
    hash = fnv_u16(hash, icon::IconId::ALL.len() as u16);
    while i < icon::IconId::ALL.len() {
        let id = icon::IconId::ALL[i];
        hash = fnv_str(hash, id.const_name());
        hash = fnv_str(hash, id.short_name());
        i += 1;
    }
    hash
}

const fn hash_ecs(
    mut hash: u64,
    components: &[ecs::BuiltinCompDesc],
    resources: &[(ecs::BuiltinResId, &str)],
) -> u64 {
    hash = fnv_str(hash, "BUILTIN_ECS_COMPS");
    hash = fnv_u16(hash, ecs::BUILTIN_COMP_BIT);
    hash = fnv_u8(hash, ecs::MAX_QUERY_CURSORS);
    hash = fnv_u16(hash, ecs::MAX_QUERY_FILTERS as u16);
    hash = fnv_u16(hash, components.len() as u16);
    let mut i = 0;
    while i < components.len() {
        let desc = &components[i];
        hash = fnv_u16(hash, desc.id as u16);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u16(hash, desc.fields.len() as u16);
        let mut f = 0;
        while f < desc.fields.len() {
            let field = &desc.fields[f];
            hash = fnv_str(hash, field.name);
            hash = fnv_u8(hash, field.kind as u8);
            hash = fnv_u8(hash, field.writable as u8);
            f += 1;
        }
        i += 1;
    }

    hash = fnv_str(hash, "BUILTIN_ECS_RESOURCES");
    hash = fnv_u16(hash, resources.len() as u16);
    let mut i = 0;
    while i < resources.len() {
        let (id, name) = resources[i];
        hash = fnv_u16(hash, id as u16);
        hash = fnv_str(hash, name);
        i += 1;
    }
    hash
}

const fn hash_enchants(mut hash: u64, enchants: &[enchant::EnchantDesc]) -> u64 {
    hash = fnv_str(hash, "BUILTIN_ENCHANTS");
    hash = fnv_u16(hash, enchants.len() as u16);
    let mut i = 0;
    while i < enchants.len() {
        let desc = &enchants[i];
        hash = fnv_u16(hash, desc.id);
        hash = fnv_str(hash, desc.name);
        hash = fnv_u8(hash, desc.supports_id_ref as u8);
        hash = fnv_u8(hash, desc.run_before_props as u8);
        hash = fnv_u16(hash, desc.args.len() as u16);
        let mut a = 0;
        while a < desc.args.len() {
            let arg = &desc.args[a];
            hash = fnv_str(hash, arg.name);
            hash = fnv_u8(hash, arg.kind as u8);
            hash = fnv_u8(hash, arg.optional as u8);
            a += 1;
        }
        i += 1;
    }

    hash
}

#[cfg(test)]
#[path = "../tests/unit/lib_tests.rs"]
mod tests;
