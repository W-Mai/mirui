mod config;
pub use config::{AppBuilder, AppConfig, AppConfigError};
#[doc(hidden)]
pub use config::{
    ExplicitFonts, ExplicitRenderer, ResolveFonts, ResolveRenderer, UseDefaultFonts,
    UseDefaultRenderer,
};
mod frame;
pub(crate) mod frame_rate;
pub use frame_rate::FpsLimit;
#[cfg(feature = "diagnostics")]
pub mod diagnostics;
pub mod lifecycle;
#[cfg(all(feature = "wgpu", any(target_os = "android", target_os = "ios")))]
pub(crate) mod mobile_host;
mod model;
pub mod plugin;
pub mod plugins;
pub mod power;
mod runner;
mod timing;
#[cfg(feature = "diagnostics")]
pub use diagnostics::DiagnosticsSnapshot;

pub use power::{KeepAwake, PowerLevel, PowerLevelSignal, PowerPolicy};

pub use crate::surface::RenderViewport;
pub use crate::ui::layers::AppLayer;
pub(crate) use crate::ui::layers::AppLayers;

#[cfg(test)]
use crate::ecs::{FrameOperation, FramePhase, TimingOutcome};
use frame::clone_texture_owned;
pub use model::ModelBuilder;
pub use runner::{Runner, StepOutcome};

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::app::plugin::Plugin;
use crate::ecs::{Entity, System, SystemScheduler, World};
use crate::input::event::PointerCursor;
use crate::input::event::focus::FocusState;
use crate::input::event::gesture::GestureSystem;
use crate::input::event::multi_tap::MultiTapTracker;
#[cfg(test)]
use crate::render::renderer::Renderer;
#[cfg(test)]
use crate::surface::FramebufferAccess;
use crate::surface::{InputEvent, Surface};
use crate::text::TextGeometry;
use crate::types::PhysicalRect;
#[cfg(test)]
use crate::types::Rect;
use crate::ui::dirty::DirtyRegions;
use crate::ui::offscreen::WidgetTexture;
use crate::ui::outputs::Outputs;
use crate::ui::render_system;
use crate::ui::view::{View, ViewRegistry};
use crate::ui::{Theme, ThemeCatalog, ThemeError, ThemeSource};

pub use crate::input::event::{EventCapacity, EventCapacityError};
pub use crate::render::factory::{
    DefaultRenderer, ProjectiveFallbackSurface, RendererFactory, SwBandRendererFactory,
    SwRendererFactory,
};
pub use plugin::PluginContext;

#[derive(Default)]
struct DefaultSystems {
    enabled: bool,
    scroll_inertia: bool,
    property_animations: bool,
}

impl DefaultSystems {
    // The View and the application's default systems can arrive in either order.
    fn install_scroll(&mut self, world: &World, systems: &mut SystemScheduler) {
        if self.enabled
            && !self.scroll_inertia
            && let Some(drag) = world.resource::<crate::input::event::scroll::ScrollDragState>()
        {
            systems.add((drag.driver.inertia)());
            self.scroll_inertia = true;
        }
    }

    fn install_animations(&mut self, world: &World, systems: &mut SystemScheduler) {
        if self.enabled
            && !self.property_animations
            && let Some(make_system) = world
                .resource::<crate::anim::PropertyAnimationPool>()
                .and_then(crate::anim::PropertyAnimationPool::system_factory)
        {
            systems.add(make_system());
            self.property_animations = true;
        }
    }
}

/// Registration scope for an application installer.
pub struct Setup<'a> {
    world: &'a mut World,
    systems: &'a mut SystemScheduler,
    defaults: &'a mut DefaultSystems,
}

impl Setup<'_> {
    #[doc(hidden)]
    pub fn __mirui_world(&mut self) -> &mut World {
        self.world
    }

    #[doc(hidden)]
    pub fn __mirui_systems(&mut self) -> &mut SystemScheduler {
        self.systems
    }

    #[doc(hidden)]
    pub fn __add_managed_system(&mut self, system: System) -> crate::ecs::SystemId {
        system.assert_owner(self.world);
        self.systems.add_with_id(system)
    }

    #[doc(hidden)]
    pub fn __assert_binding<T: crate::core::model::SharedValue>(&mut self, value: &T) {
        let _owner = crate::core::reactive::OwnerGuard::enter(self.world);
        value.assert_registered_owner();
    }

    pub fn add_system(&mut self, system: System) -> &mut Self {
        system.assert_owner(self.world);
        self.systems.add(system);
        self
    }

    /// Install a generated timer and return its callback entity.
    pub fn add_timer(&mut self, timer: crate::core::timer::Timer) -> Entity {
        crate::core::timer::install(self.world, timer)
    }

    /// Register one widget kind (built-in or user-defined).
    ///
    /// Contributed systems are installed in the App scheduler. Register a kind once and include its model-bound systems in the same list; repeated registration adds another descriptor and another set of systems.
    pub fn with_widget<S>(&mut self, view: View<S>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        view.setup(self.world);
        self.defaults.install_scroll(self.world, self.systems);
        let view = view.install(|system| {
            self.add_system(system);
        });
        if let Some(reg) = self.world.resource_mut::<ViewRegistry>() {
            reg.insert(view);
        }
        self
    }

    /// Register widget kinds with the same system-source type; also accepts a `ViewRegistry`.
    ///
    /// Chain [`Self::with_widget`] calls when system arrays have different lengths or source types.
    pub fn with_widgets<S>(&mut self, views: impl IntoIterator<Item = View<S>>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        for view in views {
            self.with_widget(view);
        }
        self
    }

    /// Install the application's style sheet.
    pub fn with_style_sheet(&mut self, sheet: crate::ui::StyleSheet) -> &mut Self {
        crate::ui::StyleSheetPlugin::from_sheet(sheet).install(self.world);
        self
    }
}

/// The first bounded text error attached to the current root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextContentFailure {
    pub entity: Entity,
    pub error: crate::ui::widgets::text::TextContentError,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TextLayoutReservation {
    Unspecified,
    Pending(crate::text::TextLayoutCapacity),
    Prepared,
    Absolute,
}

pub(super) fn hidden_root_clear_color(world: &World, root: Entity) -> crate::types::Color {
    let theme = world
        .resource::<Theme>()
        .expect("App always owns an active Theme");
    let transparent_root =
        world
            .get::<crate::ui::Style>(root)
            .is_some_and(|style| match style.bg_color {
                None => true,
                Some(bg) => bg.resolve(theme).a == 0,
            });
    if transparent_root {
        crate::types::Color::rgba(0, 0, 0, 0)
    } else {
        theme.resolve(crate::ui::theme::ColorToken::Surface)
    }
}

pub(super) fn multi_layer_clear_color(world: &World, layers: &AppLayers) -> crate::types::Color {
    if layers.active_count() < 2 {
        return crate::types::Color::rgba(0, 0, 0, 0);
    }
    let Some(main) = layers.get(AppLayer::Main) else {
        return crate::types::Color::rgba(0, 0, 0, 0);
    };
    if !crate::ui::branch::is_effectively_hidden(world, main) {
        return crate::types::Color::rgba(0, 0, 0, 0);
    }
    hidden_root_clear_color(world, main)
}

/// Main application entry point — ties World + Surface + Renderer factory together
pub struct App<B: Surface, F = SwRendererFactory> {
    pub world: World,
    defaults: DefaultSystems,
    sim_timeline_registered: bool,
    pub backend: B,
    pub factory: F,
    layers: AppLayers,
    widget_root_box: Option<Box<crate::ui::WidgetRoot>>,
    pub systems: SystemScheduler,
    plugins: Vec<Box<dyn Plugin>>,
    #[cfg(feature = "perf")]
    pub perf: Option<crate::render::PerfCtx>,
    dirty_plan: DirtyRegions,
    paint_scratch: render_system::PaintWalkScratch,
    prev_frame_dirty: crate::ui::dirty::RegionSet<{ render_system::DIRTY_PLAN_RECT_CAPACITY }>,
    prev_frame_shifts: frame::DoubleBufShifts,
    prev_frame_full: bool,
    timing: timing::OperationTiming,
    needs_full_redraw: bool,
    resource_wait_revision: Option<(u64, u64, u64)>,
    painted_root_hidden: bool,
    power_level: PowerLevel,
    last_activity_ns: u64,
    suppressed_wake_pointer: Option<u8>,
    started: bool,
    host_focus: Option<bool>,
    host_visibility: Option<bool>,
    quitting: bool,
    text_layout_started: bool,
    dirty_reserved_slots: u32,
    dirty_reserved_live_entities: usize,
    text_layout_reservation: TextLayoutReservation,
    text_layout_preparation_error: Option<crate::text::TextLayoutError>,
    text_raster_scratch_extent: Option<(u16, u16)>,
    text_raster_scratch_preparation_error: Option<crate::render::RenderError>,
}

impl<B: DefaultRenderer> App<B, B::Factory> {
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn new(backend: B) -> Self {
        App::builder(backend).build()
    }
}

pub type HeadlessFlush = fn(&[u8], PhysicalRect);

impl App<crate::surface::framebuf::FramebufSurface<HeadlessFlush>, SwRendererFactory> {
    /// In-memory `App` for tests and snapshots. Installs standard default systems
    /// without a wall clock (fixed 16 ms steps per `tick`, or explicit timestamps
    /// once `advance_ms` / `advance_clock_ns` is called).
    pub fn headless(width: u16, height: u16) -> Self {
        Self::builder(crate::surface::framebuf::FramebufSurface::headless(
            width, height,
        ))
        .without_clock()
        .build()
    }

    /// Resize the headless framebuffer and synchronize viewport geometry.
    pub fn resize(&mut self, width: u16, height: u16) -> &mut Self {
        self.backend.resize(width, height);
        let viewport = self.backend.viewport();
        self.sync_surface_geometry(viewport);
        self
    }
}

/// Default-sink lookup table. First matching row wins; the three
/// `not(...)` guards below make the rows mutually exclusive at
/// compile time. `None` means the user disabled every default-sink
/// feature and is expected to call [`App::with_log`] themselves.
///
///   wasm  →  `WebConsoleSink`
///   nuttx →  `NuttxSyslogSink`  (stderr would block on /dev/console)
///   std   →  `StderrSink`
#[cfg(feature = "std")]
fn default_log_sink() -> Option<alloc::boxed::Box<dyn crate::core::log::Sink>> {
    #[cfg(all(feature = "log-web-console", target_arch = "wasm32"))]
    {
        return Some(alloc::boxed::Box::new(
            crate::core::log::sinks::WebConsoleSink::new(),
        ));
    }
    #[cfg(all(
        feature = "log-nuttx-syslog",
        target_os = "nuttx",
        not(target_arch = "wasm32"),
    ))]
    {
        return Some(alloc::boxed::Box::new(
            crate::core::log::sinks::NuttxSyslogSink::info(),
        ));
    }
    #[cfg(all(
        feature = "log-stderr",
        not(target_os = "nuttx"),
        not(target_arch = "wasm32"),
    ))]
    {
        return Some(alloc::boxed::Box::new(
            crate::core::log::sinks::StderrSink::info(),
        ));
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(feature = "std")]
fn install_default_log_sink_once() {
    use std::sync::OnceLock;
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        if let Some(sink) = default_log_sink() {
            crate::core::log::install_sink(sink);
        }
    });
}

impl<B: Surface, F: RendererFactory<B>> App<B, F> {
    /// Install a resource immediately in this application's World.
    ///
    /// Replaces the previous value of the same type. Callbacks borrow resources through `res!`; structural resource changes inside callbacks use deferred `commands!`.
    pub fn add_resource<T: 'static>(&mut self, value: T) -> &mut Self {
        self.world.insert_resource(value);
        self
    }

    /// Release retained ECS component-storage capacity (explicit opt-in).
    ///
    /// Delegates to [`World::shrink_all_storages`] and immediately re-applies
    /// [`Dirty`][crate::ui::dirty::Dirty] / [`VisualDirty`][crate::ui::dirty::VisualDirty]
    /// reservations for the current live entity count so subsequent frames
    /// keep mirui's steady-state zero-allocation guarantee. Intended to be
    /// called once at idle after major scene transitions; mirui never shrinks
    /// storages automatically on despawn or page changes.
    pub fn shrink_storages(&mut self) {
        self.world.shrink_all_storages();
        self.dirty_reserved_slots = 0;
        self.dirty_reserved_live_entities = 0;
        self.prepare_dirty_storage();
    }

    /// Prepare an independent Model. Call `finish()` to register it and obtain its shared handle; dropping the builder performs no registration or IO.
    pub fn add_model<M: crate::core::model::Model>(&mut self, value: M) -> ModelBuilder<'_, M> {
        ModelBuilder::new(&mut self.world, value)
    }

    /// Returns the host singleton handle for `M`, if a singleton model of type `M` has been registered.
    pub fn singleton_model<M: crate::core::model::Model>(&self) -> Option<M::Handle> {
        self.world
            .resource::<crate::core::model::HostSingletonModel<M>>()
            .map(|entry| entry.handle().clone())
    }

    /// Access synchronous persistence operations. Install `PersistencePlugin` before registering persistent Models.
    #[cfg(feature = "persistence")]
    pub fn persistence(&mut self) -> crate::core::persistence::Persistence<'_> {
        crate::core::persistence::Persistence::new(&mut self.world)
    }

    /// Returns a clonable handle to the installed persistence service, if any.
    #[cfg(feature = "persistence")]
    pub fn persistence_handle(&self) -> Option<crate::core::persistence::PersistenceHandle> {
        self.world
            .resource::<crate::core::persistence::PersistenceHandle>()
            .cloned()
    }

    pub(crate) fn text_input_unavailable(&self) -> u8 {
        u8::from(self.host_focus == Some(false))
            | (u8::from(self.host_visibility == Some(false)) << 1)
            | (u8::from(self.is_suspended()) << 2)
    }

    /// Replace the App's input method. Invalid registrations leave the current provider installed.
    pub fn with_input_method<C: crate::ui::text_input::InputMethodCallbacks>(
        &mut self,
        method: crate::ui::text_input::InputMethod<C>,
    ) -> &mut Self {
        let unavailable = self.text_input_unavailable();
        if let Err(error) =
            crate::ui::text_input::install_input_method(&mut self.world, method, unavailable)
        {
            crate::warn!(target: "mirui::input", "input-method registration rejected: {:?}", error);
        }
        self
    }

    /// Install an App lifecycle or input-fallback callback in declaration order. Rejected bindings log a warning without failing application construction.
    pub fn on_event<E>(
        &mut self,
        key: crate::input::event::contract::EventKey<E>,
        callback: crate::input::event::callback::EventCallback<
            E,
            crate::input::event::callback::AppContext,
        >,
    ) -> &mut Self
    where
        E: crate::input::event::contract::Event<Options = ()>,
        E::Route: crate::input::event::contract::AppRoute,
        E::Source: crate::input::event::contract::AppEventSource,
        <E::Route as crate::input::event::contract::EventRoute>::Decision:
            crate::input::event::listeners::ListenerDecision,
    {
        if let Err(error) =
            crate::input::event::runtime::install_app(&mut self.world, key, callback)
        {
            crate::warn!(target: "mirui::event::install", "App event binding skipped: {:?}", error);
        }
        self
    }

    /// Replace the active [`Theme`], locking it until another theme is selected.
    pub fn with_theme(&mut self, theme: Theme) -> &mut Self {
        crate::ui::theme::set_theme(&mut self.world, theme)
            .expect("an owned theme is always accepted");
        self.sync_window_theme();
        self
    }

    /// Replace the running app's font manager and invalidate Text and TextInput layouts.
    /// Use [`AppBuilder::fonts`] for the initial manager. Editing an installed
    /// manager directly does not automatically schedule layout or drawing.
    pub fn set_fonts(&mut self, fonts: crate::render::font::FontManager) -> &mut Self {
        self.world.insert_resource(fonts);
        self.world
            .invalidate_query_dependency::<crate::text::TextLayoutHandle>();
        self.world
            .invalidate_query_dependency::<crate::ui::widgets::text_editing::geometry::TextEditingLayoutHandle>();
        self
    }

    /// Reconfigure a running app's text cache and invalidate cached layouts.
    ///
    /// A bounded reservation is preserved and cannot be changed once used.
    /// Failure leaves the existing cache and pending tree requirements intact.
    /// After a failed tree reservation, increase the byte limit here and call
    /// [`Self::prepare_text_layout`] again. Set startup limits with
    /// [`AppConfig::text_layout_limits`].
    pub fn set_text_layout_limits(
        &mut self,
        limits: crate::text::TextLayoutLimits,
    ) -> Result<(), crate::text::TextLayoutError> {
        let (bounded, engine) = {
            let resource = self
                .world
                .resource::<Outputs<TextGeometry>>()
                .expect("the app owns a text-layout cache");
            let storage = resource.storage();
            let cache = &storage.layouts;
            if cache.is_in_use()
                && (cache.bounded_capacity().is_some()
                    || matches!(
                        self.text_layout_reservation,
                        TextLayoutReservation::Pending(_)
                    ))
            {
                return Err(crate::text::TextLayoutError::InUse);
            }
            (cache.bounded_capacity(), cache.engine())
        };
        let cache = if let Some(capacity) = bounded {
            crate::text::layout::TextLayoutCache::try_new_bounded(limits, capacity, engine)?
        } else {
            crate::text::layout::TextLayoutCache::new(limits, engine)
        };
        self.world
            .resource::<Outputs<TextGeometry>>()
            .expect("the app owns a text-layout cache")
            .replace_text_layouts(cache);
        self.world
            .invalidate_query_dependency::<crate::text::TextLayoutHandle>();
        self.world
            .invalidate_query_dependency::<crate::ui::widgets::text_editing::geometry::TextEditingLayoutHandle>();
        Ok(())
    }

    /// Add one tree's text storage requirement before the first layout pass.
    /// The cache is reserved once by [`Self::prepare_text_layout`].
    pub fn require_text_layout_capacity(
        &mut self,
        capacity: crate::text::TextLayoutCapacity,
    ) -> Result<&mut Self, crate::text::TextLayoutError> {
        if self.text_layout_started {
            return Err(crate::text::TextLayoutError::InUse);
        }
        let resource = self
            .world
            .resource::<Outputs<TextGeometry>>()
            .expect("the app owns a text-layout cache");
        if resource.storage().layouts.is_in_use() {
            return Err(crate::text::TextLayoutError::InUse);
        }
        let combined = match self.text_layout_reservation {
            TextLayoutReservation::Unspecified => capacity,
            TextLayoutReservation::Pending(current) => current
                .checked_add(capacity)
                .ok_or(crate::text::TextLayoutError::DimensionOverflow)?,
            TextLayoutReservation::Prepared => return Err(crate::text::TextLayoutError::InUse),
            TextLayoutReservation::Absolute => {
                return Err(crate::text::TextLayoutError::ConfigurationConflict);
            }
        };
        self.text_layout_reservation = TextLayoutReservation::Pending(combined);
        Ok(self)
    }

    /// Request reusable raster storage for bounded text runs.
    /// Multiple requests retain the largest width and height independently.
    /// This is a performance hint; runs that exceed it use the normal cache.
    pub fn prefer_text_raster_scratch(
        &mut self,
        max_logical_width: u16,
        max_logical_height: u16,
    ) -> Result<&mut Self, crate::render::RenderError> {
        if max_logical_width == 0 || max_logical_height == 0 {
            return Err(crate::render::RenderError::InvalidGeometry);
        }
        let (width, height) = self.text_raster_scratch_extent.unwrap_or((0, 0));
        self.text_raster_scratch_extent =
            Some((width.max(max_logical_width), height.max(max_logical_height)));
        Ok(self)
    }

    fn prepare_text_raster_scratch(&mut self, viewport: &crate::types::Viewport) {
        let Some((width, height)) = self.text_raster_scratch_extent else {
            return;
        };
        let retained_runs = self
            .world
            .query::<crate::ui::widgets::Text>()
            .iter()
            .filter(|(_, text)| text.capacity().is_some())
            .count()
            .max(1);
        self.text_raster_scratch_preparation_error = self
            .factory
            .prepare_text_raster_scratch(viewport, width, height, retained_runs)
            .err();
    }

    /// Most recent optional raster-scratch preparation failure.
    /// Rendering continues through the existing glyph cache when preparation fails.
    pub const fn last_text_raster_scratch_preparation_error(
        &self,
    ) -> Option<crate::render::RenderError> {
        self.text_raster_scratch_preparation_error
    }

    /// Reserve all declared text storage atomically before entering layout.
    /// Failed reservations leave both the current cache and declarations intact.
    pub fn prepare_text_layout(&mut self) -> Result<&mut Self, crate::text::TextLayoutError> {
        let TextLayoutReservation::Pending(capacity) = self.text_layout_reservation else {
            crate::input::event::hit_test::set_preparation_blocked(&mut self.world, false);
            return Ok(self);
        };
        let (limits, engine) = {
            let resource = self
                .world
                .resource::<Outputs<TextGeometry>>()
                .expect("the app owns a text-layout cache");
            let storage = resource.storage();
            let cache = &storage.layouts;
            if cache.is_in_use() {
                let error = crate::text::TextLayoutError::InUse;
                self.text_layout_preparation_error = Some(error);
                drop(storage);
                crate::input::event::hit_test::set_preparation_blocked(&mut self.world, true);
                return Err(error);
            }
            (cache.limits(), cache.engine())
        };
        let cache =
            match crate::text::layout::TextLayoutCache::try_new_bounded(limits, capacity, engine) {
                Ok(cache) => cache,
                Err(error) => {
                    self.text_layout_preparation_error = Some(error);
                    crate::input::event::hit_test::set_preparation_blocked(&mut self.world, true);
                    return Err(error);
                }
            };
        self.world
            .resource::<Outputs<TextGeometry>>()
            .expect("the app owns a text-layout cache")
            .replace_text_layouts(cache);
        self.text_layout_reservation = TextLayoutReservation::Prepared;
        self.text_layout_preparation_error = None;
        crate::input::event::hit_test::set_preparation_blocked(&mut self.world, false);
        Ok(self)
    }

    /// Most recent App-wide text preparation failure, independent of text entities.
    pub const fn last_text_layout_preparation_error(&self) -> Option<crate::text::TextLayoutError> {
        self.text_layout_preparation_error
    }

    /// Last text preparation failure, if a layout pass has not since succeeded.
    pub fn last_text_layout_failure(&self) -> Option<crate::ui::render_system::TextLayoutFailure> {
        self.world
            .resource::<crate::ui::render_system::TextLayoutFailure>()
            .copied()
    }

    fn text_content_failure(&self, pending_initial_only: bool) -> Option<TextContentFailure> {
        let has_any = self.render_root().is_some();
        if !has_any {
            return None;
        }
        self.world
            .query::<crate::ui::widgets::Text>()
            .iter()
            .find_map(|(entity, text)| {
                if pending_initial_only && text.has_valid_content() {
                    return None;
                }
                let error = text.last_content_error()?;
                let belongs = self.active_layer_belongs(entity);
                belongs.then_some(TextContentFailure { entity, error })
            })
    }

    fn active_layer_belongs(&self, entity: Entity) -> bool {
        AppLayers::contains_entity(&self.world, entity)
    }

    pub(super) fn render_root(&self) -> Option<Entity> {
        self.layers.render_root()
    }

    fn sync_layer_resources(&mut self) {
        if let Some(main) = self.layers.get(AppLayer::Main) {
            if let Some(existing) = self.world.resource_mut::<crate::ui::WidgetRoot>() {
                existing.0 = main;
            } else if let Some(mut recycled) = self.widget_root_box.take() {
                recycled.0 = main;
                self.world.put_resource_box(recycled);
            } else {
                self.world.insert_resource(crate::ui::WidgetRoot(main));
            }
        } else if let Some(boxed) = self.world.take_resource_box::<crate::ui::WidgetRoot>() {
            self.widget_root_box = Some(boxed);
        }
        match self.layers.render_root() {
            Some(render_root) => {
                crate::input::event::sim::set_sim_root(&mut self.world, render_root);
            }
            None => {
                crate::input::event::sim::clear_sim_root(&mut self.world);
            }
        }
    }

    pub(super) fn invalidate_all_buffers(&mut self) {
        self.needs_full_redraw = true;
        self.prev_frame_dirty.clear();
        self.prev_frame_shifts.clear();
        self.prev_frame_full = true;
    }

    pub(super) fn prune_dead_layers(&mut self) {
        if self.layers.has_dead(&self.world) {
            self.layers.sync_stage(&mut self.world);
            self.sync_layer_resources();
            crate::input::event::hit_test::invalidate_hit_test_geometry(&mut self.world);
            self.invalidate_all_buffers();
        }
    }

    /// Inspect bounded text errors in the current UI tree without allocating.
    pub fn last_text_content_failure(&self) -> Option<TextContentFailure> {
        self.text_content_failure(true)
            .or_else(|| self.text_content_failure(false))
    }

    pub fn paths(&mut self) -> crate::text::PathAccess<'_> {
        self.world.paths()
    }

    pub fn viewport(&self) -> crate::types::Viewport {
        self.backend.viewport()
    }

    pub fn with_i18n(&mut self, i18n: crate::core::i18n::I18n) -> &mut Self {
        self.world.insert_resource(i18n);
        self
    }

    /// Update the active locale on the installed [`I18n`][crate::core::i18n::I18n] resource.
    pub fn set_locale(&mut self, locale: crate::core::i18n::Locale) -> &mut Self {
        if let Some(i18n) = self.world.resource::<crate::core::i18n::I18n>() {
            i18n.set_locale(locale);
        } else {
            self.world
                .insert_resource(crate::core::i18n::I18n::new(locale));
        }
        self
    }

    /// Look up a mounted widget by its declared `id: "..."`.
    pub fn find_by_id(&self, id: &str) -> Option<Entity> {
        self.world.find_by_id(id)
    }

    /// Read the most recently computed layout rectangle of `entity`.
    pub fn rect_of(&self, entity: Entity) -> Option<crate::types::Rect> {
        self.world
            .get::<crate::ui::ComputedRect>(entity)
            .map(|r| r.0)
    }

    /// Read the resolved text content of a `Text` widget, honoring active `I18n`.
    pub fn text_of(&self, entity: Entity) -> Option<alloc::borrow::Cow<'_, str>> {
        let text = self.world.get::<crate::ui::widgets::Text>(entity)?;
        let i18n = self.world.resource::<crate::core::i18n::I18n>();
        Some(text.resolve(i18n))
    }

    /// Appends a sink to the global log registry — multiple calls
    /// fan out, never replace.
    pub fn with_log(&mut self, sink: impl crate::core::log::Sink + 'static) -> &mut Self {
        crate::core::log::install_sink(alloc::boxed::Box::new(sink));
        self
    }

    /// Runtime counterpart to `with_theme`: switches themes (or [`ThemeSource::system`]),
    /// forces a full-tree repaint, and synchronizes native window chrome appearance.
    pub fn set_theme(&mut self, source: impl Into<ThemeSource>) -> Result<(), ThemeError> {
        crate::ui::theme::set_theme(&mut self.world, source)?;
        self.sync_window_theme();
        Ok(())
    }

    /// Last light/dark color scheme reported by the host surface, if available.
    pub fn system_color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        crate::ui::theme::system_color_scheme(&self.world)
    }

    pub fn register_theme(&mut self, theme: Theme) -> &mut Self {
        crate::ui::theme::register(&mut self.world, theme);
        self
    }

    pub fn themes(&self) -> &ThemeCatalog {
        self.world
            .resource::<ThemeCatalog>()
            .expect("App always owns a ThemeCatalog")
    }

    pub fn theme(&self) -> &Theme {
        self.world
            .resource::<Theme>()
            .expect("App always owns an active Theme")
    }

    pub fn edit_theme(&mut self, update: impl FnOnce(&mut Theme)) {
        let edited = crate::ui::theme::edit(&mut self.world, update);
        debug_assert!(edited, "App always owns an active Theme");
        self.sync_window_theme();
    }

    pub fn edit_theme_id(
        &mut self,
        id: impl Into<crate::ui::theme::ThemeId>,
        update: impl FnOnce(&mut Theme),
    ) -> Result<(), ThemeError> {
        crate::ui::theme::edit_registered(&mut self.world, id, update)?;
        self.sync_window_theme();
        Ok(())
    }

    /// Consume an independent completed output, retaining its pixel storage, geometry and original output-budget charge.
    ///
    /// Synchronizes lifecycle and output observations before checking availability. Returns `None` for missing or unavailable output, active consumers/history, a drawing batch or conflicting storage access. Backend validation failures propagate before storage is detached. This operation does not render. Call [`Self::render`] first to include newer application changes in the capture.
    ///
    /// The source's `OffscreenRender` remains application-controlled and later rendering can recreate its output. Native access follows its creating backend's lifetime and thread rules. The returned texture can be shared through a cache handle.
    pub fn take_widget_output(
        &mut self,
        entity: crate::ecs::Entity,
    ) -> Result<Option<crate::ui::WidgetTextureOwned>, crate::render::RenderError> {
        ViewRegistry::reconcile_observations(&mut self.world);
        if !self.world.is_alive(entity) {
            return Ok(None);
        }
        self.world
            .resource::<Outputs<WidgetTexture>>()
            .map_or(Ok(None), |outputs| outputs.take_texture(entity))
    }

    /// Copy the entity's completed output into an owned texture. Triggers a full-tree render if no completed output is available. Shared reads use [`Outputs<WidgetTexture>`].
    ///
    /// Returns `None` when the renderer cannot produce an offscreen texture or the output storage cannot fit it. Render failures are returned without exposing a partial snapshot.
    pub fn snapshot_widget(
        &mut self,
        entity: crate::ecs::Entity,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, crate::render::RenderError> {
        use crate::ui::OffscreenRender;

        if let Some(output) = self
            .world
            .resource::<Outputs<WidgetTexture>>()
            .and_then(|outputs| outputs.get(entity))
        {
            return clone_texture_owned(output.texture()).map(Some);
        }

        let already_requested = crate::ui::offscreen::config(&self.world, entity).is_some();
        if !already_requested {
            self.world.insert(entity, OffscreenRender::default());
        }

        let render_result = self.render();

        let result = self
            .world
            .resource::<Outputs<WidgetTexture>>()
            .and_then(|outputs| outputs.get(entity))
            .map(|output| clone_texture_owned(output.texture()))
            .transpose();

        if !already_requested {
            self.world.remove::<OffscreenRender>(entity);
            crate::ui::offscreen::reconcile_texture_outputs(&self.world);
        }

        render_result.and(result)
    }

    /// Run a group of registrations against this application.
    pub fn install(&mut self, setup: impl FnOnce(&mut Setup<'_>)) -> &mut Self {
        setup(&mut self.setup());
        self
    }

    fn setup(&mut self) -> Setup<'_> {
        Setup {
            world: &mut self.world,
            systems: &mut self.systems,
            defaults: &mut self.defaults,
        }
    }

    pub fn with_style_sheet(&mut self, sheet: crate::ui::StyleSheet) -> &mut Self {
        self.setup().with_style_sheet(sheet);
        self
    }

    /// Register a custom View or install a built-in with replacement systems
    /// before its first use. UI construction automatically requests built-ins.
    /// Explicit registrations always add a new descriptor and its systems.
    pub fn with_widget<S>(&mut self, view: View<S>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        self.setup().with_widget(view);
        self
    }

    pub fn with_widgets<S>(&mut self, views: impl IntoIterator<Item = View<S>>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        self.setup().with_widgets(views);
        self
    }

    pub fn set_motion_policy(&mut self, policy: crate::anim::MotionPolicy) -> &mut Self {
        if let Some(installed) = self.world.resource_mut::<crate::anim::MotionPolicy>() {
            *installed = policy;
        } else {
            self.world.insert_resource(policy);
        }
        if policy == crate::anim::MotionPolicy::Reduced {
            crate::anim::PropertyAnimationPool::snap_reduced(&mut self.world);
        }
        self
    }

    pub fn motion_policy(&self) -> crate::anim::MotionPolicy {
        self.world
            .resource::<crate::anim::MotionPolicy>()
            .copied()
            .unwrap_or_default()
    }

    /// Update the runtime frame-rate cap read by frame pacing.
    ///
    /// Accepts a non-zero FPS (`60`), `0` or `None` for unlimited, or an
    /// explicit [`FpsLimit`]. Updates the [`FpsLimit`] resource in place with
    /// zero heap allocations. On `no_std` targets, configure a delay function
    /// through [`AppBuilder::sleep`] for blocking pacing.
    pub fn set_max_fps(&mut self, limit: impl Into<FpsLimit>) -> &mut Self {
        frame_rate::set_limit(&mut self.world, limit.into());
        self
    }

    /// Current frame-rate cap in frames per second, or `None` when unlimited.
    pub fn max_fps(&self) -> Option<u32> {
        self.world.resource::<FpsLimit>().and_then(FpsLimit::fps)
    }

    fn install_view_systems(&mut self) {
        if let Some(registry) = self.world.resource_mut::<ViewRegistry>()
            && registry.install_pending(&mut self.systems)
        {
            self.defaults.install_scroll(&self.world, &mut self.systems);
        }
    }

    /// Enable the default systems once per app (animations, timers, delta-time,
    /// i18n, hover, press, and scroll inertia). Installed automatically unless
    /// [`AppBuilder::without_default_systems`] was called.
    pub fn enable_default_systems(&mut self) -> &mut Self {
        if self.defaults.enabled {
            return self;
        }
        self.defaults.enabled = true;
        self.defaults
            .install_animations(&self.world, &mut self.systems);
        self.add_system(crate::anim::sync_delta_time_ms::system());
        self.add_system(crate::core::timer::timer_system::system());
        self.add_system(crate::core::i18n::i18n_dirty_system::system());
        self.defaults.install_scroll(&self.world, &mut self.systems);
        self.add_system(crate::ui::state::hover_system::system());
        self.add_system(crate::ui::state::press_system::system());
        self.add_system(crate::ui::cursor::cursor_system::system());
        self
    }

    pub fn add_system(&mut self, system: System) -> &mut Self {
        self.setup().add_system(system);
        self
    }

    /// Install a generated timer and return its callback entity.
    pub fn add_timer(&mut self, timer: crate::core::timer::Timer) -> Entity {
        self.setup().add_timer(timer)
    }

    /// Register a plugin. Runs `plugin.build(ctx)` immediately, then stores
    /// the instance so later lifecycle hooks (pre/post_render, on_event,
    /// on_quit) can be dispatched to it.
    pub fn add_plugin<P: Plugin + 'static>(&mut self, plugin: P) -> &mut Self {
        self.install_boxed_plugin(Box::new(plugin));
        self
    }

    /// Borrow a backend-independent [`PluginContext`] for manual plugin setup or testing.
    pub fn plugin_context(&mut self) -> PluginContext<'_> {
        let viewport = self.backend.viewport();
        PluginContext::new(
            &mut self.world,
            &mut self.systems,
            &mut self.defaults,
            &mut self.timing,
            viewport,
        )
    }

    pub(super) fn install_boxed_plugin(&mut self, mut plugin: Box<dyn Plugin>) {
        let mut ctx = self.plugin_context();
        plugin.build(&mut ctx);
        self.plugins.push(plugin);
    }

    /// Return the shared audio controls when an audio output plugin is installed.
    #[cfg(feature = "audio")]
    pub fn audio(&self) -> Option<crate::audio::AudioHandle> {
        self.world.resource::<crate::audio::AudioHandle>().cloned()
    }

    /// Notify plugins that a platform host control received an explicit user
    /// interaction. This is separate from widget input dispatch so host UI
    /// controls can unlock platform services without triggering a demo.
    pub fn notify_host_interaction(&mut self) {
        for plugin in &mut self.plugins {
            plugin.on_host_interaction(&mut self.world);
        }
        self.notify_app(crate::input::event::lifecycle::HostInteraction);
    }

    /// Returns the runtime window-mode controller installed by the surface, if supported.
    #[cfg(feature = "std")]
    pub fn window_mode_control(&self) -> Option<crate::surface::WindowModeControl> {
        self.world
            .resource::<crate::surface::WindowModeControl>()
            .cloned()
    }

    /// Returns the unified desktop window controller installed by the surface, if supported.
    #[cfg(feature = "std")]
    pub fn window_control(&self) -> Option<crate::surface::WindowControl> {
        self.world
            .resource::<crate::surface::WindowControl>()
            .cloned()
    }

    /// Returns the runtime display-rotation controller installed by the surface, if supported.
    pub fn rotation_control(&self) -> Option<crate::surface::DisplayRotationControl> {
        self.world
            .resource::<crate::surface::DisplayRotationControl>()
            .cloned()
    }

    /// Returns the runtime platform power controller installed by the surface, if supported.
    pub fn power_control(&self) -> Option<crate::surface::PowerControl> {
        self.world
            .resource::<crate::surface::PowerControl>()
            .cloned()
    }

    /// Current system [`PowerLevel`].
    #[inline]
    pub const fn power_level(&self) -> PowerLevel {
        self.power_level
    }

    /// Active idle escalation and wake policy.
    pub fn power_policy(&self) -> PowerPolicy {
        self.world
            .resource::<PowerPolicy>()
            .copied()
            .unwrap_or_default()
    }

    /// Install or replace the active [`PowerPolicy`] and reset the idle timer.
    pub fn set_power_policy(&mut self, policy: PowerPolicy) -> &mut Self {
        self.world.insert_resource(policy);
        self.last_activity_ns = self.clock_ns();
        self
    }

    /// Transition the application to `next`, firing lifecycle notices, plugin
    /// hooks, surface hooks, and [`PowerLevelSignal`] updates in lockstep.
    pub fn set_power_level(&mut self, next: PowerLevel) {
        let old = self.power_level;
        if old == next {
            if next == PowerLevel::Active {
                self.last_activity_ns = self.clock_ns();
            }
            return;
        }
        self.power_level = next;
        if let Some(signal) = self.world.resource::<PowerLevelSignal>() {
            signal.publish(next);
        }
        if next == PowerLevel::Active {
            self.last_activity_ns = self.clock_ns();
        }
        if next.is_suspended() {
            self.suppressed_wake_pointer = None;
        }
        if !old.is_suspended() && next.is_suspended() {
            crate::ui::text_input::host_input(&self.world, &InputEvent::AppSuspend);
            let now_ms = (self.clock_ns() / 1_000_000) as u32;
            crate::input::event::cancel_active_input(
                &mut self.world,
                now_ms,
                crate::input::event::press::PressCancelReason::Suspended,
            );
            self.dispatch_gestures();
            self.notify_app(crate::input::event::lifecycle::PowerLevelChanged { old, new: next });
            self.notify_app(crate::input::event::lifecycle::Suspended);
            self.flush_event_notifications();
            for p in &mut self.plugins {
                p.on_power_level(&mut self.world, old, next);
            }
            self.backend.on_power_level(old, next);
        } else if old.is_suspended() && !next.is_suspended() {
            self.backend.on_power_level(old, next);
            self.needs_full_redraw = true;
            crate::ui::text_input::host_input(&self.world, &InputEvent::AppResume);
            // Keep MonoClock continuous when waking to Ambient (AOD); resync on full wake.
            if next != PowerLevel::Ambient
                && let Some(clock) = self.world.resource_mut::<crate::ecs::MonoClock>()
            {
                clock.resync();
            }
            for p in &mut self.plugins {
                p.on_power_level(&mut self.world, old, next);
            }
            self.notify_app(crate::input::event::lifecycle::PowerLevelChanged { old, new: next });
            self.notify_app(crate::input::event::lifecycle::Resumed);
        } else {
            // Non-suspend transitions (Active <-> Dimmed <-> Ambient) or Standby <-> DeepSleep.
            if old == PowerLevel::Ambient || next == PowerLevel::Ambient {
                self.needs_full_redraw = true;
            }
            self.notify_app(crate::input::event::lifecycle::PowerLevelChanged { old, new: next });
            if next.is_suspended() {
                self.flush_event_notifications();
            }
            for p in &mut self.plugins {
                p.on_power_level(&mut self.world, old, next);
            }
            self.backend.on_power_level(old, next);
        }
    }

    /// Wake back to [`PowerLevel::Active`] and reset the idle activity timer.
    pub fn wake(&mut self) {
        self.last_activity_ns = self.clock_ns();
        self.set_power_level(PowerLevel::Active);
    }

    /// Compute the earliest remaining duration in nanoseconds until this `App`
    /// has scheduled work (dirty paint, active animation frame, `#[timer]`
    /// deadline, or next [`PowerPolicy`] idle escalation), with zero heap
    /// allocations. Returns `None` when completely idle until an external
    /// hardware interrupt wakes the host.
    pub fn next_wake_ns(&self) -> Option<u64> {
        if self.quitting {
            return Some(0);
        }
        if self.power_level == PowerLevel::DeepSleep {
            return None;
        }
        let mut best: Option<u64> = None;
        let merge = |best: &mut Option<u64>, candidate: u64| {
            *best = match *best {
                Some(prev) if prev <= candidate => Some(prev),
                _ => Some(candidate),
            };
        };
        if !self.is_suspended() {
            let has_dirty = self.needs_full_redraw
                || self.backend.needs_redraw()
                || self
                    .world
                    .storage::<crate::ui::dirty::Dirty>()
                    .is_some_and(|s| !s.is_empty())
                || self
                    .world
                    .storage::<crate::ui::dirty::VisualDirty>()
                    .is_some_and(|s| !s.is_empty());
            if has_dirty {
                return Some(0);
            }
            let has_active_anim = !self.power_level.pauses_animations()
                && self
                    .world
                    .resource::<crate::anim::PropertyAnimationPool>()
                    .is_some_and(crate::anim::PropertyAnimationPool::has_active);
            if has_active_anim {
                let frame_ns = self
                    .world
                    .resource::<FpsLimit>()
                    .and_then(FpsLimit::frame_interval_ns)
                    .unwrap_or(16_666_667);
                merge(&mut best, frame_ns);
            }
            let now_ms = (self.clock_ns() / 1_000_000) as u32;
            if let Some(timer_ns) = crate::core::timer::next_deadline_ns(&self.world, now_ms) {
                merge(&mut best, timer_ns);
            }
        }
        let policy = self.power_policy();
        let max_allowed = power::effective_max_idle_level(&self.world, &self.layers);
        let idle_ns = self.clock_ns().saturating_sub(self.last_activity_ns);
        if let Some(transition_ns) =
            policy.next_transition_ns(self.power_level, idle_ns, max_allowed)
        {
            merge(&mut best, transition_ns);
        }
        best
    }

    pub(super) fn handle_power_on_user_input(&mut self, event: &InputEvent) -> bool {
        if matches!(
            *event,
            InputEvent::HostFocus { focused: false }
                | InputEvent::HostVisibility { visible: false }
        ) {
            self.suppressed_wake_pointer = None;
            return false;
        }
        if !event.is_user_input() {
            return false;
        }
        self.last_activity_ns = self.clock_ns();
        if let Some(suppressed_id) = self.suppressed_wake_pointer {
            match *event {
                InputEvent::PointerMove { id, .. } if id == suppressed_id => return true,
                InputEvent::PointerUp { id, .. } | InputEvent::PointerCancel { id, .. }
                    if id == suppressed_id =>
                {
                    self.suppressed_wake_pointer = None;
                    return true;
                }
                InputEvent::PointerDown { id, .. } if id == suppressed_id => {
                    // Previous wake-tap release was dropped; clear stale suppression before handling this tap.
                    self.suppressed_wake_pointer = None;
                }
                _ => {}
            }
        }
        let policy = self.power_policy();
        if policy.wake_on_input && self.power_level >= PowerLevel::Dimmed {
            let was_deep = self.power_level >= PowerLevel::Ambient;
            self.set_power_level(PowerLevel::Active);
            if was_deep && policy.absorb_wake_tap {
                if let InputEvent::PointerDown { id, .. } = *event {
                    self.suppressed_wake_pointer = Some(id);
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn evaluate_power_policy(&mut self) -> bool {
        let policy = self.power_policy();
        if policy.dim_after_ms.is_none()
            && policy.ambient_after_ms.is_none()
            && policy.standby_after_ms.is_none()
            && policy.deep_sleep_after_ms.is_none()
        {
            return false;
        }
        let idle_ms = self.clock_ns().saturating_sub(self.last_activity_ns) / 1_000_000;
        let max_allowed = power::effective_max_idle_level(&self.world, &self.layers);
        let target = policy.target_level_for(idle_ms, max_allowed);
        if target > self.power_level {
            self.set_power_level(target);
            return true;
        }
        false
    }

    /// Current display rotation reported by the backing surface.
    pub fn display_rotation(&self) -> crate::surface::DisplayRotation {
        self.backend.display_rotation()
    }

    /// Apply a display rotation synchronously when the surface supports it, or
    /// forward the request through [`Self::rotation_control`] otherwise.
    pub fn set_display_rotation(&mut self, rotation: crate::surface::DisplayRotation) -> bool {
        if self.backend.set_display_rotation(rotation) {
            let viewport = self.backend.viewport();
            self.sync_surface_geometry(viewport);
            return true;
        }
        if let Some(ctrl) = self.rotation_control() {
            return ctrl.request_rotation(rotation).is_ok();
        }
        false
    }

    pub(super) fn apply_pending_display_rotation(&mut self) -> bool {
        if let Some(pending) = self
            .world
            .remove_resource::<crate::surface::rotation::PendingDisplayRotation>()
        {
            return self.set_display_rotation(pending.0);
        }
        false
    }

    /// Request a clean application shutdown at the next input or frame boundary.
    pub fn request_exit(&mut self) {
        self.world.insert_resource(crate::app::lifecycle::AppExit);
    }

    pub(super) fn take_exit_request(&mut self) -> bool {
        self.world
            .remove_resource::<crate::app::lifecycle::AppExit>()
            .is_some()
    }

    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    pub(super) fn service_user_gesture(&mut self) {
        self.backend.service_user_gesture();
    }

    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    pub(super) fn unlock_plugins_for_gesture(&mut self) {
        for plugin in &mut self.plugins {
            plugin.on_host_interaction(&mut self.world);
        }
    }

    pub fn suspend(&mut self) {
        if !self.is_suspended() {
            self.set_power_level(PowerLevel::Standby);
        }
    }

    pub fn resume(&mut self) {
        if self.is_suspended() {
            self.set_power_level(PowerLevel::Active);
        }
    }

    /// Suspend the application and its [`Surface`] for the duration of `f`,
    /// resuming automatically even if `f` returns early or unwinds (for example
    /// when handing the TTY to an external interactive process such as `$EDITOR`).
    ///
    /// If the application was already suspended on entry, it remains suspended on exit.
    pub fn while_suspended<R>(&mut self, f: impl FnOnce() -> R) -> R {
        struct ResumeGuard<'a, B: Surface, F: RendererFactory<B>> {
            app: &'a mut App<B, F>,
            restore_to: Option<PowerLevel>,
        }
        impl<B: Surface, F: RendererFactory<B>> Drop for ResumeGuard<'_, B, F> {
            fn drop(&mut self) {
                if let Some(level) = self.restore_to {
                    self.app.set_power_level(level);
                }
            }
        }
        let prev = self.power_level;
        let restore_to = if prev.is_suspended() {
            None
        } else {
            self.set_power_level(PowerLevel::Standby);
            Some(prev)
        };
        let _guard = ResumeGuard {
            app: self,
            restore_to,
        };
        f()
    }

    #[inline]
    pub const fn is_suspended(&self) -> bool {
        self.power_level.is_suspended()
    }

    /// Releases reconstructible caches while preserving application state.
    pub fn handle_memory_warning(&mut self) {
        self.prune_dead_layers();
        if let Some(relations) = self
            .world
            .resource_mut::<crate::ui::outputs::relations::OutputRelations>()
        {
            relations.trim_memory();
        }
        if let Some(snapshot) = self
            .world
            .resource_mut::<crate::ui::render_system::LayoutSnapshot>()
        {
            snapshot.trim_memory();
        }
        if let Some(outputs) = self.world.resource::<Outputs<WidgetTexture>>() {
            outputs.trim_memory();
        }
        if let Some(outputs) = self.world.resource::<Outputs<TextGeometry>>() {
            outputs.trim_text_memory();
            self.world
                .invalidate_query_dependency::<crate::text::TextLayoutHandle>();
            self.world.invalidate_query_dependency::<
                crate::ui::widgets::text_editing::geometry::TextEditingLayoutHandle,
            >();
        }
        self.factory.trim_memory();
        self.paint_scratch.trim_memory();
        for plugin in &mut self.plugins {
            plugin.on_memory_warning(&mut self.world);
        }
        self.invalidate_all_buffers();
        if let Some(root) = self.render_root() {
            self.world.invalidate(root);
        }
        self.notify_app(crate::input::event::lifecycle::MemoryWarning);
    }

    /// Deliver an [`AppNotification`][crate::input::event::contract::AppNotification]
    /// event to all installed app-level listeners with zero heap allocations.
    pub fn emit_app_event<E>(&mut self, event: E) -> usize
    where
        E: crate::input::event::contract::Event<
                Route = crate::input::event::contract::AppNotification,
                Source = crate::input::event::contract::AppSource,
                Options = (),
            >,
    {
        crate::input::event::emit_app_event(&mut self.world, event)
    }

    /// Broadcast an [`EntityNotification`][crate::input::event::contract::EntityNotification]
    /// event (such as a hardware button or sensor trigger) to every live, visible
    /// entity listening for `E` with zero heap allocations.
    pub fn broadcast_entity_event<E>(&mut self, event: E) -> usize
    where
        E: crate::input::event::contract::Event<
                Route = crate::input::event::contract::EntityNotification,
                Source = crate::input::event::contract::EntitySource,
                Options = (),
            >,
    {
        crate::input::event::broadcast_entity_event(&mut self.world, event)
    }

    fn notify_app<E>(&mut self, notice: E)
    where
        E: crate::input::event::contract::Event<
                Route = crate::input::event::contract::AppNotification,
                Source = crate::input::event::contract::AppSource,
                Options = (),
            >,
    {
        if let Err(error) = crate::ui::delivery::notify_app(&mut self.world, notice) {
            crate::warn!("App notification failed: {:?}", error);
        }
    }

    fn flush_event_notifications(&mut self) {
        if let Err(error) = crate::ui::delivery::flush(&mut self.world) {
            crate::warn!("event notification flush failed: {:?}", error);
        }
    }

    fn ensure_started(&mut self) {
        if !self.started {
            self.started = true;
            self.last_activity_ns = self.clock_ns();
            for plugin in &mut self.plugins {
                plugin.on_start(&mut self.world);
            }
            self.notify_app(crate::input::event::lifecycle::Started);
        }
    }

    fn dispatch_gestures(&mut self) {
        let now_ms = (self.clock_ns() / 1_000_000) as u32;
        crate::input::event::dispatch_pending_gestures(&mut self.world, now_ms);
    }

    fn finish_quit(&mut self) {
        if !self.quitting {
            self.quitting = true;
            let now_ms = (self.clock_ns() / 1_000_000) as u32;
            crate::input::event::cancel_active_input(
                &mut self.world,
                now_ms,
                crate::input::event::press::PressCancelReason::Platform,
            );
            self.dispatch_gestures();
            self.notify_app(crate::input::event::lifecycle::Quit);
            self.flush_event_notifications();
            for plugin in &mut self.plugins {
                plugin.on_quit(&mut self.world);
            }
        }
    }

    fn apply_suspend_request(&mut self) -> bool {
        let mut changed = self.apply_pending_display_rotation();
        if let Some(pending) = self
            .world
            .remove_resource::<crate::app::power::PendingPowerLevel>()
        {
            self.set_power_level(pending.0);
            changed = true;
        }
        if let Some(request) = self
            .world
            .remove_resource::<crate::app::lifecycle::SuspendRequest>()
        {
            match request {
                crate::app::lifecycle::SuspendRequest::Suspend => self.suspend(),
                crate::app::lifecycle::SuspendRequest::Resume => self.resume(),
            }
            changed = true;
        }
        changed
    }

    fn notify_raw_input(&mut self, event: &InputEvent) -> bool {
        crate::ui::text_input::host_input(&self.world, event);
        if matches!(
            event,
            InputEvent::HostFocus { focused: false }
                | InputEvent::HostVisibility { visible: false }
        ) {
            let now_ms = (self.clock_ns() / 1_000_000) as u32;
            crate::input::event::cancel_active_input(
                &mut self.world,
                now_ms,
                crate::input::event::press::PressCancelReason::Platform,
            );
            self.dispatch_gestures();
        }
        let mut consumed = false;
        for plugin in &mut self.plugins {
            let accepted = plugin.on_event(&mut self.world, event);
            consumed |= accepted;
            if accepted && event.is_user_input() {
                break;
            }
        }
        match *event {
            InputEvent::HostFocus { focused } if self.host_focus != Some(focused) => {
                self.host_focus = Some(focused);
                self.notify_app(crate::input::event::lifecycle::HostFocusChanged { focused });
            }
            InputEvent::HostVisibility { visible } if self.host_visibility != Some(visible) => {
                self.host_visibility = Some(visible);
                self.notify_app(crate::input::event::lifecycle::HostVisibilityChanged { visible });
            }
            InputEvent::ColorSchemeChanged(scheme) => {
                crate::ui::theme::on_system_color_scheme_changed(&mut self.world, scheme);
            }
            _ => {}
        }
        consumed
    }

    fn clock_ns(&self) -> u64 {
        self.world
            .resource::<crate::ecs::MonoClock>()
            .map(crate::ecs::MonoClock::now_ns)
            .unwrap_or_else(crate::core::time::clock_now_ns)
    }

    /// Find the deepest hit-testable entity at logical coordinate `(x, y)`.
    ///
    /// Returns `None` when no root is installed, the root is hidden, layout
    /// geometry has not been prepared for the current viewport, or no
    /// interactive widget covers the coordinate.
    pub fn hit_test(&self, x: crate::types::Fixed, y: crate::types::Fixed) -> Option<Entity> {
        let root = AppLayers::render_root_in(&self.world)?;
        let (lw, lh) = self.backend.viewport().logical_size();
        crate::input::event::hit_test::hit_test(&self.world, root, x, y, lw, lh)
    }

    /// Return `true` when an active pointer capture (press, gesture, or scroll
    /// drag) is in progress and pointer events should stay routed to MirUI even
    /// if the cursor leaves widget bounds.
    pub fn wants_pointer(&self) -> bool {
        if self.is_suspended() {
            return false;
        }
        if crate::input::event::has_active_raw_pointer_capture(&self.world) {
            return true;
        }
        if crate::input::event::press::has_active_press(&self.world) {
            return true;
        }
        if self
            .world
            .resource::<crate::input::event::scroll::ScrollDragState>()
            .is_some_and(|drag| drag.active)
        {
            return true;
        }
        if self
            .world
            .resource::<crate::input::event::gesture::GestureSystem>()
            .is_some_and(|gs| gs.recognizer.has_active_target())
        {
            return true;
        }
        false
    }

    /// Return `true` when MirUI wants pointer input at logical `(x, y)` —
    /// either because an active capture is held or because a hit-testable widget
    /// occupies `(x, y)`.
    pub fn wants_pointer_at(&self, x: crate::types::Fixed, y: crate::types::Fixed) -> bool {
        !self.is_suspended() && (self.wants_pointer() || self.hit_test(x, y).is_some())
    }

    /// Return `true` when a live, visible, enabled widget holds keyboard focus.
    pub fn wants_keyboard(&self) -> bool {
        if self.is_suspended() {
            return false;
        }
        let Some(focused) = self
            .world
            .resource::<crate::input::event::focus::FocusState>()
            .and_then(|state| state.focused)
        else {
            return false;
        };
        self.world.is_alive(focused)
            && !crate::ui::branch::is_hidden_in_tree(&self.world, focused)
            && !crate::anim::is_exiting_in_tree(&self.world, focused)
            && crate::ui::retained::enabled(&self.world, focused)
    }

    fn settle_focus(&mut self) {
        self.flush_event_notifications();
        crate::core::reactive::flush_signal_dirty(&mut self.world);
        // Re-flush once if a FocusChanged listener or reactive effect mutated
        // widget visibility or FocusScope traps.
        self.flush_event_notifications();
        crate::core::reactive::flush_signal_dirty(&mut self.world);
        self.sync_platform_input();
    }

    /// Return the live entity that currently holds keyboard focus, if any.
    pub fn focused(&self) -> Option<Entity> {
        self.world
            .resource::<FocusState>()
            .and_then(|focus| focus.focused)
            .filter(|&entity| self.world.is_alive(entity))
    }

    /// Focus `entity` if it is live, [`Focusable`][crate::input::event::focus::Focusable],
    /// visible, enabled, and inside any active [`FocusScope`][crate::input::event::focus::FocusScope]
    /// trap, then flush focus notifications and synchronize platform text input.
    /// Returns `true` when `entity` holds focus after settling.
    pub fn focus(&mut self, entity: Entity) -> bool {
        self.prune_dead_layers();
        crate::input::event::runtime::observe_focus(&mut self.world);
        if !crate::input::event::focus::focus_entity(&mut self.world, entity) {
            return false;
        }
        self.settle_focus();
        self.focused() == Some(entity)
    }

    /// Clear keyboard focus, flush focus notifications, and synchronize platform text input.
    ///
    /// Returns `true` when an entity held focus before clearing.
    pub fn blur(&mut self) -> bool {
        self.prune_dead_layers();
        crate::input::event::runtime::observe_focus(&mut self.world);
        if self.focused().is_none() {
            return false;
        }
        crate::input::event::focus::blur_focus(&mut self.world);
        self.settle_focus();
        true
    }

    /// Move keyboard focus spatially in `direction`, flush focus notifications,
    /// and synchronize platform text input.
    pub fn move_focus(
        &mut self,
        direction: crate::input::event::focus::FocusDirection,
    ) -> Option<Entity> {
        self.prune_dead_layers();
        crate::input::event::runtime::observe_focus(&mut self.world);
        crate::input::event::focus::move_focus(&mut self.world, direction)?;
        self.settle_focus();
        self.focused()
    }

    /// Advance keyboard focus to the next eligible focusable widget in reading
    /// order, flush focus notifications, and synchronize platform text input.
    pub fn focus_next(&mut self) -> Option<Entity> {
        self.prune_dead_layers();
        crate::input::event::runtime::observe_focus(&mut self.world);
        crate::input::event::focus::focus_next(&mut self.world)?;
        self.settle_focus();
        self.focused()
    }

    /// Move keyboard focus to the previous eligible focusable widget in reading
    /// order, flush focus notifications, and synchronize platform text input.
    pub fn focus_prev(&mut self) -> Option<Entity> {
        self.prune_dead_layers();
        crate::input::event::runtime::observe_focus(&mut self.world);
        crate::input::event::focus::focus_prev(&mut self.world)?;
        self.settle_focus();
        self.focused()
    }

    /// Return the primary ([`AppLayer::Main`]) root entity, if installed and alive.
    #[inline]
    pub fn root(&self) -> Option<Entity> {
        self.layers
            .get(AppLayer::Main)
            .filter(|&entity| self.world.is_alive(entity))
    }

    /// Select a constructed root without rebuilding or reattaching its descendants.
    pub fn set_root(&mut self, root: Entity) -> &mut Self {
        self.set_layer(AppLayer::Main, root)
    }

    /// Detach and return the live primary ([`AppLayer::Main`]) root without despawning its entity.
    pub fn detach_root(&mut self) -> Option<Entity> {
        self.detach_layer(AppLayer::Main)
    }

    /// Detach the primary ([`AppLayer::Main`]) root and recursively despawn its subtree.
    ///
    /// Returns `true` when a live root was removed and despawned.
    pub fn despawn_root(&mut self) -> bool {
        self.despawn_layer(AppLayer::Main)
    }

    /// Return the live entity currently registered on `layer`, if any.
    #[inline]
    pub fn layer(&self, layer: AppLayer) -> Option<Entity> {
        self.layers
            .get(layer)
            .filter(|&entity| self.world.is_alive(entity))
    }

    /// Assign an existing widget root to a same-display [`AppLayer`].
    ///
    /// Layers render in bottom-to-top z-order (`Bottom -> Main -> Top -> System`)
    /// and resolve pointer hit-testing top-to-bottom (`System -> Top -> Main -> Bottom`).
    /// Setting [`AppLayer::Main`] is equivalent to [`Self::set_root`].
    pub fn set_layer(&mut self, layer: AppLayer, root: Entity) -> &mut Self {
        if !self.world.is_alive(root) || self.layers.stage() == Some(root) {
            crate::warn!(
                target: "mirui::app",
                "ignoring invalid layer root {:?} for {:?}",
                root,
                layer
            );
            return self;
        }
        let replaced = self
            .layers
            .get(layer)
            .filter(|&prev| prev != root && self.world.is_alive(prev));
        self.layers.set_slot(layer, root);
        self.layers.sync_stage(&mut self.world);
        self.sync_layer_resources();
        if let Some(prev) = replaced {
            crate::input::event::retire_subtree_interaction(&mut self.world, prev);
        }
        crate::input::event::runtime::observe_focus(&mut self.world);
        crate::input::event::hit_test::invalidate_hit_test_geometry(&mut self.world);
        self.invalidate_all_buffers();
        self.world.reserve_dirty_traversal_stack();
        self
    }

    /// Detach and return the live root attached to `layer` without despawning its entity.
    pub fn detach_layer(&mut self, layer: AppLayer) -> Option<Entity> {
        let removed = self.layers.clear_slot(layer);
        let pruned = self.layers.has_dead(&self.world);
        if removed.is_some() || pruned {
            self.layers.sync_stage(&mut self.world);
            self.sync_layer_resources();
            crate::input::event::hit_test::invalidate_hit_test_geometry(&mut self.world);
            self.invalidate_all_buffers();
        }
        let live = removed.filter(|&entity| self.world.is_alive(entity));
        if let Some(root) = live {
            crate::input::event::retire_subtree_interaction(&mut self.world, root);
        }
        if removed.is_some() || pruned {
            crate::input::event::runtime::observe_focus(&mut self.world);
        }
        live
    }

    /// Detach `layer` and recursively despawn its root subtree.
    ///
    /// Returns `true` when a live root was removed and despawned.
    pub fn despawn_layer(&mut self, layer: AppLayer) -> bool {
        let Some(root) = self.detach_layer(layer) else {
            return false;
        };
        crate::ui::despawn_subtree(&mut self.world, root);
        true
    }

    /// Spawn a same-display overlay or background layer root with fill-viewport
    /// defaults and attach it via [`Self::set_layer`] when [`RootBuilder::id`] is called.
    ///
    /// [`AppLayer::Main`] defaults to [`ColorToken::Surface`][crate::ui::theme::ColorToken::Surface];
    /// [`AppLayer::Bottom`], [`AppLayer::Top`], and [`AppLayer::System`] default to a
    /// transparent background so overlays composite cleanly over lower layers while passing
    /// pointer input through empty space.
    pub fn spawn_layer(&mut self, layer: AppLayer) -> RootBuilder<'_, B, F> {
        let mut builder = crate::ui::builder::WidgetBuilder::new(&mut self.world).layout(
            crate::ui::layout::LayoutStyle {
                direction: crate::ui::layout::FlexDirection::Stack,
                align: crate::ui::layout::AlignItems::Stretch,
                grow: crate::types::Fixed::ONE,
                ..Default::default()
            },
        );
        if layer == AppLayer::Main {
            builder = builder.bg_color(crate::ui::theme::ColorToken::Surface);
        }
        let entity = builder.id();
        self.world.insert(entity, crate::ui::IgnoreHitTest);
        RootBuilder {
            app: self,
            entity,
            layer,
        }
    }

    /// Convenience shorthand for `app.spawn_layer(AppLayer::Top)`.
    pub fn spawn_top_layer(&mut self) -> RootBuilder<'_, B, F> {
        self.spawn_layer(AppLayer::Top)
    }

    /// Reclaim the backend by value, dropping the rest of the `App`.
    /// Lets a host rebuild a fresh `App` around the same surface (e.g.
    /// the web gallery swapping demos without recreating the canvas).
    pub fn into_backend(self) -> B {
        self.backend
    }

    /// Create the root widget with a fill-viewport default style and
    /// register it via [`set_root`][Self::set_root].
    ///
    /// Defaults: `grow: Fixed::ONE` (fills the viewport), background
    /// [`ColorToken::Surface`][crate::ui::theme::ColorToken::Surface],
    /// [`FlexDirection::Stack`][crate::ui::layout::FlexDirection::Stack] with
    /// [`AlignItems::Stretch`][crate::ui::layout::AlignItems::Stretch],
    /// exclusion from pointer hit testing, and respect for the surface safe area.
    /// Chain [`RootBuilder::bg_color`] / [`RootBuilder::direction`] /
    /// [`RootBuilder::align`] / [`RootBuilder::layout`] to override, then
    /// [`RootBuilder::id`] to finish:
    ///
    /// ```
    /// use mirui::prelude::*;
    ///
    /// let mut app = App::headless(128, 128);
    /// let root = app.spawn_root().id();
    /// // or override the defaults (e.g. direct vertical stacking under root):
    /// let root = app
    ///     .spawn_root()
    ///     .bg_color(ColorToken::Primary)
    ///     .direction(FlexDirection::Column)
    ///     .id();
    /// ```
    pub fn spawn_root(&mut self) -> RootBuilder<'_, B, F> {
        self.spawn_layer(AppLayer::Main)
    }

    /// Execute a composition under `parent` and return its output.
    ///
    /// The application activates its reactive owner for construction and prepares dirty storage after the composition returns.
    ///
    /// ```
    /// use mirui::prelude::*;
    /// use mirui::ui::widgets::Text;
    ///
    /// #[compose]
    /// fn build_panel() -> Entity {
    ///     ui! {
    ///         View(width: 128, height: 64) {
    ///             Text("Ready")
    ///         }
    ///     }
    /// }
    ///
    /// let mut app = App::headless(128, 128);
    /// let root = app.spawn_root().id();
    /// let panel = app.compose(root, build_panel());
    /// ```
    pub fn compose<R>(
        &mut self,
        parent: crate::ecs::Entity,
        f: impl FnOnce(&mut crate::ui::UiScope<'_>) -> R,
    ) -> R {
        let Ok(output) = crate::ui::id::with_widget_batch(&mut self.world, parent, |world| {
            let mut cx = crate::ui::UiScope::new(world, parent);
            Ok::<_, core::convert::Infallible>(f(&mut cx))
        });
        self.install_view_systems();
        self.defaults
            .install_animations(&self.world, &mut self.systems);
        self.prepare_dirty_storage();
        crate::input::event::runtime::observe_focus(&mut self.world);
        output
    }
}

/// Chainable override for a root spawned by [`App::spawn_root`] or
/// [`App::spawn_layer`]. [`id`][Self::id] finalizes by registering the root on
/// its target [`AppLayer`].
#[must_use = "call `.id()` to attach the spawned root to the app"]
pub struct RootBuilder<'a, B: Surface, F: RendererFactory<B>> {
    app: &'a mut App<B, F>,
    entity: Entity,
    layer: AppLayer,
}

impl<B: Surface, F: RendererFactory<B>> RootBuilder<'_, B, F> {
    /// Override the root background, replacing the
    /// [`ColorToken::Surface`][crate::ui::theme::ColorToken::Surface] default.
    pub fn bg_color(self, color: impl Into<crate::ui::theme::ThemedColor>) -> Self {
        if let Some(style) = self.app.world.get_mut::<crate::ui::Style>(self.entity) {
            style.bg_color = Some(color.into());
        }
        self
    }

    /// Clear the root background so the surface stays transparent when embedded
    /// as an overlay over a host scene.
    pub fn transparent(self) -> Self {
        if let Some(style) = self.app.world.get_mut::<crate::ui::Style>(self.entity) {
            style.bg_color = None;
        }
        self
    }

    /// Replace the root layout wholesale, dropping the
    /// fill-viewport `Stack` default.
    pub fn layout(self, layout: crate::ui::layout::LayoutStyle) -> Self {
        if let Some(style) = self.app.world.get_mut::<crate::ui::Style>(self.entity) {
            style.layout = layout;
        }
        self
    }

    /// Override the root flex direction (defaults to [`FlexDirection::Stack`][crate::ui::layout::FlexDirection::Stack]).
    pub fn direction(self, direction: crate::ui::layout::FlexDirection) -> Self {
        if let Some(style) = self.app.world.get_mut::<crate::ui::Style>(self.entity) {
            style.layout.direction = direction;
        }
        self
    }

    /// Override the root cross-axis alignment (defaults to [`AlignItems::Stretch`][crate::ui::layout::AlignItems::Stretch]).
    pub fn align(self, align: crate::ui::layout::AlignItems) -> Self {
        if let Some(style) = self.app.world.get_mut::<crate::ui::Style>(self.entity) {
            style.layout.align = align;
        }
        self
    }

    /// Allow content to occupy the complete surface, including system-reserved areas.
    pub fn ignore_safe_area(self) -> Self {
        self.app
            .world
            .insert(self.entity, crate::ui::IgnoreSafeArea::all());
        self
    }

    /// Opt selected root edges out of the built-in surface safe-area padding.
    pub fn ignore_safe_area_edges(self, edges: crate::ui::IgnoreSafeArea) -> Self {
        if edges.any() {
            self.app.world.insert(self.entity, edges);
        } else {
            self.app
                .world
                .remove::<crate::ui::IgnoreSafeArea>(self.entity);
        }
        self
    }

    /// Customize safe-area padding mode (e.g. [`SafeAreaMode::Additive`][crate::ui::SafeAreaMode::Additive])
    /// on selected edges of the root.
    pub fn safe_area_padding(self, padding: crate::ui::SafeAreaPadding) -> Self {
        self.app.world.insert(self.entity, padding);
        self
    }

    /// Initialize the completed layer root, register it on its [`AppLayer`], and return its entity.
    pub fn id(self) -> Entity {
        crate::ui::lifecycle::attach_handlers_for(&mut self.app.world, self.entity);
        self.app.set_layer(self.layer, self.entity);
        self.entity
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
mod web_runner;

#[cfg(test)]
#[path = "../../tests/unit/app/app_invariant_tests.rs"]
mod app_invariant_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/compose_entry_tests.rs"]
mod compose_entry_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/fractional_scale_input_check.rs"]
mod fractional_scale_input_check;
#[cfg(test)]
#[path = "../../tests/unit/app/frame_background_tests.rs"]
mod frame_background_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/frame_submission_tests.rs"]
mod frame_submission_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/host_state_tests.rs"]
mod host_state_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/lifecycle_tests.rs"]
mod lifecycle_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/multi_tap_initialization_tests.rs"]
mod multi_tap_initialization_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/queued_surface.rs"]
mod queued_surface;
#[cfg(test)]
#[path = "../../tests/unit/app/snapshot_tests.rs"]
mod snapshot_tests;
#[cfg(test)]
#[path = "../../tests/unit/app/swap_tests.rs"]
mod swap_tests;
