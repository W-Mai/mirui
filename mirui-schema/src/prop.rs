//! Built-in reactive and layout-responsive property descriptors.

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropId {
    // Widget content and structural properties
    TextContent = 0,
    ImageSource = 1,
    Visible = 2,
    RenderKey = 3,
    Transform = 4,
    ScrollOffset = 5,
    TextPath = 6,
    ProgressValue = 7,
    SliderValue = 8,
    LazyListItems = 9,
    LazyListExtent = 10,
    Page = 11,
    PageTransition = 12,
    SwitchOn = 13,
    CheckboxChecked = 14,
    // Style properties
    BackgroundColor = 15,
    BorderColor = 16,
    BorderWidth = 17,
    TextColor = 18,
    FontSize = 19,
    Direction = 20,
    Padding = 21,
    RowGap = 22,
    ColumnGap = 23,
    Width = 24,
    MinWidth = 25,
    MaxWidth = 26,
    Height = 27,
    MinHeight = 28,
    MaxHeight = 29,
    Left = 30,
    Top = 31,
    Paragraph = 32,
    ButtonNormalColor = 33,
    Class = 34,
    FontFamily = 35,
    MirrorSource = 36,
    MirrorFade = 37,
    Interactive = 38,
    BorderRadius = 39,
    AlignItems = 40,
    JustifyContent = 41,
    ButtonPressedColor = 42,
}

impl PropId {
    pub const COUNT: usize = BUILTIN_PROPS.len();

    pub const fn from_u16(raw: u16) -> Option<Self> {
        let mut i = 0;
        while i < BUILTIN_PROPS.len() {
            if BUILTIN_PROPS[i].id as u16 == raw {
                return Some(BUILTIN_PROPS[i].id);
            }
            i += 1;
        }
        None
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropValueKind {
    Bool = 0,
    U16 = 1,
    U32 = 2,
    U64 = 3,
    Fixed = 4,
    ThemedColor = 5,
    OptionalThemedColor = 6,
    Dimension = 7,
    Padding = 8,
    FlexDirection = 9,
    FontSize = 10,
    Transform = 11,
    Str = 12,
    Opaque = 13,
    ScrollOffset = 14,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyEffectRole {
    Ordinary = 0,
    Display = 1,
    Maintenance = 2,
}

impl PropertyEffectRole {
    pub const fn as_rust_ident(self) -> &'static str {
        match self {
            Self::Ordinary => "Ordinary",
            Self::Display => "Display",
            Self::Maintenance => "Maintenance",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropDescriptor {
    pub id: PropId,
    pub rust_name: &'static str,
    pub attr_name: &'static str,
    pub widgets: &'static [&'static str],
    pub value_kind: PropValueKind,
    pub effect_role: PropertyEffectRole,
    pub supports_reactive: bool,
    pub supports_responsive: bool,
}

impl PropDescriptor {
    pub fn applies_to(&self, widget: &str) -> bool {
        self.widgets.is_empty() || self.widgets.contains(&widget)
    }
}

use PropertyEffectRole::{Display, Maintenance, Ordinary};

pub const BUILTIN_PROPS: &[PropDescriptor] = &[
    PropDescriptor {
        id: PropId::TextContent,
        rust_name: "TextContent",
        attr_name: "text",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::ImageSource,
        rust_name: "ImageSource",
        attr_name: "src",
        widgets: &["Image"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::Visible,
        rust_name: "Visible",
        attr_name: "visible",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::RenderKey,
        rust_name: "RenderKey",
        attr_name: "render_key",
        widgets: &[],
        value_kind: PropValueKind::U64,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::Transform,
        rust_name: "Transform",
        attr_name: "transform",
        widgets: &[],
        value_kind: PropValueKind::Transform,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::ScrollOffset,
        rust_name: "ScrollOffset",
        attr_name: "scroll_offset",
        widgets: &[],
        value_kind: PropValueKind::ScrollOffset,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::TextPath,
        rust_name: "TextPath",
        attr_name: "path",
        widgets: &["Text"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::ProgressValue,
        rust_name: "ProgressValue",
        attr_name: "value",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::SliderValue,
        rust_name: "SliderValue",
        attr_name: "value",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::LazyListItems,
        rust_name: "LazyListItems",
        attr_name: "items",
        widgets: &["LazyList"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::LazyListExtent,
        rust_name: "LazyListExtent",
        attr_name: "item_extent",
        widgets: &["LazyList"],
        value_kind: PropValueKind::Fixed,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::Page,
        rust_name: "Page",
        attr_name: "page",
        widgets: &["PageView"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::PageTransition,
        rust_name: "PageTransition",
        attr_name: "transition",
        widgets: &["PageView", "NavigationStack"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::SwitchOn,
        rust_name: "SwitchOn",
        attr_name: "on",
        widgets: &["Switch"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::CheckboxChecked,
        rust_name: "CheckboxChecked",
        attr_name: "checked",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::BackgroundColor,
        rust_name: "BackgroundColor",
        attr_name: "bg_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::BorderColor,
        rust_name: "BorderColor",
        attr_name: "border_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::BorderWidth,
        rust_name: "BorderWidth",
        attr_name: "border_width",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::TextColor,
        rust_name: "TextColor",
        attr_name: "text_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::FontSize,
        rust_name: "FontSize",
        attr_name: "font_size",
        widgets: &[],
        value_kind: PropValueKind::FontSize,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Direction,
        rust_name: "Direction",
        attr_name: "direction",
        widgets: &[],
        value_kind: PropValueKind::FlexDirection,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Padding,
        rust_name: "Padding",
        attr_name: "padding",
        widgets: &[],
        value_kind: PropValueKind::Padding,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::RowGap,
        rust_name: "RowGap",
        attr_name: "row_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::ColumnGap,
        rust_name: "ColumnGap",
        attr_name: "column_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Width,
        rust_name: "Width",
        attr_name: "width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::MinWidth,
        rust_name: "MinWidth",
        attr_name: "min_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::MaxWidth,
        rust_name: "MaxWidth",
        attr_name: "max_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Height,
        rust_name: "Height",
        attr_name: "height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::MinHeight,
        rust_name: "MinHeight",
        attr_name: "min_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::MaxHeight,
        rust_name: "MaxHeight",
        attr_name: "max_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Left,
        rust_name: "Left",
        attr_name: "left",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Top,
        rust_name: "Top",
        attr_name: "top",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Paragraph,
        rust_name: "Paragraph",
        attr_name: "paragraph",
        widgets: &["Text", "Button"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::ButtonNormalColor,
        rust_name: "ButtonNormalColor",
        attr_name: "normal_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    PropDescriptor {
        id: PropId::Class,
        rust_name: "Class",
        attr_name: "class",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::FontFamily,
        rust_name: "FontFamily",
        attr_name: "font",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::MirrorSource,
        rust_name: "MirrorSource",
        attr_name: "source",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::MirrorFade,
        rust_name: "MirrorFade",
        attr_name: "fade",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::Interactive,
        rust_name: "Interactive",
        attr_name: "interactive",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::BorderRadius,
        rust_name: "BorderRadius",
        attr_name: "border_radius",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::AlignItems,
        rust_name: "AlignItems",
        attr_name: "align",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::JustifyContent,
        rust_name: "JustifyContent",
        attr_name: "justify",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    PropDescriptor {
        id: PropId::ButtonPressedColor,
        rust_name: "ButtonPressedColor",
        attr_name: "pressed_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
];

pub fn prop_by_id(id: PropId) -> Option<&'static PropDescriptor> {
    BUILTIN_PROPS.iter().find(|desc| desc.id == id)
}

pub fn prop_by_rust_name(name: &str) -> Option<&'static PropDescriptor> {
    BUILTIN_PROPS.iter().find(|desc| desc.rust_name == name)
}

pub fn reactive_prop(widget: &str, attr: &str) -> Option<&'static PropDescriptor> {
    BUILTIN_PROPS
        .iter()
        .find(|desc| desc.supports_reactive && desc.attr_name == attr && desc.applies_to(widget))
}

pub fn responsive_prop(widget: &str, attr: &str) -> Option<&'static PropDescriptor> {
    BUILTIN_PROPS
        .iter()
        .find(|desc| desc.supports_responsive && desc.attr_name == attr && desc.applies_to(widget))
}

pub fn effect_role_for_property(rust_name: &str) -> PropertyEffectRole {
    prop_by_rust_name(rust_name).map_or(Ordinary, |desc| desc.effect_role)
}
