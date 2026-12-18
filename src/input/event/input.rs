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
            TextCommitted(TextCommitted),
            TextInput(crate::ui::text_input::TextInputEvent),
            Clipboard(crate::ui::clipboard::ClipboardResponse),
            ClipboardInput(crate::ui::clipboard::ClipboardInput),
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
            Self::AppSuspend
            | Self::Clipboard(_)
            | Self::AppResume
            | Self::Quit
            | Self::HostFocus { .. }
            | Self::HostVisibility { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_input_filter_does_not_include_host_lifecycle_requests() {
        for event in [
            InputEvent::PointerDown {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                button: PointerButton::Primary,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::PointerMove {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::PointerUp {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                button: PointerButton::Primary,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::PointerCancel {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::Rotary { id: 0, delta: 1 },
            InputEvent::Wheel {
                dx: Fixed::ONE,
                dy: Fixed::ONE,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::Magnify {
                delta: Fixed::ONE,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            InputEvent::Key {
                physical: None,
                code: KEY_RETURN,
                pressed: true,
                modifiers: Some(Default::default()),
                repeat: Some(false),
            },
            InputEvent::TextCommitted(crate::input::event::input::TextCommitted::new("a")),
        ] {
            assert!(event.is_user_input());
        }
        for event in [
            InputEvent::AppSuspend,
            InputEvent::AppResume,
            InputEvent::HostFocus { focused: false },
            InputEvent::HostVisibility { visible: false },
            InputEvent::Quit,
        ] {
            assert!(!event.is_user_input());
        }
    }

    #[test]
    fn conversion_preserves_keyboard_metadata() {
        let key = Key {
            physical: Some(PhysicalKey::Backspace),
            code: KEY_BACKSPACE,
            pressed: true,
            modifiers: Some(KeyModifiers {
                shift: true,
                control: true,
                alt: true,
                meta: true,
            }),
            repeat: Some(true),
        };
        let InputEvent::Key {
            physical,
            code,
            pressed,
            modifiers,
            repeat,
        } = key.into()
        else {
            panic!("key input")
        };
        assert_eq!(
            Key {
                physical,
                code,
                pressed,
                modifiers,
                repeat
            },
            key
        );
    }

    #[test]
    fn text_keeps_owned_and_static_storage_without_copying() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<InputEvent>();
        let owned = alloc::string::String::from("A中🙂");
        let pointer = owned.as_ptr();
        let event: InputEvent = TextCommitted::new(owned).into();
        let InputEvent::TextCommitted(text) = event else {
            panic!("text input")
        };
        assert_eq!(text.text(), "A中🙂");
        assert_eq!(text.text().as_ptr(), pointer);
        let allocations = crate::test_support::tracked_allocations(|| {
            let text = TextCommitted::new("静态🙂");
            assert_eq!(text.text(), "静态🙂");
        });
        assert_eq!(allocations, 0);
    }
}
