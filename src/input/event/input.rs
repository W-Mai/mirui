use super::contract::{AppSource, Event, EventKey, InputFallback, InputSource};
use crate::ecs::Component;
use crate::types::Fixed;
use alloc::borrow::Cow;

pub use super::physical_key::PhysicalKey;

/// No logical editing or hardware-button code is available. Physical identity may still be present.
#[mirui::native]
pub const KEY_UNKNOWN: u32 = 0;

pub(crate) const WHEEL_LINE_PIXELS: Fixed = Fixed::from_int(20);

/// Encoder/Digital Crown press button code.
#[mirui::native]
pub const KEY_ROTARY_PRESS: u32 = 0x0100;

/// Hardware button base code; concrete buttons are `KEY_HW_BUTTON_0..N`.
#[mirui::native]
pub const KEY_HW_BUTTON_0: u32 = 0x0200;

// Logical editing codes are translated by each platform, independently of physical positions.
#[mirui::native]
pub const KEY_BACKSPACE: u32 = 0x0008;
#[mirui::native]
pub const KEY_TAB: u32 = 0x0009;
#[mirui::native]
pub const KEY_DELETE: u32 = 0x007F;
#[mirui::native]
pub const KEY_LEFT: u32 = 0x0050;
#[mirui::native]
pub const KEY_RIGHT: u32 = 0x0051;
#[mirui::native]
pub const KEY_HOME: u32 = 0x0052;
#[mirui::native]
pub const KEY_END: u32 = 0x0053;
#[mirui::native]
pub const KEY_BACK: u32 = 0x0054;
#[mirui::native]
pub const KEY_RETURN: u32 = 0x000D;
#[mirui::native]
pub const KEY_ESCAPE: u32 = 0x001B;
/// Letter keys delivered with selection shortcut modifiers.
#[mirui::native]
pub const KEY_A: u32 = 0x0061;
#[mirui::native]
pub const KEY_C: u32 = 0x0063;
#[mirui::native]
pub const KEY_V: u32 = 0x0076;
#[mirui::native]
pub const KEY_X: u32 = 0x0078;

mod sealed {
    pub trait InputPayload {}
}

/// Keyboard modifiers active when a key event was produced.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

impl KeyModifiers {
    /// Platform primary command modifier (`Meta` / Command on macOS and iOS,
    /// `Control` on all other targets).
    pub const PRIMARY: Self = Self {
        shift: false,
        control: !cfg!(any(target_os = "macos", target_os = "ios")),
        alt: false,
        meta: cfg!(any(target_os = "macos", target_os = "ios")),
    };

    /// Returns `true` when the platform primary command modifier is active.
    #[inline]
    pub const fn has_primary(self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            self.meta
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            self.control
        }
    }
}

pub(crate) fn selection_shortcut_key(key: &str, modifiers: KeyModifiers) -> Option<u32> {
    if (!modifiers.control && !modifiers.meta) || modifiers.alt || modifiers.shift {
        return None;
    }
    match key.as_bytes() {
        [b'a' | b'A'] => Some(KEY_A),
        [b'c' | b'C'] => Some(KEY_C),
        [b'v' | b'V'] => Some(KEY_V),
        [b'x' | b'X'] => Some(KEY_X),
        _ => None,
    }
}

/// Platform-reported pointer device category.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
    Pen,
    #[default]
    Unknown,
}

/// Pointer button identity for mouse and stylus button presses.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

impl PointerButton {
    #[inline]
    pub(crate) const fn bit(self) -> u8 {
        match self {
            Self::Primary => 1,
            Self::Secondary => 2,
            Self::Middle => 4,
        }
    }
}

/// A typed platform input payload.
#[doc(hidden)]
pub trait InputPayload: Event<Route = InputFallback> + sealed::InputPayload {}

pub(crate) trait SpatialInputPayload:
    InputPayload + Event<Source = InputSource> + Copy
{
    fn surface_point(&self) -> (Fixed, Fixed);
    fn with_local(self, local_x: Fixed, local_y: Fixed) -> Self;
}

/// One complete text fragment delivered by an input source.
#[mirui::native(opaque, event(no_emit))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextCommitted {
    text: Cow<'static, str>,
}

#[mirui::native]
impl TextCommitted {
    /// Move owned text or borrow a static string without copying it.
    pub fn new(text: impl Into<Cow<'static, str>>) -> Self {
        Self { text: text.into() }
    }

    /// Borrow the complete UTF-8 fragment for this callback.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Event for TextCommitted {
    type Route = InputFallback;
    type Source = InputSource;
    type Options = ();
}

impl sealed::InputPayload for TextCommitted {}
impl InputPayload for TextCommitted {}

impl From<TextCommitted> for InputEvent {
    fn from(text: TextCommitted) -> Self {
        Self::TextCommitted(text)
    }
}

/// External file metadata or in-memory bytes dropped onto a desktop or web surface.
#[cfg(feature = "std")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalFile {
    pub name: alloc::string::String,
    pub path: Option<std::path::PathBuf>,
    pub bytes: Option<alloc::sync::Arc<[u8]>>,
}

#[cfg(feature = "std")]
impl ExternalFile {
    /// Build an [`ExternalFile`] from a local filesystem path, deriving `name`
    /// from its final path component when available.
    pub fn from_path(path: std::path::PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            name,
            path: Some(path),
            bytes: None,
        }
    }

    /// Build an [`ExternalFile`] from an in-memory byte buffer (e.g. Web drag-and-drop).
    pub fn from_bytes(
        name: impl Into<alloc::string::String>,
        bytes: alloc::sync::Arc<[u8]>,
    ) -> Self {
        Self {
            name: name.into(),
            path: None,
            bytes: Some(bytes),
        }
    }
}

/// One or more external files are being dragged over the surface.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileHovered {
    pub count: u16,
    pub x: Fixed,
    pub y: Fixed,
}

#[cfg(feature = "std")]
impl Event for FileHovered {
    type Route = InputFallback;
    type Source = AppSource;
    type Options = ();
}

#[cfg(feature = "std")]
impl sealed::InputPayload for FileHovered {}
#[cfg(feature = "std")]
impl InputPayload for FileHovered {}

#[cfg(feature = "std")]
impl From<FileHovered> for InputEvent {
    fn from(payload: FileHovered) -> Self {
        Self::FileHovered {
            count: payload.count,
            x: payload.x,
            y: payload.y,
        }
    }
}

/// An external file drag left the surface or was cancelled without dropping.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileHoverCancelled;

#[cfg(feature = "std")]
impl Event for FileHoverCancelled {
    type Route = InputFallback;
    type Source = AppSource;
    type Options = ();
}

#[cfg(feature = "std")]
impl sealed::InputPayload for FileHoverCancelled {}
#[cfg(feature = "std")]
impl InputPayload for FileHoverCancelled {}

#[cfg(feature = "std")]
impl From<FileHoverCancelled> for InputEvent {
    fn from(_: FileHoverCancelled) -> Self {
        Self::FileHoverCancelled
    }
}

/// An external file was dropped onto the surface.
#[cfg(feature = "std")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDropped(pub ExternalFile);

#[cfg(feature = "std")]
impl Event for FileDropped {
    type Route = InputFallback;
    type Source = AppSource;
    type Options = ();
}

#[cfg(feature = "std")]
impl sealed::InputPayload for FileDropped {}
#[cfg(feature = "std")]
impl InputPayload for FileDropped {}

#[cfg(feature = "std")]
impl From<FileDropped> for InputEvent {
    fn from(payload: FileDropped) -> Self {
        Self::FileDropped(payload.0)
    }
}

macro_rules! typed_inputs {
    ($($(#[$doc:meta])* $kind:ident($source:ty) { $($(#[$field_doc:meta])* $field:ident: $ty:ty),+ $(,)? }),+ $(,)?) => {
        /// Raw input event produced by the platform layer.
        ///
        /// Active pointers are identified by their device category and slot id.
        /// Gestures are recognized from these pointer primitives.
        /// Suspend/resume/quit variants are requests, not state notifications.
        #[derive(Clone, Debug)]
        pub enum InputEvent {
            PointerDown { kind: PointerKind, id: u8, button: PointerButton, x: Fixed, y: Fixed },
            PointerMove { kind: PointerKind, id: u8, x: Fixed, y: Fixed },
            PointerUp { kind: PointerKind, id: u8, button: PointerButton, x: Fixed, y: Fixed },
            PointerCancel { kind: PointerKind, id: u8, x: Fixed, y: Fixed },
            PointerEnter { kind: PointerKind, id: u8 },
            PointerLeave { kind: PointerKind, id: u8 },
            /// Wheel and trackpad displacement in logical pixels, including platform momentum.
            Wheel {
                /// Horizontal displacement; positive values increase the scroll offset.
                dx: Fixed,
                /// Vertical displacement; positive values decrease the scroll offset.
                dy: Fixed,
                /// Pointer anchor in logical surface coordinates.
                x: Fixed,
                /// Pointer anchor in logical surface coordinates.
                y: Fixed,
            },
            /// Trackpad pinch magnification or modifier-wheel zoom anchored at `(x, y)`.
            Magnify {
                /// Incremental magnification delta (positive zooms in, negative zooms out).
                delta: Fixed,
                /// Pointer anchor in logical surface coordinates.
                x: Fixed,
                /// Pointer anchor in logical surface coordinates.
                y: Fixed,
            },
            HostFocus { focused: bool },
            HostVisibility { visible: bool },
            ColorSchemeChanged(crate::ui::ColorScheme),
            TextCommitted(TextCommitted),
            TextInput(crate::ui::text_input::TextInputEvent),
            Clipboard(crate::ui::clipboard::ClipboardResponse),
            ClipboardInput(crate::ui::clipboard::ClipboardInput),
            #[cfg(feature = "std")]
            FileHovered { count: u16, x: Fixed, y: Fixed },
            #[cfg(feature = "std")]
            FileHoverCancelled,
            #[cfg(feature = "std")]
            FileDropped(ExternalFile),
            $($(#[$doc])* $kind { $($(#[$field_doc])* $field: $ty),+ },)+
            AppSuspend,
            AppResume,
            Quit,
        }

        $(
            /// A concrete input payload with its platform data.
            $(#[$doc])*
            #[mirui::native(event(no_emit))]
            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            pub struct $kind {
                $($(#[$field_doc])* pub $field: $ty),+
            }

            impl Event for $kind {
                type Route = InputFallback;
                type Source = $source;
                type Options = ();
            }

            impl sealed::InputPayload for $kind {}

            impl InputPayload for $kind {}

            impl From<$kind> for InputEvent {
                fn from(payload: $kind) -> Self {
                    Self::$kind { $($field: payload.$field),+ }
                }
            }
        )+
    };
}

typed_inputs! {
    Rotary(AppSource) { id: u8, delta: i16 },
    Key(InputSource) {
        code: u32,
        /// Keyboard position, or `None` for sources without physical key identity.
        physical: Option<PhysicalKey>,
        pressed: bool,
        /// Platform modifier snapshot, or `None` when unavailable.
        modifiers: Option<KeyModifiers>,
        /// Platform auto-repeat flag, or `None` when unavailable.
        repeat: Option<bool>,
    },
}

/// Raw pointer press event delivered with entity-local coordinates.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerDown {
    pub kind: PointerKind,
    pub id: u8,
    pub button: PointerButton,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

/// Raw pointer movement event delivered with entity-local coordinates.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerMove {
    pub kind: PointerKind,
    pub id: u8,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

/// Raw pointer release event delivered with entity-local coordinates.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerUp {
    pub kind: PointerKind,
    pub id: u8,
    pub button: PointerButton,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

/// Raw pointer cancellation event delivered with entity-local coordinates.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerCancel {
    pub kind: PointerKind,
    pub id: u8,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

/// Wheel and trackpad displacement in logical pixels, including platform momentum.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wheel {
    /// Horizontal displacement; positive values increase the scroll offset.
    pub dx: Fixed,
    /// Vertical displacement; positive values decrease the scroll offset.
    pub dy: Fixed,
    /// Pointer anchor in logical surface coordinates.
    pub x: Fixed,
    /// Pointer anchor in logical surface coordinates.
    pub y: Fixed,
    /// Pointer anchor in the listener entity's local logical coordinates.
    pub local_x: Fixed,
    /// Pointer anchor in the listener entity's local logical coordinates.
    pub local_y: Fixed,
}

/// Trackpad pinch magnification or modifier-wheel zoom anchored at `(x, y)`.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Magnify {
    /// Incremental magnification delta (positive zooms in, negative zooms out).
    pub delta: Fixed,
    /// Pointer anchor in logical surface coordinates.
    pub x: Fixed,
    /// Pointer anchor in logical surface coordinates.
    pub y: Fixed,
    /// Pointer anchor in the listener entity's local logical coordinates.
    pub local_x: Fixed,
    /// Pointer anchor in the listener entity's local logical coordinates.
    pub local_y: Fixed,
}

macro_rules! spatial_inputs {
    ($($kind:ident),+ $(,)?) => {
        $(
            impl Event for $kind {
                type Route = InputFallback;
                type Source = InputSource;
                type Options = ();
                const __HIT_TARGET: bool = true;
            }

            impl sealed::InputPayload for $kind {}
            impl InputPayload for $kind {}

            impl SpatialInputPayload for $kind {
                #[inline]
                fn surface_point(&self) -> (Fixed, Fixed) {
                    (self.x, self.y)
                }

                #[inline]
                fn with_local(mut self, local_x: Fixed, local_y: Fixed) -> Self {
                    self.local_x = local_x;
                    self.local_y = local_y;
                    self
                }
            }
        )+
    };
}

spatial_inputs!(
    PointerDown,
    PointerMove,
    PointerUp,
    PointerCancel,
    Wheel,
    Magnify,
);

impl From<Wheel> for InputEvent {
    fn from(payload: Wheel) -> Self {
        Self::Wheel {
            dx: payload.dx,
            dy: payload.dy,
            x: payload.x,
            y: payload.y,
        }
    }
}

impl From<Magnify> for InputEvent {
    fn from(payload: Magnify) -> Self {
        Self::Magnify {
            delta: payload.delta,
            x: payload.x,
            y: payload.y,
        }
    }
}

#[inline]
pub(crate) fn raw_pointer_slot(kind: core::any::TypeId) -> Option<usize> {
    if kind == core::any::TypeId::of::<PointerDown>() {
        Some(0)
    } else if kind == core::any::TypeId::of::<PointerMove>() {
        Some(1)
    } else if kind == core::any::TypeId::of::<PointerUp>() {
        Some(2)
    } else if kind == core::any::TypeId::of::<PointerCancel>() {
        Some(3)
    } else {
        None
    }
}

impl Key {
    pub(crate) fn selection_shortcut(&self) -> Option<u32> {
        if !self.pressed || self.repeat == Some(true) {
            return None;
        }
        let name = match self.code {
            KEY_A => "a",
            KEY_C => "c",
            KEY_V => "v",
            KEY_X => "x",
            _ => return None,
        };
        selection_shortcut_key(name, self.modifiers?)
    }
}

/// Input selectors available on component nodes.
#[allow(non_upper_case_globals)]
pub trait InputSelectors: Component {
    const CompositionStarted: EventKey<crate::ui::text_input::CompositionStarted> =
        crate::ui::text_input::CompositionStarted::EVENT;
    const CompositionUpdated: EventKey<crate::ui::text_input::CompositionUpdated> =
        crate::ui::text_input::CompositionUpdated::EVENT;
    const CompositionEnded: EventKey<crate::ui::text_input::CompositionEnded> =
        crate::ui::text_input::CompositionEnded::EVENT;
    const Key: EventKey<Key> = Key::EVENT;
    const Magnify: EventKey<Magnify> = Magnify::EVENT;
    const PointerCancel: EventKey<PointerCancel> = PointerCancel::EVENT;
    const PointerDown: EventKey<PointerDown> = PointerDown::EVENT;
    const PointerMove: EventKey<PointerMove> = PointerMove::EVENT;
    const PointerUp: EventKey<PointerUp> = PointerUp::EVENT;
    const TextCommitted: EventKey<TextCommitted> = TextCommitted::EVENT;
    const Wheel: EventKey<Wheel> = Wheel::EVENT;
}

impl<T: Component> InputSelectors for T {}

impl InputEvent {
    pub(crate) fn pointer_identity(&self) -> Option<(PointerKind, u8)> {
        match self {
            Self::PointerDown { kind, id, .. }
            | Self::PointerMove { kind, id, .. }
            | Self::PointerUp { kind, id, .. }
            | Self::PointerCancel { kind, id, .. } => Some((*kind, *id)),
            Self::PointerEnter { kind, id } | Self::PointerLeave { kind, id } => Some((*kind, *id)),
            _ => None,
        }
    }

    pub(crate) fn is_user_input(&self) -> bool {
        match self {
            Self::PointerDown { .. }
            | Self::PointerMove { .. }
            | Self::PointerUp { .. }
            | Self::PointerCancel { .. }
            | Self::PointerEnter { .. }
            | Self::PointerLeave { .. }
            | Self::Rotary { .. }
            | Self::Wheel { .. }
            | Self::Magnify { .. }
            | Self::Key { .. }
            | Self::TextCommitted(_)
            | Self::TextInput(_)
            | Self::ClipboardInput(_) => true,
            #[cfg(feature = "std")]
            Self::FileHovered { .. } | Self::FileHoverCancelled | Self::FileDropped(_) => true,
            Self::AppSuspend
            | Self::Clipboard(_)
            | Self::AppResume
            | Self::Quit
            | Self::HostFocus { .. }
            | Self::HostVisibility { .. }
            | Self::ColorSchemeChanged(_) => false,
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/input.rs"]
mod tests;
