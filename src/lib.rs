//! mirui — a `no_std`, ECS-driven UI framework for embedded, mobile,
//! desktop, Linux, terminal, and WebAssembly targets. Layout, hit testing, and
//! draw geometry use 24.8 fixed point before submission to the software
//! framebuffer/band, `softbuffer`, SDL GPU, WGPU, Web Canvas, Linux
//! framebuffer/DRM, NuttX, and terminal (`tui` / `crossterm`) backends.
//!
//! # Quick Start
//!
//! ```toml
//! [dependencies]
//! mirui = { version = "0.66", features = ["sdl"] }
//! ```
//!
//! The snippet below builds against mirui's default features and is
//! verified by `cargo test --doc`. Swap `FramebufSurface` for
//! `mirui::surface::sdl::SdlSurface::new("hello", 480, 320)?` (with the
//! `sdl` feature) to run on a desktop window instead of into a
//! user-supplied flush callback.
//!
//! ```no_run
//! use mirui::prelude::*;
//! use mirui::surface::framebuf::FramebufSurface;
//! use mirui::render::texture::ColorFormat;
//! use mirui::types::PhysicalRect;
//! use mirui::ui::widgets::Text;
//!
//! #[compose]
//! fn build_ui() {
//!     ui! {
//!         View (
//!             bg_color: ColorToken::Primary,
//!             text_color: ColorToken::OnPrimary,
//!             border_radius: 8,
//!             padding: Padding::all(10)
//!         ) {
//!             Text ("Hello mirui!")
//!         }
//!     };
//! }
//!
//! let backend = FramebufSurface::builder(
//!     480, 320,
//!     |_bytes: &[u8], _area: PhysicalRect| { /* flush to display */ },
//! )
//! .format(ColorFormat::RGBA8888)
//! .build();
//! let mut app = App::new(backend);
//!
//! let root = app.spawn_root().id();
//! app.compose(root, build_ui());
//!
//! app.run();
//! ```
//!
//! # Other targets
//!
//! mirui also runs in browsers through Web Canvas, on desktop through SDL2,
//! WGPU, or zero-C-dependency `softbuffer` windows, on Android and iOS
//! through direct WGPU or bounded software rasterization, on Linux
//! framebuffer/DRM devices, on NuttX, in terminals through the `tui` /
//! `crossterm` cell-grid backend (`surface::tui`), and on bare-metal RISC-V
//! and ARM Cortex-M MCUs through [`surface::framebuf::FramebufSurface`] or
//! bounded-strip [`surface::band::BandSurface`]. The mobile, ESP32-C3, and
//! multi-target walkthrough lives in [`docs/en/quickstart.md`][quickstart].
//!
//! [quickstart]: https://github.com/W-Mai/mirui/blob/main/docs/en/quickstart.md
//!
//! # Module map
//!
//! - [`app`]: the [`App`][app::App] entry point, [`AppBuilder`][app::AppBuilder] / [`AppConfig`][app::AppConfig],
//!   the [`Plugin`][app::plugin::Plugin] trait, and bundled plugins.
//! - [`api`]: native API registration, described compose helpers, and [`ModuleAsset`][api::ModuleAsset] adapters.
//! - [`core`]: cross-cutting infrastructure — cache, resource, storage, persistence, i18n, logging,
//!   registered [`model`][core::model] instances, the [`reactive`][core::reactive] runtime (Signal / Computed / Effect),
//!   perf tracing, time, and timers.
//! - [`ecs`]: World, Entity, Component, Resource, Query, System, SystemScheduler.
//! - [`mod@ui`]: widget tree primitives (Style, View, Theme, Dirty),
//!   [`ui::layout`] (flexbox + absolute positioning), and [`ui::widgets`]
//!   (built-in widget instances — buttons, sliders, lazy lists, effects).
//! - [`render`]: software rasterizer, paths, textures, draw commands, font,
//!   and concrete [`render::backends`] (`sw` / `sdl_gpu` / `wgpu` / `web_canvas` / `tui`).
//! - [`input`]: input dispatch, gestures, hit-testing, focus,
//!   and visual [`input::feedback`] overlays.
//! - [`surface`]: backend traits (`Surface`, `FramebufferAccess`, `BandAccess`,
//!   `PixelTransport`) + bundled SDL2 / framebuffer / [`BandSurface`][surface::band::BandSurface] /
//!   `softbuffer` / SDL_GPU / wgpu / web_canvas / Linux / NuttX / `tui` (`crossterm`) implementations.
//! - [`text`]: bounded Unicode layout, shaping contracts, and font-format adapters.
//! - [`anim`]: easing, springs, motion components.
//! - `audio` (feature `audio`): fixed-capacity commands, static scores,
//!   parameterized tones, sinks, and integer PCM mixing.
//! - `preview` (feature `preview`): `#[preview]` metadata and optional static registry (`preview-registry`).
//! - [`schema`]: re-export of `mirui_schema` (widget, style, property, event, and native API descriptors).
//! - [`types`]: Color / Dimension / Fixed / Point / Rect / Transform / Viewport.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

#[cfg(test)]
#[path = "../tests/unit/support.rs"]
mod test_support;
// Lets `trace_span!` / `trace_fn` expand to `mirui::core::perf::enter(...)`
// uniformly — the crate has to be able to refer to itself by name
// for the absolute path to resolve inside this crate.
extern crate self as mirui;

pub mod anim;
pub mod api;
pub mod app;
#[cfg(feature = "audio")]
pub mod audio;
pub mod core;
pub mod ecs;
pub mod input;
pub mod preview;
pub mod render;
pub mod surface;
pub mod text;
pub mod types;
pub mod ui;

pub use mirui_schema as schema;

/// Native API annotation: emits a description fragment and VM thunks.
#[doc(hidden)]
pub use mirui_macros::{native, native_manifest};

#[doc(hidden)]
pub extern crate alloc as __alloc;

/// Runtime types used only by generated authoring macros.
#[cfg(feature = "persistence")]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_persistence {
    (state;) => { type Persistence = $crate::core::model::Candidate; };
    ($($item:item)*) => { $($item)* };
}

#[cfg(not(feature = "persistence"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_persistence {
    (state;) => {
        type Persistence = ();
    };
    ($($item:item)*) => {};
}

#[cfg(feature = "preview")]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_preview_gate {
    ($($item:item)*) => { $($item)* };
}

#[cfg(not(feature = "preview"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_preview_gate {
    ($($item:item)*) => {
        $(#[cfg(test)] $item)*
    };
}

#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_preview_register {
    ($($item:item)*) => { $($item)* };
}

#[cfg(not(all(feature = "preview-registry", not(target_arch = "wasm32"))))]
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_preview_register {
    ($($item:item)*) => {};
}

/// Runtime types used only by generated authoring macros.
#[doc(hidden)]
pub mod __macro_support {
    pub use crate::anim::is_exiting;
    pub use crate::ecs::world::WorldToken;
    pub use crate::ui::keyed::{KeyedRow, KeyedRows};
    pub use crate::ui::retirement::{order_exiting_children, retire_or_despawn_subtree};
    pub use crate::ui::sibling_order::{
        SiblingPosition, SiblingRegion, declare_sibling_region, place_sibling_region,
        rank_attached_child, set_written_position, written_position,
    };
    pub use crate::ui::style::install_ui_presence;

    pub fn queue_pending_enter(world: &mut crate::ecs::World, entity: crate::ecs::Entity) {
        use crate::anim::{EntityPresence, PresencePhase, PropertyAnimationPool};
        if world
            .get::<EntityPresence>(entity)
            .is_some_and(|layers| layers.get(PresencePhase::Enter).is_some())
            || crate::ui::style::has_class_membership(world, entity)
        {
            PropertyAnimationPool::queue_pending_enter(world, entity);
        }
    }

    pub use crate::ui::construction::{
        AnimatedFieldProperty, ApplyAnimatedField, ApplyPlainField, CompleteComponent,
        ComponentRequirements, ConvertField, DirectFieldProperty, FieldProperty, FieldValue,
        ForwardProp, KeepField, apply_component_field, component_event, component_type,
        init_grid_container, init_scroll_container,
    };
    pub use crate::ui::property::constraints::{
        Constrained, ConstrainedField, Request, finish_properties, finish_since,
        property_checkpoint,
    };
    pub use crate::ui::widgets::page_view::{
        PageWidget, insert_page_widget, set_page_of, set_transition_of,
    };
    pub fn despawn_subtree(world: &mut crate::ecs::World, entity: crate::ecs::Entity) {
        crate::ui::despawn_subtree(world, entity);
    }

    pub fn with_world<R>(f: impl FnOnce(&mut crate::ecs::World) -> R) -> Option<R> {
        crate::core::reactive::with_world(f)
    }

    pub fn with_world_scope<R>(world: &mut crate::ecs::World, f: impl FnOnce() -> R) -> R {
        crate::core::reactive::with_world_scope(world, f)
    }

    pub fn has_world_scope(world: &crate::ecs::World) -> bool {
        crate::core::reactive::has_world_scope(world)
    }

    pub fn new_scope(
        world: &mut crate::ecs::World,
        parent: crate::ecs::Entity,
    ) -> crate::ui::UiScope<'_> {
        crate::ui::UiScope::new(world, parent)
    }

    pub trait ScopeWorldAccess {
        fn __mirui_world(&mut self) -> &mut crate::ecs::World;
        fn __mirui_parent(&self) -> crate::ecs::Entity;
    }

    impl ScopeWorldAccess for crate::ui::UiScope<'_> {
        fn __mirui_world(&mut self) -> &mut crate::ecs::World {
            self.world_mut()
        }
        fn __mirui_parent(&self) -> crate::ecs::Entity {
            self.parent()
        }
    }

    pub use crate::anim::MotionComponent;
    pub use crate::anim::generated::{MotionFrame, step_motion};
    pub use crate::core::log::generated::{log, log_enabled};
    pub use crate::core::model::{BindingOwner, ModelOwnerError};
    pub use crate::core::reactive::{
        BindingRole, OwnedEffects, effect_with_role, with_owned_effects,
    };
    pub use crate::core::timer::generated::{
        TimerSchedule, bound_timer, dynamic_world_timer, require_timer_model, reschedule_timer,
        static_timer,
    };
    pub use crate::ecs::commands::{CommandCommitError, CommandError, DeferredCommands};
    pub use crate::ecs::query::system::QueryReadScope;
    pub use crate::ecs::query::system::{
        ComponentDriver, EntityItem, OptionalRead, Read, With, Without, Write,
    };
    pub use crate::ecs::system::access::{AccessError, SystemAccess};
    pub use crate::ecs::system::generated::{
        bound_deferred_system, bound_system, deferred_system, dynamic_deferred_system,
        require_same_owner, static_system, with_metadata,
    };
    pub use crate::ecs::system::param::{
        OptionalRes, QueryParam, Res, ResMut, SystemParam, fetch_system_params,
    };
    pub use crate::input::event::binding::{
        EntityEventBindings, EntityInstallRoute, EventBinding, install_app_event,
        install_app_event_tracked, install_entity_event, remove_event_listener,
    };
    pub use crate::input::event::callback::{
        AppContext, CallbackContext, CallbackInvocation, EntityContext, EventCallback, NodeContext,
        PreparationError, PreparedEvent, deferred_event_callback, event_callback,
    };
    pub use crate::input::event::emission::{flush_notifications, prepare_notifications};
    pub use crate::input::event::listeners::{
        EventListeners, ListenerCapacity, ListenerDecision, ListenerError, ListenerId,
        ListenerSelector, ListenerSnapshot, ListenerTarget,
    };
    pub use crate::input::event::notification::{
        Notification, NotificationCapacity, NotificationError, NotificationFlushError,
        NotificationQueue,
    };
    pub use crate::input::event::runtime::{RuntimeInstallError, RuntimeRunError};
    pub use crate::input::event::view_attach::{AttachDefinition, PreparedAttach, prepare_attach};
    pub use crate::input::event::view_input::{PreparedInputs, prepare_inputs};
    pub use crate::ui::bindings::widget_binding::{PreparedWidgetEffect, prepare_widget_effect};
    pub use crate::ui::builder::WidgetBuilder;
    pub use crate::ui::construction::{ReservedWidget, finish_widget_static};
    pub use crate::ui::defaults::{
        DefaultStyle, Mount, Selector, Unlisted, claim_fields, component_rule, declare, initialize,
        outputs, requirements, select,
    };
    /// Widget construction steps over the widget entity.
    pub mod widget {
        pub use crate::ui::construction::widget::{
            TextValue, insert_bounded_label, insert_bounded_text, insert_label, insert_text,
            insert_text_paragraph,
        };
        pub use crate::ui::widget_steps::{
            bg_color, border, border_color, border_radius, border_width, build_reserved,
            clip_children, find_by_id, font, font_size, insert_path, insert_static_path, layout,
            outline, outline_color, outline_width, text_color, text_path,
        };
    }
    pub use crate::ui::delivery::{
        dispatch_gesture as dispatch_entity_gesture, flush as flush_entity_events,
    };
    pub use crate::ui::layout_binding::LayoutBinding;
    pub use crate::ui::recipe::PropertyBindings;
    pub use crate::ui::view::generated::{
        ViewDescriptor, ViewObservationBindings, assemble_view, report_query_reads,
    };
    pub use ::core::cell::{Cell as __Cell, RefCell as __RefCell};
    pub use alloc::borrow::Cow as __Cow;
    pub use alloc::rc::{Rc as __Rc, Weak as __Weak};
    pub use alloc::vec::Vec as __Vec;
}

#[cfg(feature = "gallery")]
pub mod gallery;

pub use mirui_macros::{
    animate, com, component, compose, event, install, model, module, path, preview, resource,
    scene, style, system, timer, trace_fn, trace_span, ui, view,
};

/// Glob-imports the types and macros nearly every application file
/// needs. Default prelude — `use mirui::prelude::*;`.
///
/// Sub-preludes for less common surfaces:
///
/// - [`prelude::plugin`] for writing custom [`Plugin`][app::plugin::Plugin]s
/// - [`prelude::backend`] for picking / wiring a [`Surface`][surface::Surface]
/// - [`prelude::draw`] for emitting [`DrawCommand`][render::DrawCommand]s
///   from a custom widget view
pub mod prelude {
    pub use crate::anim::{
        Animatable, AnimatedValue, BOUNCY, INTERACTIVE, MotionPolicy, Presence, PresencePhase,
        SMOOTH, SNAPPY, Transition, with_transition, without_animation,
    };
    pub use crate::app::plugin::Plugin;
    pub use crate::app::plugins::{
        ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin,
        KeymapState, KeymapTriggered,
    };
    pub use crate::app::power::{KeepAwake, PowerLevel, PowerLevelSignal, PowerPolicy};
    pub use crate::app::{
        App, AppBuilder, AppConfig, AppConfigError, AppLayer, DefaultRenderer, EventCapacity,
        EventCapacityError, FpsLimit, PluginContext, ProjectiveFallbackSurface, RendererFactory,
        RootBuilder, Runner, Setup, StepOutcome,
    };
    #[cfg(feature = "audio")]
    pub use crate::audio::{AudioHandle, AudioOutputState, AudioState, AudioStateSignal, MixBus};
    pub use crate::core::cache::MaxSize;
    #[cfg(feature = "persistence")]
    pub use crate::core::persistence::{
        Persistence, PersistenceError, PersistenceHandle, PersistenceStatus,
    };
    pub use crate::core::reactive::{Computed, Effect, Signal};
    #[cfg(feature = "std")]
    pub use crate::core::storage::{
        FileStorage, FileStorageOpen, FileStorageOptions, QuarantinedStore,
    };
    pub use crate::core::storage::{SharedStorage, Storage, StorageError};
    pub use crate::ecs::{
        CommandCapacity, Component, Entity, FixedTimestep, IntoBundle, MonoClock,
    };
    pub use crate::input::event::KeyboardState;
    pub use crate::input::event::contract::{Event, EventKey};
    pub use crate::input::event::drag_drop::{
        ActiveDrag, DragDropSignal, DragDropState, DragEnter, DragLeave, DragOver, Draggable,
        DropSelectors, DropTarget, Dropped,
    };
    pub use crate::input::event::focus::{
        FocusChanged, FocusDirection, FocusScope, FocusSelectors, FocusState, Focusable,
        InitialFocus, PointerFocus,
    };
    pub use crate::input::event::gesture::{
        DragCancel, DragEnd, DragMove, DragStart, GestureSelectors, LongPress, Pinch, Rotate, Tap,
    };
    pub use crate::input::event::hover::{HoverChanged, HoverSelectors};
    #[cfg(feature = "std")]
    pub use crate::input::event::input::{
        ExternalFile, FileDropped, FileHoverCancelled, FileHovered,
    };
    pub use crate::input::event::input::{
        InputSelectors, Key, KeyModifiers, Magnify, PhysicalKey, PointerButton, PointerCancel,
        PointerDown, PointerKind, PointerMove, PointerUp, Rotary, TextCommitted, Wheel,
    };
    pub use crate::input::event::layout::{LayoutSelectors, LayoutSize, SizeChanged};
    pub use crate::input::event::lifecycle::{
        DisplayRotationChanged, HostFocusChanged, HostInteraction, HostVisibilityChanged,
        MemoryWarning, PowerLevelChanged, Quit, Resumed, SafeAreaChanged, ScreenRadiusChanged,
        Started, Suspended, ViewportChanged,
    };
    pub use crate::input::event::press::{
        PressCancelReason, PressCancelled, PressSelectors, Pressed, Released,
    };
    pub use crate::input::event::scroll::{
        ScrollChanged, ScrollEndReason, ScrollEnded, ScrollSelectors, ScrollStarted,
    };
    pub use crate::input::event::sim::{SimAction, SimAnchor, SimTimeline};
    #[cfg(feature = "gamepad")]
    pub use crate::input::gamepad::{GamepadButton, GamepadState, Gamepads, Stick};
    pub use crate::preview::{PreviewApp, PreviewSpec};
    pub use crate::render::font::{Font, FontManager, FontToken};
    pub use crate::render::path::{Path, PathId};
    pub use crate::render::{GlyphStyle, GlyphUnderline, UnderlineStyle};
    pub use crate::render::{ImageMode, NineSlice, SwQuality, SwRasterizer};
    pub use crate::surface::band::BandSurface;
    pub use crate::surface::framebuf::FramebufSurface;
    pub use crate::surface::{
        CursorIcon, DisplayContour, DisplayRotation, DisplayRotationControl, DisplayRotationError,
        DisplayRotationHost, DisplayRotationRequest, DisplayRotationSignal, DisplayRotationState,
        HostCapabilities, InputDeviceKind, InputDeviceSignal, PowerControl, PowerError, PowerHost,
        PowerRequest, PowerState, PresentFilter, PresentationOptions, PresentationSurfaceBuilder,
        SafeAreaInsets, SafeAreaSignal, ScalePolicy, ScreenInsetsSignal, ScreenRadiusSignal,
        Surface, VirtualFit, WindowChromeInsets, WindowChromeInsetsSignal,
    };
    #[cfg(any(
        all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
        all(feature = "nuttx", target_os = "nuttx"),
    ))]
    pub use crate::surface::{DisplayDeviceBuilder, DisplayDeviceOptions};
    #[cfg(feature = "std")]
    pub use crate::surface::{
        Msaa, MsaaSurfaceBuilder, ResizeEdge, VsyncSurfaceBuilder, WakeLockSurfaceBuilder,
        WindowChrome, WindowControl, WindowMode, WindowModeControl, WindowOptions, WindowState,
        WindowSurfaceBuilder,
    };
    pub use crate::text::{
        PathCaretHit, PathDirection, PathSelectionRibbon, PathTextGeometryError, TextEngine,
        TextGeometry, TextGeometryRead, TextLayoutCapacity, TextLayoutLimits, TextPath,
    };
    pub use crate::types::{Color, Dimension, DimensionExt, Fixed, PhysicalRect, Point, Rect};
    pub use crate::ui::icons::*;
    pub use crate::ui::layout::{
        AlignItems, AspectRatio, FlexDirection, FlexWrap, GridColumns, GridConfig, GridItem,
        JustifyContent, LayoutStyle, Padding, Position, Track,
    };
    pub use crate::ui::text_input::{
        CompositionEndReason, CompositionEnded, CompositionStarted, CompositionUpdated,
        CursorShape, InputMethod, TextInputCaret, TextInputChanged, TextInputMode,
        TextInputSession, TextInputState,
    };
    pub use crate::ui::theme::{
        ColorScheme, ColorToken, Theme, ThemeCatalog, ThemeError, ThemeId, ThemeInfo, ThemeSource,
        ThemedColor,
    };
    pub use crate::ui::widgets::{
        AnchorTarget, CodeDiagnostic, CodeEditor, CodeEditorCommand, CodeEditorConfig, CodeWrap,
        ColorPicker, ColorPickerChanged, ColorPickerClosed, ColorPickerMode, ColorPickerOpened,
        ColumnWidth, ContextMenu, ContextMenuClosed, ContextMenuItem, ContextMenuOpened,
        ContextMenuSelected, ContextMenuSelectors, CreateRow, DiagnosticSeverity, Dialog,
        DialogDismissReason, DialogDismissed, Disclosure, DisclosureToggled, DismissPolicy,
        DismissReason, Divider, DividerOrientation, EditorInputMode, FloatingPanel,
        FloatingPanelClosed, FloatingPanelMoved, Grid, GutterConfig, GutterMark, GutterMarkKind,
        HelpBar, HelpHint, Hsva, LineNumberMode, ListActivated, ListActiveChanged, ListKey,
        ListSelection, ListSelectionChanged, ListSelectionSelectors, NumberInput,
        NumberInputCancelled, NumberInputChanged, NumberInputCommitted, PickerFilter, Placement,
        Popover, PopoverDismissed, PopoverSelectors, Scrollbar, ScrollbarAxes, ScrollbarAxis,
        ScrollbarPlacement, ScrollbarVisibility, Select, SelectChanged, SelectClosed, SelectOpened,
        SelectOption, SelectionMode, SortChanged, Spinner, SplitDirection, SplitPane,
        SplitRatioChanged, SyntaxLanguage, Table, TableColumn, TableSort, ToastQueue, ToastTone,
        Tooltip, TooltipState, TreeCollapseRequested, TreeExpandRequested, TreeGuides,
        TreeNavigation, TreeNavigationSelectors, TreeNodeId, TreeProjection, TreeRow, TreeSource,
    };
    pub use crate::ui::{
        ClassList, ConcentricRadius, ContourAxis, FollowContour, FontSize, HitTarget, HoverCursor,
        IgnoreSafeArea, InteractionFeedback, IntrinsicSizeCtx, NodeOpacity, Outline, Prop,
        SafeAreaMode, SafeAreaPadding, Style, StylePreset, StyleSheet, StyleSheetPlugin,
        SuppressFocusRing, Widget, WidgetMut, WindowDragRegion, property,
    };

    pub use mirui_macros::{
        animate, com, component, compose, event, install, model, path, preview, scene, style,
        system, timer, trace_fn, trace_span, ui, view,
    };

    /// Surface integration — picking and wiring a backend.
    pub mod backend {
        pub use crate::app::RendererFactory;
        pub use crate::core::cache::CacheInspect;
        pub use crate::render::factory::{
            ActiveFlush, DefaultRenderer, PresentError, PresentTimings, ProjectiveFallbackSurface,
            SwBandRendererFactory,
        };
        pub use crate::render::texture::{
            AlphaMode, ColorFormat, IndexedFormat, IndexedPalette, Texture, TexturePixels,
            TexturePixelsMut,
        };
        pub use crate::render::{
            NoopBlitter, PixelBlitter, RenderError, SwQuality, SwRasterizer, SwRendererFactory,
        };
        pub use crate::surface::band::BandSurface;
        pub use crate::surface::framebuf::{FramebufError, FramebufSurface};
        pub use crate::surface::transport::{PixelTransport, TransferFrame};
        pub use crate::surface::{
            BackbufferPersistence, BandAccess, BandBuffer, DisplayInfo, FramebufferAccess,
            InputEvent, RedrawStrategy, Surface,
        };
    }

    /// Plugin authorship — writing a custom `Plugin` impl.
    pub mod plugin {
        pub use crate::app::plugin::{Plugin, PluginContext};
        #[cfg(feature = "audio")]
        pub use crate::app::plugins::AudioPlugin;
        #[cfg(feature = "gamepad")]
        pub use crate::app::plugins::GamepadPlugin;
        pub use crate::app::plugins::{
            ArrowFocus, AutoSuspendPlugin, FpsSummaryPlugin, InputFeedbackPlugin,
            KeyboardFocusPlugin, KeymapPlugin,
        };
        pub use crate::core::perf;
        #[cfg(feature = "persistence")]
        pub use crate::core::persistence::PersistencePlugin;
        pub use crate::ecs::{FrameStats, FrameTimings, System, SystemScheduler, SystemSlot};
    }

    /// Custom widget / view authorship — emitting `DrawCommand`s.
    pub mod draw {
        pub use crate::render::path::Path;
        pub use crate::render::{CompositeMode, DrawCommand, FillRule, ImageMode, NineSlice};
        pub use crate::ui::view::{BlitOptions, PaintCtx, PaintPhase, ViewInvalidation};
    }
}
