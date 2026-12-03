//! Built-in component attachment descriptors.

use crate::prop::PropValueKind;

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnchantId {
    IgnoreHitTest = 0,
    HitTarget = 1,
    RespectSafeArea = 2,
    Focusable = 3,
    PointerFocus = 4,
    UserState = 5,
    TouchAction = 6,
    OffscreenRender = 7,
    TransformOrigin = 8,
    Text = 9,
    Placeholder = 10,
    DropShadow = 11,
    BackgroundBlur = 12,
    FollowBounds = 13,
    MirrorOf = 14,
    TemporalMix = 15,
    LayoutContainer = 16,
    DropGlow = 17,
    InteractionFeedback = 18,
    Hidden = 19,
    InputBlocked = 20,
    TabContent = 21,
    ScrollConfig = 22,
    ScrollOffset = 23,
    WidgetTransform = 24,
    WidgetTransform3D = 25,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnchantArgDesc {
    pub name: &'static str,
    pub kind: PropValueKind,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnchantDesc {
    pub id: u16,
    pub name: &'static str,
    pub args: &'static [EnchantArgDesc],
    pub supports_id_ref: bool,
    pub run_before_props: bool,
}

macro_rules! enchant {
    ($name:ident, $id_ref:literal, $early:literal, $args:expr) => {
        EnchantDesc {
            id: EnchantId::$name as u16,
            name: stringify!($name),
            args: $args,
            supports_id_ref: $id_ref,
            run_before_props: $early,
        }
    };
}

const fn arg(name: &'static str, kind: PropValueKind) -> EnchantArgDesc {
    EnchantArgDesc {
        name,
        kind,
        optional: false,
    }
}

const fn optional(name: &'static str, kind: PropValueKind) -> EnchantArgDesc {
    EnchantArgDesc {
        name,
        kind,
        optional: true,
    }
}

use PropValueKind::*;

pub const BUILTIN_ENCHANTS: &[EnchantDesc] = &[
    enchant!(IgnoreHitTest, false, false, &[]),
    enchant!(HitTarget, false, false, &[]),
    enchant!(RespectSafeArea, false, false, &[]),
    enchant!(Focusable, false, false, &[]),
    enchant!(PointerFocus, false, false, &[arg("mode", Enum)]),
    enchant!(UserState, false, false, &[arg("state", Enum)]),
    enchant!(TouchAction, false, false, &[arg("action", Enum)]),
    enchant!(
        OffscreenRender,
        false,
        true,
        &[arg("scale", Fixed), arg("opacity", U8)]
    ),
    enchant!(
        TransformOrigin,
        false,
        false,
        &[arg("x", Fixed), arg("y", Fixed)]
    ),
    enchant!(
        Text,
        false,
        false,
        &[arg("text", Str), arg("is_label", Bool)]
    ),
    enchant!(Placeholder, false, false, &[arg("text", Str)]),
    enchant!(
        DropShadow,
        true,
        false,
        &[
            arg("source", Entity),
            arg("blur_radius", Fixed),
            arg("offset_x", Fixed),
            arg("offset_y", Fixed),
            arg("color", ThemedColor),
            arg("opacity", U8)
        ]
    ),
    enchant!(
        BackgroundBlur,
        false,
        false,
        &[arg("radius", Fixed), arg("spread", Fixed)]
    ),
    enchant!(
        FollowBounds,
        true,
        false,
        &[
            arg("target", Entity),
            arg("content", Bool),
            arg("outset", Fixed),
            arg("offset_x", Fixed),
            arg("offset_y", Fixed),
            optional("transition", Transition)
        ]
    ),
    enchant!(
        MirrorOf,
        true,
        false,
        &[arg("source", Entity), arg("fade", U8)]
    ),
    enchant!(
        TemporalMix,
        true,
        false,
        &[arg("source", Entity), arg("mix", U8)]
    ),
    enchant!(LayoutContainer, false, false, &[]),
    enchant!(
        DropGlow,
        true,
        false,
        &[
            arg("source", Entity),
            arg("blur_radius", Fixed),
            arg("color", ThemedColor),
            arg("opacity", U8)
        ]
    ),
    enchant!(InteractionFeedback, false, false, &[]),
    enchant!(Hidden, false, false, &[]),
    enchant!(InputBlocked, false, false, &[]),
    enchant!(
        TabContent,
        true,
        false,
        &[arg("tab_bar", Entity), arg("index", U8)]
    ),
    enchant!(
        ScrollConfig,
        false,
        false,
        &[
            arg("direction", Enum),
            arg("elastic", Bool),
            arg("content_height", Fixed),
            arg("content_width", Fixed),
            optional("transition", Transition)
        ]
    ),
    enchant!(
        ScrollOffset,
        false,
        false,
        &[arg("x", Fixed), arg("y", Fixed)]
    ),
    enchant!(
        WidgetTransform,
        false,
        false,
        &[arg("transform", Transform)]
    ),
    enchant!(
        WidgetTransform3D,
        false,
        false,
        &[arg("transform_3d", Transform3D)]
    ),
];

pub const fn enchant_by_id(id: u16) -> Option<&'static EnchantDesc> {
    if (id as usize) < BUILTIN_ENCHANTS.len() {
        Some(&BUILTIN_ENCHANTS[id as usize])
    } else {
        None
    }
}

pub fn enchant_by_name(name: &str) -> Option<&'static EnchantDesc> {
    BUILTIN_ENCHANTS.iter().find(|desc| desc.name == name)
}

const _: () = {
    let mut i = 0;
    while i < BUILTIN_ENCHANTS.len() {
        let desc = &BUILTIN_ENCHANTS[i];
        assert!(desc.id as usize == i);
        assert!(desc.args.len() <= 6);
        assert!(!(desc.supports_id_ref && desc.run_before_props));
        i += 1;
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enchant_names_and_ids_are_unique() {
        for (i, desc) in BUILTIN_ENCHANTS.iter().enumerate() {
            assert_eq!(enchant_by_id(i as u16), Some(desc));
            assert_eq!(enchant_by_name(desc.name), Some(desc));
            assert!(
                BUILTIN_ENCHANTS[i + 1..]
                    .iter()
                    .all(|other| other.name != desc.name)
            );
        }
    }
}
