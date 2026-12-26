//! Built-in event identifiers and route kinds.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventRouteKind {
    /// Standard notification or gesture callback returning `()`.
    Notification = 0,
    /// Widget construction callback returning `Entity` (e.g., `LazyList::CreateCell`).
    WidgetConstruction = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventDescriptor {
    pub id: EventId,
    pub name: &'static str,
    pub route: EventRouteKind,
    /// Widget or enchant hosts that declare this event; empty means any widget.
    pub hosts: &'static [&'static str],
}

impl EventDescriptor {
    pub fn applies_to_host(&self, host: &str) -> bool {
        self.hosts.is_empty() || self.hosts.contains(&host)
    }
}

macro_rules! event_table {
    ($($id:ident => $route:ident $(on [$($host:literal),+ $(,)?])?),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EventId {
            $($id),+
        }

        impl EventId {
            pub const COUNT: usize = BUILTIN_EVENTS.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                match raw {
                    $(raw if raw == Self::$id as u16 => Some(Self::$id),)+
                    _ => None,
                }
            }
        }

        pub const BUILTIN_EVENTS: &[EventDescriptor] = &[
            $(EventDescriptor {
                id: EventId::$id,
                name: stringify!($id),
                route: EventRouteKind::$route,
                hosts: &[$($($host),+)?],
            }),+
        ];
    };
}

event_table! {
    Tap => Notification,
    DoubleTap => Notification,
    LongPress => Notification,
    Pinch => Notification,
    Rotate => Notification,
    Pressed => Notification,
    Released => Notification,
    PressCancelled => Notification,
    HoverChanged => Notification,
    FocusChanged => Notification,
    ValueChanged => Notification on ["Slider", "ProgressBar"],
    Toggled => Notification on ["Checkbox", "Switch"],
    Submitted => Notification on ["TextEditing"],
    CreateCell => WidgetConstruction on ["LazyList"],
    CreatePage => WidgetConstruction on ["PageView", "NavigationStack"],
    ScrollChanged => Notification,
    Started => Notification,
    Resumed => Notification,
    Suspended => Notification,
    Quitting => Notification,
    DragStart => Notification,
    DragMove => Notification,
    DragEnd => Notification,
    DragCancel => Notification,
    ScrollStarted => Notification,
    ScrollEnded => Notification,
    TextChanged => Notification on ["TextEditing", "CodeEditor"],
    SelectionChanged => Notification on ["TabBar", "TextEditing", "ListSelection"],
    DragStarted => Notification on ["Slider"],
    DragEnded => Notification on ["Slider"],
    Key => Notification,
    SingleTap => Notification,
    DragEnter => Notification,
    DragOver => Notification,
    DragLeave => Notification,
    Dropped => Notification,
    ActiveChanged => Notification on ["ListSelection"],
    Activated => Notification on ["ListSelection"],
    CreateRow => WidgetConstruction on ["Table"],
    SortChanged => Notification on ["Table"],
    Dismissed => Notification on ["Popover"],
    RatioChanged => Notification on ["SplitPane"],
    TreeExpandRequested => Notification on ["TreeNavigation"],
    TreeCollapseRequested => Notification on ["TreeNavigation"],
    KeymapTriggered => Notification,
    CursorMoved => Notification on ["CodeEditor"],
}

/// Resolves the native spelling of a built-in event. `SingleTap` and `DoubleTap`
/// have wire IDs but are authored as `Tap(1)` and `Tap(2)`.
pub fn event_by_name(name: &str) -> Option<&'static EventDescriptor> {
    let canonical = match name {
        "SingleTap" | "DoubleTap" | "Quitting" | "TextChanged" => return None,
        "Quit" => "Quitting",
        "Changed" => "TextChanged",
        other => other,
    };
    BUILTIN_EVENTS.iter().find(|desc| desc.name == canonical)
}

pub fn event_by_id(id: EventId) -> Option<&'static EventDescriptor> {
    BUILTIN_EVENTS.iter().find(|desc| desc.id == id)
}
