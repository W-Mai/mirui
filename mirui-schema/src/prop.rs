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
    /// This entry has an executable typed Property marker.
    pub marker: bool,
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

        }

        pub const BUILTIN_PROPS: &[PropDescriptor] = &[
            $(PropDescriptor { id: PropId::$id, rust_name: stringify!($id), $($fields)* }),+
        ];
    };
}

prop_table! {
    TextContent => {
        marker:true,
        attr_name: "text",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageSource => {
        marker:true,
        attr_name: "src",
        widgets: &["Image"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Visible => {
        marker:true,
        attr_name: "visible",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: true,
    },
    RenderKey => {
        marker:true,
        attr_name: "render_key",
        widgets: &[],
        value_kind: PropValueKind::U64,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Transform => {
        marker:true,
        attr_name: "transform",
        widgets: &[],
        value_kind: PropValueKind::Transform,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScrollOffset => {
        marker:true,
        attr_name: "scroll_offset",
        widgets: &[],
        value_kind: PropValueKind::ScrollOffset,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TextPath => {
        marker:true,
        attr_name: "path",
        widgets: &["Text"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ProgressValue => {
        marker:true,
        attr_name: "value",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderValue => {
        marker:true,
        attr_name: "value",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    LazyListItems => {
        marker:true,
        attr_name: "items",
        widgets: &["LazyList"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    LazyListExtent => {
        marker:true,
        attr_name: "item_extent",
        widgets: &["LazyList"],
        value_kind: PropValueKind::Fixed,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    Page => {
        marker:false,
        attr_name: "page",
        widgets: &["PageView"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    PageTransition => {
        marker:false,
        attr_name: "transition",
        widgets: &["PageView", "NavigationStack"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOn => {
        marker:true,
        attr_name: "on",
        widgets: &["Switch"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxChecked => {
        marker:true,
        attr_name: "checked",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    BackgroundColor => {
        marker:true,
        attr_name: "bg_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    BorderColor => {
        marker:true,
        attr_name: "border_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    BorderWidth => {
        marker:true,
        attr_name: "border_width",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    TextColor => {
        marker:true,
        attr_name: "text_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    FontSize => {
        marker:true,
        attr_name: "font_size",
        widgets: &[],
        value_kind: PropValueKind::FontSize,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Direction => {
        marker:true,
        attr_name: "direction",
        widgets: &[],
        value_kind: PropValueKind::FlexDirection,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Padding => {
        marker:true,
        attr_name: "padding",
        widgets: &[],
        value_kind: PropValueKind::Padding,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    RowGap => {
        marker:true,
        attr_name: "row_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    ColumnGap => {
        marker:true,
        attr_name: "column_gap",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Width => {
        marker:true,
        attr_name: "width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    MinWidth => {
        marker:true,
        attr_name: "min_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    MaxWidth => {
        marker:true,
        attr_name: "max_width",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Height => {
        marker:true,
        attr_name: "height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    MinHeight => {
        marker:true,
        attr_name: "min_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    MaxHeight => {
        marker:true,
        attr_name: "max_height",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Left => {
        marker:true,
        attr_name: "left",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Top => {
        marker:true,
        attr_name: "top",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Paragraph => {
        marker:true,
        attr_name: "paragraph",
        widgets: &["Text", "Button"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    ButtonNormalColor => {
        marker:true,
        attr_name: "normal_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Class => {
        marker:true,
        attr_name: "class",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    FontFamily => {
        marker:false,
        attr_name: "font",
        widgets: &[],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    MirrorSource => {
        marker:false,
        attr_name: "source",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::Str,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    MirrorFade => {
        marker:false,
        attr_name: "fade",
        widgets: &["MirrorOf"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    Interactive => {
        marker:false,
        attr_name: "interactive",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Maintenance,
        supports_reactive: false,
        supports_responsive: false,
    },
    BorderRadius => {
        marker:true,
        attr_name: "border_radius",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    AlignItems => {
        marker:true,
        attr_name: "align",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    JustifyContent => {
        marker:true,
        attr_name: "justify",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    ButtonPressedColor => {
        marker:false,
        attr_name: "pressed_color",
        widgets: &["Button"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    TranslateX => {
        marker:true,
        attr_name: "translate_x",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TranslateY => {
        marker:true,
        attr_name: "translate_y",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScaleX => {
        marker:true,
        attr_name: "scale_x",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScaleY => {
        marker:true,
        attr_name: "scale_y",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    RotateDeg => {
        marker:true,
        attr_name: "rotate_deg",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Opacity => {
        marker:true,
        attr_name: "opacity",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    Origin => {
        marker:true,
        attr_name: "origin",
        widgets: &[],
        value_kind: PropValueKind::Transform,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarCount => {
        marker:true,
        attr_name: "count",
        widgets: &["TabBar"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarSelected => {
        marker:true,
        attr_name: "selected",
        widgets: &["TabBar"],
        value_kind: PropValueKind::U32,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarIndicatorColor => {
        marker:true,
        attr_name: "indicator_color",
        widgets: &["TabBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    TabBarIndicatorHeight => {
        marker:true,
        attr_name: "indicator_height",
        widgets: &["TabBar"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderMin => {
        marker:true,
        attr_name: "min",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderMax => {
        marker:true,
        attr_name: "max",
        widgets: &["Slider"],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderTrackColor => {
        marker:true,
        attr_name: "track_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderFillColor => {
        marker:true,
        attr_name: "fill_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SliderThumbColor => {
        marker:true,
        attr_name: "thumb_color",
        widgets: &["Slider"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxUncheckedColor => {
        marker:true,
        attr_name: "unchecked_color",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    CheckboxCheckedColor => {
        marker:true,
        attr_name: "checked_color",
        widgets: &["Checkbox"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOffColor => {
        marker:true,
        attr_name: "off_color",
        widgets: &["Switch"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    SwitchOnColor => {
        marker:true,
        attr_name: "on_color",
        widgets: &["Switch"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    IconColor => {
        marker:true,
        attr_name: "color",
        widgets: &["Icon"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    IconPath => {
        marker:true,
        attr_name: "path",
        widgets: &["Icon"],
        value_kind: PropValueKind::Str,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageCompositeMode => {
        marker:true,
        attr_name: "composite",
        widgets: &["Image"],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputLines => {
        marker:false,
        attr_name: "lines",
        widgets: &["TextInput"],
        value_kind: PropValueKind::U8,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputMaxRows => {
        marker:false,
        attr_name: "max_rows",
        widgets: &["TextInput"],
        value_kind: PropValueKind::U8,
        effect_role: Ordinary,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputPlaceholderColor => {
        marker:false,
        attr_name: "placeholder_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputCursorColor => {
        marker:false,
        attr_name: "cursor_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputFocusBorderColor => {
        marker:false,
        attr_name: "focus_border_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputSelectionColor => {
        marker:false,
        attr_name: "selection_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    #[doc(hidden)]
    TextInputPreeditUnderlineColor => {
        marker:false,
        attr_name: "preedit_underline_color",
        widgets: &["TextInput"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: false,
        supports_responsive: false,
    },
    ProgressTrackColor => {
        marker:true,
        attr_name: "track_color",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ProgressFillColor => {
        marker:true,
        attr_name: "fill_color",
        widgets: &["ProgressBar"],
        value_kind: PropValueKind::ThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    OutlineColor => {
        marker:true,
        attr_name: "outline_color",
        widgets: &[],
        value_kind: PropValueKind::OptionalThemedColor,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    OutlineWidth => {
        marker:true,
        attr_name: "outline_width",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ScrollbarVisibility => {
        marker:true,
        attr_name: "scrollbar_visibility",
        widgets: &[],
        value_kind: PropValueKind::Enum,
        effect_role: Maintenance,
        supports_reactive: true,
        supports_responsive: false,
    },
    TextSpans => {
        marker:true,
        attr_name: "spans",
        widgets: &["Text"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageMode => {
        marker:true,
        attr_name: "mode",
        widgets: &["Image"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageNineSlice => {
        marker:true,
        attr_name: "nine_slice",
        widgets: &["Image"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    ImageSrcRect => {
        marker:true,
        attr_name: "src_rect",
        widgets: &["Image"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: false,
    },
    FlexWrap => {
        marker:true,
        attr_name: "wrap",
        widgets: &[],
        value_kind: PropValueKind::Enum,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Grow => {
        marker:true,
        attr_name: "grow",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Shrink => {
        marker:true,
        attr_name: "shrink",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Position => {
        marker:true,
        attr_name: "position",
        widgets: &[],
        value_kind: PropValueKind::Enum,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    ClipChildren => {
        marker:true,
        attr_name: "clip_children",
        widgets: &[],
        value_kind: PropValueKind::Bool,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Gap => {
        marker:true,
        attr_name: "gap",
        widgets: &[],
        value_kind: PropValueKind::Opaque,
        effect_role: Ordinary,
        supports_reactive: true,
        supports_responsive: true,
    },
    Frame => {
        marker:true,
        attr_name: "frame",
        widgets: &[],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    AlignSelf => {
        marker:true,
        attr_name: "align_self",
        widgets: &[],
        value_kind: PropValueKind::U32,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Right => {
        marker:true,
        attr_name: "right",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Bottom => {
        marker:true,
        attr_name: "bottom",
        widgets: &[],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    Inset => {
        marker:true,
        attr_name: "inset",
        widgets: &[],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    AspectRatio => {
        marker:true,
        attr_name: "aspect_ratio",
        widgets: &[],
        value_kind: PropValueKind::Fixed,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    GridColumns => {
        marker:true,
        attr_name: "columns",
        widgets: &["Grid"],
        value_kind: PropValueKind::Opaque,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    GridRowHeight => {
        marker:true,
        attr_name: "row_height",
        widgets: &["Grid"],
        value_kind: PropValueKind::Dimension,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
    },
    ColSpan => {
        marker:true,
        attr_name: "col_span",
        widgets: &[],
        value_kind: PropValueKind::U16,
        effect_role: Display,
        supports_reactive: true,
        supports_responsive: true,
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
const WIDGET_ATTR_ALIASES: &[(&[&str], &str, PropId)] = &[(&["Image"], "color", PropId::TextColor)];

/// The property a widget keeps under `attr` besides the ones every widget has.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetProp {
    pub id: PropId,
    /// Whether `$` may bind it.
    pub bindable: bool,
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
        });
    }
    WIDGET_ATTR_ALIASES
        .iter()
        .find(|(widgets, alias, _)| *alias == attr && widgets.contains(&widget))
        .map(|&(_, _, id)| WidgetProp {
            id,
            bindable: false,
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

/// Composite inputs drive two existing transform channels each.
pub const PAIRED_TRANSFORMS: &[(&str, &str)] = &[("translate", "Translate"), ("scale", "Scale")];

/// Effect role of a binding to the `prop::<rust_name>` marker: the table's
/// role, and `Display` for the composite transform markers (`Translate`,
/// `Scale`, `Origin`) that have no table entry of their own.
pub fn effect_role_for_marker(rust_name: &str) -> PropertyEffectRole {
    if PAIRED_TRANSFORMS.iter().any(|(_, m)| *m == rust_name) {
        PropertyEffectRole::Display
    } else {
        effect_role_for_property(rust_name)
    }
}
