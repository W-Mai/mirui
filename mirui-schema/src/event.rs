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
}

macro_rules! event_table {
    ($($id:ident => $route:ident),+ $(,)?) => {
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
            $(EventDescriptor { id: EventId::$id, name: stringify!($id), route: EventRouteKind::$route }),+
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
    ValueChanged => Notification,
    Toggled => Notification,
    Submitted => Notification,
    CreateCell => WidgetConstruction,
    CreatePage => WidgetConstruction,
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
    TextChanged => Notification,
    SelectionChanged => Notification,
    DragStarted => Notification,
    DragEnded => Notification,
    Key => Notification,
}

/// Resolves the native spelling of a built-in event. `DoubleTap` has a wire ID
/// but is authored as `Tap(2)`.
pub fn event_by_name(name: &str) -> Option<&'static EventDescriptor> {
    let canonical = match name {
        "DoubleTap" | "Quitting" | "TextChanged" => return None,
        "Quit" => "Quitting",
        "Changed" => "TextChanged",
        other => other,
    };
    BUILTIN_EVENTS.iter().find(|desc| desc.name == canonical)
}

pub fn event_by_id(id: EventId) -> Option<&'static EventDescriptor> {
    BUILTIN_EVENTS.iter().find(|desc| desc.id == id)
}
