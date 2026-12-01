//! Built-in event identifiers and route kinds.

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventId {
    Tap = 0,
    DoubleTap = 1,
    LongPress = 2,
    Swipe = 3,
    Pinch = 4,
    Rotate = 5,
    Pressed = 6,
    Released = 7,
    PressCancelled = 8,
    HoverChanged = 9,
    FocusChanged = 10,
    ValueChanged = 11,
    Toggled = 12,
    Submitted = 13,
    CreateCell = 14,
    CreatePage = 15,
    ScrollChanged = 16,
    PageChanged = 17,
    Started = 18,
    Resumed = 19,
    Suspended = 20,
    Quitting = 21,
    DragStart = 22,
    DragMove = 23,
    DragEnd = 24,
    DragCancel = 25,
    ScrollStarted = 26,
    ScrollEnded = 27,
    TextChanged = 28,
}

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
}

pub const BUILTIN_EVENTS: &[EventDescriptor] = &[
    EventDescriptor {
        id: EventId::Tap,
        name: "Tap",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::DoubleTap,
        name: "DoubleTap",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::LongPress,
        name: "LongPress",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Swipe,
        name: "Swipe",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Pinch,
        name: "Pinch",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Rotate,
        name: "Rotate",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Pressed,
        name: "Pressed",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Released,
        name: "Released",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::PressCancelled,
        name: "PressCancelled",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::HoverChanged,
        name: "HoverChanged",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::FocusChanged,
        name: "FocusChanged",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::ValueChanged,
        name: "ValueChanged",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Toggled,
        name: "Toggled",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Submitted,
        name: "Submitted",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::CreateCell,
        name: "CreateCell",
        route: EventRouteKind::WidgetConstruction,
    },
    EventDescriptor {
        id: EventId::CreatePage,
        name: "CreatePage",
        route: EventRouteKind::WidgetConstruction,
    },
    EventDescriptor {
        id: EventId::ScrollChanged,
        name: "ScrollChanged",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::PageChanged,
        name: "PageChanged",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Started,
        name: "Started",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Resumed,
        name: "Resumed",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Suspended,
        name: "Suspended",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::Quitting,
        name: "Quitting",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::DragStart,
        name: "DragStart",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::DragMove,
        name: "DragMove",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::DragEnd,
        name: "DragEnd",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::DragCancel,
        name: "DragCancel",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::ScrollStarted,
        name: "ScrollStarted",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::ScrollEnded,
        name: "ScrollEnded",
        route: EventRouteKind::Notification,
    },
    EventDescriptor {
        id: EventId::TextChanged,
        name: "TextChanged",
        route: EventRouteKind::Notification,
    },
];

pub fn event_by_name(name: &str) -> Option<&'static EventDescriptor> {
    let canonical = match name {
        "Quit" => "Quitting",
        "Changed" => "TextChanged",
        other => other,
    };
    BUILTIN_EVENTS.iter().find(|desc| desc.name == canonical)
}

pub fn event_by_id(id: EventId) -> Option<&'static EventDescriptor> {
    BUILTIN_EVENTS.iter().find(|desc| desc.id == id)
}
