//! Notifications from committed App lifecycle and host-interaction boundaries.

use super::contract::{AppNotification, AppSource, Event};

macro_rules! notifications {
    ($($kind:ident),+ $(,)?) => {
        $(
            /// A non-consumable App notification.
            #[mirui::native(event(no_emit))]
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct $kind;

            impl Event for $kind {
                type Route = AppNotification;
                type Source = AppSource;
                type Options = ();
            }
        )+
    };
}

notifications!(
    Started,
    Suspended,
    Resumed,
    MemoryWarning,
    HostInteraction,
    Quit
);

/// A change to the surface's authoritative logical-to-physical mapping, before layout settles.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportChanged {
    pub old: crate::types::Viewport,
    pub new: crate::types::Viewport,
}

impl Event for ViewportChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// A change to the surface's safe-area insets, expressed in logical pixels.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafeAreaChanged {
    pub old: crate::surface::SafeAreaInsets,
    pub new: crate::surface::SafeAreaInsets,
}

impl Event for SafeAreaChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// A change to the surface's physical display corner radius, expressed in logical pixels.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRadiusChanged {
    pub old: crate::types::Fixed,
    pub new: crate::types::Fixed,
}

impl Event for ScreenRadiusChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// A change to the surface's display orientation.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRotationChanged {
    pub old: crate::surface::DisplayRotation,
    pub new: crate::surface::DisplayRotation,
}

impl Event for DisplayRotationChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// A change to the application's system [`PowerLevel`][crate::app::power::PowerLevel].
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerLevelChanged {
    pub old: crate::app::power::PowerLevel,
    pub new: crate::app::power::PowerLevel,
}

impl Event for PowerLevelChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// Host input focus, independent of the focused widget and App suspension.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFocusChanged {
    pub focused: bool,
}

impl Event for HostFocusChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// Host visibility as reported by the platform, independent of App suspension.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostVisibilityChanged {
    pub visible: bool,
}

impl Event for HostVisibilityChanged {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}
