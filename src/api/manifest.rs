//! The `mirui` native API descriptions.
//!
//! Feature-gated APIs live in their own namespaces (`mirui_audio`,
//! `mirui_persistence`), so the core description and its fingerprint do not
//! depend on which features a build enables.

use crate::types::{Color, Fixed};

crate::native_manifest! {
    pub Mirui;
    namespace = "mirui";
    version = 1;
    types: [
        crate::types::fixed::Fixed,
        crate::types::Color,
        crate::types::Point,
        crate::types::Rect,
        crate::types::dimension::Dimension,
        crate::ecs::entity::Entity,
        crate::core::reactive::Signal,
        crate::core::cache::handle::Handle,
        crate::core::model::collection::ModelItemId,
        crate::input::event::scroll::components::ScrollOffset,
        crate::input::event::scroll::commands::ScrollTarget,
        crate::input::event::scroll::commands::ScrollPosition,
        crate::ecs::time::DeltaTimeMs,
        crate::ui::theme::Theme,
        crate::ui::theme::ThemeId,
        crate::ui::theme::ThemeSource,
        crate::input::event::press::PressCancelReason,
        crate::input::event::layout::LayoutSize,
        crate::input::event::input::KeyModifiers,
        crate::input::event::input::PointerKind,
        crate::input::event::physical_key::PhysicalKey,
        crate::input::event::scroll::notification::ScrollEndReason,
        crate::input::event::contract::RequestError,
        crate::ecs::commands::CommandError,
        crate::surface::SafeAreaInsets,
        crate::types::viewport::Viewport,
        crate::types::fixed::Fixed64,
        crate::ui::clipboard::ClipboardOutcome,
        crate::ui::clipboard::ClipboardOperationId,
        crate::ui::clipboard::ClipboardError,
        crate::ui::text_input::TextInputState,
        crate::ui::text_input::TextInputSession,
        crate::ui::text_input::TextInputMode,
        crate::input::event::press::Pressed,
        crate::input::event::press::Released,
        crate::input::event::press::PressCancelled,
        crate::input::event::hover::HoverChanged,
        crate::input::event::focus::FocusChanged,
        crate::input::event::layout::SizeChanged,
        crate::input::event::input::TextCommitted,
        crate::input::event::input::Rotary,
        crate::input::event::input::Wheel,
        crate::input::event::input::Key,
        crate::input::event::scroll::notification::ScrollStarted,
        crate::input::event::scroll::notification::ScrollChanged,
        crate::input::event::scroll::notification::ScrollEnded,
        crate::input::event::lifecycle::Started,
        crate::input::event::lifecycle::Suspended,
        crate::input::event::lifecycle::Resumed,
        crate::input::event::lifecycle::MemoryWarning,
        crate::input::event::lifecycle::HostInteraction,
        crate::input::event::lifecycle::Quit,
        crate::input::event::lifecycle::ViewportChanged,
        crate::input::event::lifecycle::SafeAreaChanged,
        crate::input::event::lifecycle::HostFocusChanged,
        crate::input::event::lifecycle::HostVisibilityChanged,
        crate::input::event::gesture::event::Tap,
        crate::input::event::gesture::event::LongPress,
        crate::input::event::gesture::event::DragStart,
        crate::input::event::gesture::event::DragMove,
        crate::input::event::gesture::event::DragEnd,
        crate::input::event::gesture::event::DragCancel,
        crate::input::event::gesture::event::Pinch,
        crate::input::event::gesture::event::Rotate,
        crate::ui::clipboard::ClipboardFinished,
        crate::ui::text_input::TextInputChanged,
        crate::ui::selection::SelectAll,
        crate::ui::widgets::slider::ValueChanged,
        crate::ui::widgets::slider::DragStarted,
        crate::ui::widgets::slider::DragEnded,
        crate::ui::widgets::slider::DragCancelled,
        crate::ui::widgets::progress_bar::ValueChanged,
        crate::ui::widgets::checkbox::Toggled,
        crate::ui::widgets::switch::Toggled,
        crate::ui::widgets::tabbar::SelectionChanged,
        crate::ui::widgets::text_editing::Changed,
        crate::ui::widgets::text_editing::SelectionChanged,
        crate::ui::widgets::text_editing::Submitted,
    ];
    impls: [
        crate::types::fixed::Fixed,
        crate::types::fixed::Add_for_Fixed,
        crate::types::fixed::Sub_for_Fixed,
        crate::types::fixed::Mul_for_Fixed,
        crate::types::fixed::Div_for_Fixed,
        crate::types::fixed::Neg_for_Fixed,
        crate::anim::property::Animatable_for_Fixed,
        crate::types::Color,
        crate::types::Color_fields,
        crate::anim::property::Animatable_for_Color,
        crate::types::Point,
        crate::types::Rect,
        crate::types::dimension::Dimension,
        crate::core::reactive::Signal<i32>,
        crate::core::reactive::Signal<u32>,
        crate::core::reactive::Signal<bool>,
        crate::core::reactive::Signal<Fixed>,
        crate::core::reactive::Signal<Color>,
        crate::ui::theme::ThemeId,
    ];
    resources: [
        crate::ecs::time::DeltaTimeMs,
        crate::ui::theme::Theme,
    ];
    commands: [
        crate::ui::retirement::retirement,
        crate::input::event::scroll::commands::scroll,
        crate::ui::theme::theme,
        crate::ui::clipboard::ClipboardCommands,
        crate::ui::selection::SelectionCommands,
        crate::ui::text_input::TextInputCommands,
    ];
    events: [
        crate::input::event::press::Pressed,
        crate::input::event::press::Released,
        crate::input::event::press::PressCancelled,
        crate::input::event::hover::HoverChanged,
        crate::input::event::focus::FocusChanged,
        crate::input::event::layout::SizeChanged,
        crate::input::event::input::TextCommitted,
        crate::input::event::input::Rotary,
        crate::input::event::input::Wheel,
        crate::input::event::input::Key,
        crate::input::event::scroll::notification::ScrollStarted,
        crate::input::event::scroll::notification::ScrollChanged,
        crate::input::event::scroll::notification::ScrollEnded,
        crate::input::event::lifecycle::Started,
        crate::input::event::lifecycle::Suspended,
        crate::input::event::lifecycle::Resumed,
        crate::input::event::lifecycle::MemoryWarning,
        crate::input::event::lifecycle::HostInteraction,
        crate::input::event::lifecycle::Quit,
        crate::input::event::lifecycle::ViewportChanged,
        crate::input::event::lifecycle::SafeAreaChanged,
        crate::input::event::lifecycle::HostFocusChanged,
        crate::input::event::lifecycle::HostVisibilityChanged,
        crate::input::event::gesture::event::Tap,
        crate::input::event::gesture::event::LongPress,
        crate::input::event::gesture::event::DragStart,
        crate::input::event::gesture::event::DragMove,
        crate::input::event::gesture::event::DragEnd,
        crate::input::event::gesture::event::DragCancel,
        crate::input::event::gesture::event::Pinch,
        crate::input::event::gesture::event::Rotate,
        crate::ui::clipboard::ClipboardFinished,
        crate::ui::text_input::TextInputChanged,
        crate::ui::selection::SelectAll,
        crate::ui::widgets::slider::ValueChanged,
        crate::ui::widgets::slider::DragStarted,
        crate::ui::widgets::slider::DragEnded,
        crate::ui::widgets::slider::DragCancelled,
        crate::ui::widgets::progress_bar::ValueChanged,
        crate::ui::widgets::checkbox::Toggled,
        crate::ui::widgets::switch::Toggled,
        crate::ui::widgets::tabbar::SelectionChanged,
        crate::ui::widgets::text_editing::Changed,
        crate::ui::widgets::text_editing::SelectionChanged,
        crate::ui::widgets::text_editing::Submitted,
    ];
}

#[cfg(feature = "audio")]
crate::native_manifest! {
    pub MiruiAudio;
    namespace = "mirui_audio";
    version = 1;
    types: [
        crate::audio::bank::Waveform,
        crate::audio::bank::AudioTone,
        crate::audio::bank::CueId,
        crate::audio::bus::AudioOutputState,
        crate::audio::state::AudioState,
        crate::audio::handle::AudioHandle,
    ];
    impls: [
        crate::audio::bank::CueId,
        crate::audio::bank::AudioTone,
        crate::audio::handle::AudioHandle,
    ];
    resources: [
        crate::audio::handle::AudioHandle,
    ];
}

#[cfg(feature = "persistence")]
crate::native_manifest! {
    pub MiruiPersistence;
    namespace = "mirui_persistence";
    version = 1;
    commands: [
        crate::core::persistence::commands::PersistenceCommands,
    ];
}
