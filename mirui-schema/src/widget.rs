//! Built-in widget descriptors shared by macros, IR, compiler, and VM.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    Layout = 0,
    Component = 1,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefaultDirection {
    Row = 0,
    Column = 1,
    Stack = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetDescriptor {
    pub id: WidgetId,
    pub name: &'static str,
    pub kind: WidgetKind,
    pub primary_attr: Option<&'static str>,
    pub default_direction: DefaultDirection,
    pub greedy_viewport: bool,
    pub ignore_hit_test_without_handlers: bool,
    pub clips_children: bool,
    pub component_style_fields: &'static [&'static str],
    /// `ui!` gives the widget the scroll runtime state when it builds it.
    #[doc(hidden)]
    pub scroll_container: bool,
}

pub const RESERVED_LAYOUT_NAMES: &[&str] = &["View", "Row", "Column", "Scroll", "Stack", "Spacer"];

const TEXT_INPUT_STYLE_FIELDS: &[&str] = &[
    "placeholder_color",
    "cursor_color",
    "focus_border_color",
    "lines",
];

macro_rules! widget_table {
    ($($id:ident => { $($fields:tt)* }),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum WidgetId {
            $($id),+
        }

        impl WidgetId {
            pub const COUNT: usize = BUILTIN_WIDGETS.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                match raw {
                    $(raw if raw == Self::$id as u16 => Some(Self::$id),)+
                    _ => None,
                }
            }
        }

        pub const BUILTIN_WIDGETS: &[WidgetDescriptor] = &[
            $(WidgetDescriptor { id: WidgetId::$id, name: stringify!($id), $($fields)* }),+
        ];
    };
}

widget_table! {
    View => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Row => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Column => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Column,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Scroll => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Column,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: true,
        component_style_fields: &[],
        scroll_container: true,
    },
    Stack => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Stack,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Spacer => {
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: true,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Text => {
        kind: WidgetKind::Component,
        primary_attr: Some("text"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Button => {
        kind: WidgetKind::Component,
        primary_attr: Some("text"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Image => {
        kind: WidgetKind::Component,
        primary_attr: Some("src"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Icon => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    ProgressBar => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Slider => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Switch => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Checkbox => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    TextInput => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: TEXT_INPUT_STYLE_FIELDS,
        scroll_container: false,
    },
    LazyList => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    PageView => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    NavigationStack => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    MirrorOf => {
        kind: WidgetKind::Component,
        primary_attr: Some("source"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    TabBar => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
    Canvas => {
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
        scroll_container: false,
    },
}

pub fn widget_by_name(name: &str) -> Option<&'static WidgetDescriptor> {
    BUILTIN_WIDGETS.iter().find(|desc| desc.name == name)
}

pub fn widget_by_id(id: WidgetId) -> Option<&'static WidgetDescriptor> {
    BUILTIN_WIDGETS.iter().find(|desc| desc.id == id)
}

pub fn is_reserved_layout_name(name: &str) -> bool {
    RESERVED_LAYOUT_NAMES.contains(&name)
}

pub fn primary_attr_for(widget_name: &str) -> Option<&'static str> {
    widget_by_name(widget_name).and_then(|desc| desc.primary_attr)
}

pub fn is_component_style_field(widget_name: &str, field: &str) -> bool {
    widget_by_name(widget_name).is_some_and(|desc| desc.component_style_fields.contains(&field))
}
