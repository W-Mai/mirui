//! Built-in component attachment descriptors.

use crate::prop::PropValueKind;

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

macro_rules! enchant_table {
    ($($id:ident => ($id_ref:literal, $early:literal, $args:expr $(,)?)),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EnchantId {
            $($id),+
        }

        impl EnchantId {
            pub const COUNT: usize = BUILTIN_ENCHANTS.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                match raw {
                    $(raw if raw == Self::$id as u16 => Some(Self::$id),)+
                    _ => None,
                }
            }
        }

        pub const BUILTIN_ENCHANTS: &[EnchantDesc] = &[
            $(EnchantDesc { id: EnchantId::$id as u16, name: stringify!($id), args: $args, supports_id_ref: $id_ref, run_before_props: $early }),+
        ];
    };
}

enchant_table! {
    IgnoreHitTest => (false, false, &[]),
    HitTarget => (false, false, &[]),
    SafeAreaPadding => (
        false,
        false,
        &[
            arg("mode", Enum),
            arg("top", Bool),
            arg("right", Bool),
            arg("bottom", Bool),
            arg("left", Bool),
        ]
    ),
    IgnoreSafeArea => (
        false,
        false,
        &[
            arg("top", Bool),
            arg("right", Bool),
            arg("bottom", Bool),
            arg("left", Bool),
        ]
    ),
    ConcentricRadius => (
        false,
        false,
        &[arg("min_radius", Fixed), arg("max_radius", Fixed)]
    ),
    FollowContour => (
        false,
        false,
        &[arg("margin", Fixed), arg("axis", Enum)]
    ),
    KeepAwake => (false, false, &[]),
    HoverCursor => (false, false, &[arg("cursor", Enum)]),
    WindowDragRegion => (false, false, &[]),
    Focusable => (false, false, &[]),
    PointerFocus => (false, false, &[arg("mode", Enum)]),
    UserState => (false, false, &[arg("state", Enum)]),
    TouchAction => (false, false, &[arg("action", Enum)]),
    NodeOpacity => (
        false,
        true,
        &[arg("opacity", U8)]
    ),
    Outline => (
        false,
        true,
        &[arg("color", OptionalThemedColor), arg("width", Fixed)]
    ),
    AspectRatio => (
        false,
        true,
        &[arg("ratio", Fixed)]
    ),
    OffscreenRender => (
        false,
        true,
        &[arg("scale", Fixed)]
    ),
    TransformOrigin => (
        false,
        false,
        &[arg("x", Fixed), arg("y", Fixed)]
    ),
    Text => (
        false,
        false,
        &[arg("text", Str), arg("is_label", Bool)]
    ),
    Placeholder => (false, false, &[arg("text", Str)]),
    DropShadow => (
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
    BackgroundBlur => (
        false,
        false,
        &[arg("radius", Fixed), arg("spread", Fixed)]
    ),
    FollowBounds => (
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
    MirrorOf => (
        true,
        false,
        &[arg("source", Entity), arg("fade", U8)]
    ),
    TemporalMix => (
        true,
        false,
        &[arg("source", Entity), arg("mix", U8)]
    ),
    DropGlow => (
        true,
        false,
        &[
            arg("source", Entity),
            arg("blur_radius", Fixed),
            arg("color", ThemedColor),
            arg("opacity", U8)
        ]
    ),
    InteractionFeedback => (false, false, &[]),
    Hidden => (false, false, &[]),
    InputBlocked => (false, false, &[]),
    TabContent => (
        true,
        false,
        &[arg("tab_bar", Entity), arg("index", U8)]
    ),
    ScrollConfig => (
        false,
        false,
        &[
            arg("direction", Enum),
            arg("elastic", Bool),
            arg("keyboard", Bool),
            arg("content_height", Fixed),
            arg("content_width", Fixed),
            optional("transition", Transition)
        ]
    ),
    ScrollOffset => (
        false,
        false,
        &[arg("x", Fixed), arg("y", Fixed)]
    ),
    WidgetTransform => (
        false,
        false,
        &[arg("transform", Transform)]
    ),
    WidgetTransform3D => (
        false,
        false,
        &[arg("transform_3d", Transform3D)]
    ),
    Dirty => (false, false, &[]),
    FocusScope => (false, false, &[arg("trap", Bool), optional("initial", Entity)]),
    InitialFocus => (false, false, &[]),
    Draggable => (false, false, &[arg("group", U32), arg("payload", U64)]),
    DropTarget => (false, false, &[optional("group", U32)]),
    Scrollbar => (
        false,
        false,
        &[
            arg("axes", Enum),
            arg("placement", Enum),
            arg("visibility", Enum),
            arg("thickness", Fixed),
            arg("min_thumb", Fixed),
        ]
    ),
    ListSelection => (false, false, &[arg("mode", Enum), arg("wrap", Bool)]),
    Popover => (
        false,
        false,
        &[
            arg("placement", Enum),
            arg("offset", Fixed),
            arg("flip", Bool),
            arg("clamp", Bool),
            arg("dismiss", Enum),
        ]
    ),
    TreeNavigation => (false, false, &[]),
}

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
#[path = "../tests/unit/enchant.rs"]
mod tests;
