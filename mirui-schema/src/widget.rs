//! Built-in widget descriptors shared by macros, IR, compiler, and VM.

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetId {
    View = 0,
    Row = 1,
    Column = 2,
    Scroll = 3,
    Stack = 4,
    Spacer = 5,
    Text = 6,
    Button = 7,
    Image = 8,
    Icon = 9,
    ProgressBar = 10,
    Slider = 11,
    Switch = 12,
    Checkbox = 13,
    TextInput = 14,
    LazyList = 15,
    PageView = 16,
    NavigationStack = 17,
    MirrorOf = 18,
}

impl WidgetId {
    pub const fn from_u16(raw: u16) -> Option<Self> {
        let mut i = 0;
        while i < BUILTIN_WIDGETS.len() {
            if BUILTIN_WIDGETS[i].id as u16 == raw {
                return Some(BUILTIN_WIDGETS[i].id);
            }
            i += 1;
        }
        None
    }
}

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
}

pub const RESERVED_LAYOUT_NAMES: &[&str] = &["View", "Row", "Column", "Scroll", "Stack", "Spacer"];

const TEXT_INPUT_STYLE_FIELDS: &[&str] = &[
    "placeholder_color",
    "cursor_color",
    "focus_border_color",
    "lines",
];

pub const BUILTIN_WIDGETS: &[WidgetDescriptor] = &[
    WidgetDescriptor {
        id: WidgetId::View,
        name: "View",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Row,
        name: "Row",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Column,
        name: "Column",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Column,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Scroll,
        name: "Scroll",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Column,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: true,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Stack,
        name: "Stack",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Stack,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Spacer,
        name: "Spacer",
        kind: WidgetKind::Layout,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: true,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Text,
        name: "Text",
        kind: WidgetKind::Component,
        primary_attr: Some("text"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Button,
        name: "Button",
        kind: WidgetKind::Component,
        primary_attr: Some("text"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Image,
        name: "Image",
        kind: WidgetKind::Component,
        primary_attr: Some("src"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Icon,
        name: "Icon",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::ProgressBar,
        name: "ProgressBar",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Slider,
        name: "Slider",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Switch,
        name: "Switch",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::Checkbox,
        name: "Checkbox",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::TextInput,
        name: "TextInput",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: TEXT_INPUT_STYLE_FIELDS,
    },
    WidgetDescriptor {
        id: WidgetId::LazyList,
        name: "LazyList",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::PageView,
        name: "PageView",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::NavigationStack,
        name: "NavigationStack",
        kind: WidgetKind::Component,
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: true,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
    WidgetDescriptor {
        id: WidgetId::MirrorOf,
        name: "MirrorOf",
        kind: WidgetKind::Component,
        primary_attr: Some("source"),
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        ignore_hit_test_without_handlers: false,
        clips_children: false,
        component_style_fields: &[],
    },
];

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
