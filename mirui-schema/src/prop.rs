//! Built-in reactive and layout-responsive property descriptors.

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
    U8 = 15,
    Entity = 16,
    Transition = 17,
    Enum = 18,
    Transform3D = 19,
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

    pub const fn from_u8(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Ordinary),
            1 => Some(Self::Display),
            2 => Some(Self::Maintenance),
            _ => None,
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

macro_rules! prop_table {
    ($($(#[$meta:meta])* $id:ident => { $($fields:tt)* }),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum PropId {
            $($(#[$meta])* $id),+
        }

        impl PropId {
            pub const COUNT: usize = BUILTIN_PROPS.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                match raw {
                    $(raw if raw == Self::$id as u16 => Some(Self::$id),)+
                    _ => None,
                }
            }

            /// Whether this property defines bounds that must be applied before
            /// sibling fields on the same widget (e.g. `Slider` bounds before
            /// `value`, or `TabBar` `count` before `selected`).
            pub const fn apply_first(self) -> bool {
                matches!(self, Self::SliderMin | Self::SliderMax | Self::TabBarCount)
            }
        }

        pub const BUILTIN_PROPS: &[PropDescriptor] = &[
            $(PropDescriptor { id: PropId::$id, rust_name: stringify!($id), $($fields)* }),+
        ];
    };
}

prop_table! {
    TextContent => {
        attr_name: "text",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageSource => {
        attr_name: "src",
        widgets: &["Image"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Visible => {
        attr_name: "visible",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: true,
    },
    RenderKey => {
        attr_name: "render_key",
        widgets: &[],
        value_kind: PropValueKind::U64,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Transform => {
        attr_name: "transform",
        widgets: &[],
        value_kind: PropValueKind::Transform,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScrollOffset => {
        attr_name: "scroll_offset",
        widgets: &[],
        value_kind: PropValueKind::ScrollOffset,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TextPath => {
        attr_name: "path",
        widgets: &["Text"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ProgressValue => {
        attr_name: "value",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderValue => {
        attr_name: "value",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    LazyListItems => {
        attr_name: "items",
        widgets: &["LazyList"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    LazyListExtent => {
        attr_name: "item_extent",
        widgets: &["LazyList"],
        value_kind: PropValueKind::Fixed,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    Page => {
        attr_name: "page",
        widgets: &["PageView"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PageTransition => {
        attr_name: "transition",
        widgets: &["PageView", "NavigationStack"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOn => {
        attr_name: "on",
        widgets: &["Switch"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxChecked => {
        attr_name: "checked",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    BackgroundColor => {
        attr_name: "bg_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    BorderColor => {
        attr_name: "border_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    BorderWidth => {
        attr_name: "border_width",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TextColor => {
        attr_name: "text_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    FontSize => {
        attr_name: "font_size",
        widgets: &[],
        value_kind: PropValueKind::FontSize,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Direction => {
        attr_name: "direction",
        widgets: &[],
        value_kind: PropValueKind::FlexDirection,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Padding => {
        attr_name: "padding",
        widgets: &[],
        value_kind: PropValueKind::Padding,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: true,
    },
    RowGap => {
        attr_name: "row_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    ColumnGap => {
        attr_name: "column_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Width => {
        attr_name: "width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    MinWidth => {
        attr_name: "min_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    MaxWidth => {
        attr_name: "max_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Height => {
        attr_name: "height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    MinHeight => {
        attr_name: "min_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    MaxHeight => {
        attr_name: "max_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Left => {
        attr_name: "left",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Top => {
        attr_name: "top",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Paragraph => {
        attr_name: "paragraph",
        widgets: &["Text", "Button"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    ButtonNormalColor => {
        attr_name: "normal_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Class => {
        attr_name: "class",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    FontFamily => {
        attr_name: "font",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    MirrorSource => {
        attr_name: "source",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    MirrorFade => {
        attr_name: "fade",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    Interactive => {
        attr_name: "interactive",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    BorderRadius => {
        attr_name: "border_radius",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    AlignItems => {
        attr_name: "align",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    JustifyContent => {
        attr_name: "justify",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    ButtonPressedColor => {
        attr_name: "pressed_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    TranslateX => {
        attr_name: "translate_x",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TranslateY => {
        attr_name: "translate_y",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScaleX => {
        attr_name: "scale_x",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScaleY => {
        attr_name: "scale_y",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    RotateDeg => {
        attr_name: "rotate_deg",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Opacity => {
        attr_name: "opacity",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Origin => {
        attr_name: "origin",
        widgets: &[],
        value_kind: PropValueKind::Transform,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarCount => {
        attr_name: "count",
        widgets: &["TabBar"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarSelected => {
        attr_name: "selected",
        widgets: &["TabBar"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarIndicatorColor => {
        attr_name: "indicator_color",
        widgets: &["TabBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarIndicatorHeight => {
        attr_name: "indicator_height",
        widgets: &["TabBar"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderMin => {
        attr_name: "min",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderMax => {
        attr_name: "max",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderTrackColor => {
        attr_name: "track_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderFillColor => {
        attr_name: "fill_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderThumbColor => {
        attr_name: "thumb_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxUncheckedColor => {
        attr_name: "unchecked_color",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxCheckedColor => {
        attr_name: "checked_color",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOffColor => {
        attr_name: "off_color",
        widgets: &["Switch"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOnColor => {
        attr_name: "on_color",
        widgets: &["Switch"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    IconPath => {
        attr_name: "path",
        widgets: &["Icon"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageCompositeMode => {
        attr_name: "composite",
        widgets: &["Image"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputLines => {
        attr_name: "lines",
        widgets: &["TextInput"],
        value_kind: PropValueKind::U8,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputPlaceholderColor => {
        attr_name: "placeholder_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputCursorColor => {
        attr_name: "cursor_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputFocusBorderColor => {
        attr_name: "focus_border_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    ProgressTrackColor => {
        attr_name: "track_color",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ProgressFillColor => {
        attr_name: "fill_color",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
}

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

/// A property written under a second name on some widgets, without a binding of
/// its own.
const WIDGET_ATTR_ALIASES: &[(&[&str], &str, PropId)] =
    &[(&["Image", "Icon"], "color", PropId::TextColor)];

/// The property a widget keeps under `attr` besides the ones every widget has.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetProp {
    pub id: PropId,
    /// Whether `$` may bind it.
    pub bindable: bool,
    /// Whether this property must be applied before sibling fields on the same widget.
    pub apply_first: bool,
}

/// Looks up a property declared for `widget` itself. Values only native code can
/// build ([`PropValueKind::Opaque`]) are not listed.
#[doc(hidden)]
pub fn widget_prop(widget: &str, attr: &str) -> Option<WidgetProp> {
    if let Some(desc) = BUILTIN_PROPS.iter().find(|desc| {
        desc.attr_name == attr
            && desc.widgets.contains(&widget)
            && desc.value_kind != PropValueKind::Opaque
    }) {
        return Some(WidgetProp {
            id: desc.id,
            bindable: true,
            apply_first: desc.id.apply_first(),
        });
    }
    WIDGET_ATTR_ALIASES
        .iter()
        .find(|(widgets, alias, _)| *alias == attr && widgets.contains(&widget))
        .map(|&(_, _, id)| WidgetProp {
            id,
            bindable: false,
            apply_first: id.apply_first(),
        })
}

/// The property behind a style or transform attribute, whose names are unique.
#[doc(hidden)]
pub fn style_prop(attr: &str) -> Option<PropId> {
    BUILTIN_PROPS
        .iter()
        .find(|desc| desc.attr_name == attr)
        .map(|desc| desc.id)
}

pub fn effect_role_for_property(rust_name: &str) -> PropertyEffectRole {
    prop_by_rust_name(rust_name).map_or(Ordinary, |desc| desc.effect_role)
}

/// Effect role of a binding to the `prop::<rust_name>` marker: the table's
/// role, and `Display` for the composite transform markers (`Translate`,
/// `Scale`, `Origin`) that have no table entry of their own.
pub fn effect_role_for_marker(rust_name: &str) -> PropertyEffectRole {
    match rust_name {
        "Scale" | "Translate" | "Origin" => PropertyEffectRole::Display,
        _ => effect_role_for_property(rust_name),
    }
}
