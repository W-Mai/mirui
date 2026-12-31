//! Construction-time app policies and resources.

use super::*;
use crate::anim::MotionPolicy;
use crate::ecs::MonoClock;
use crate::render::ProjectiveFallback;
use crate::render::factory::SoftwareFactory;
use crate::render::font::FontManager;
use crate::render::path::{PathStore, PathStoreError};
use crate::render::{SwQuality, SwRasterizer};
use crate::text::{
    TextEngine, TextLayoutCapacity, TextLayoutError, TextLayoutLimits, layout::TextLayoutCache,
};

/// Initial resource limits and policies. Apply overrides to a single
/// configuration, then pass it to [`AppBuilder::config`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct AppConfig {
    event_capacity: Option<EventCapacity>,
    offscreen_pool_bytes: usize,
    path_capacity: usize,
    text_layout_limits: TextLayoutLimits,
    text_layout_capacity: Option<TextLayoutCapacity>,
    text_engine: Option<TextEngine>,
    motion_policy: MotionPolicy,
    drag_drop: bool,
}

impl Default for AppConfig {
    #[cfg_attr(target_os = "none", inline(always))]
    fn default() -> Self {
        if cfg!(feature = "std") {
            Self::desktop()
        } else {
            Self::mcu_standard()
        }
    }
}

impl AppConfig {
    /// Default desktop offscreen output pool ceiling (64 MiB). Storage grows on
    /// demand and allocates zero pixels when no offscreen widget is active.
    pub const DESKTOP_OFFSCREEN_POOL_BYTES: usize = 64 * 1024 * 1024;

    /// The default without `std`. Allow 32 live paths and up to 32 KiB of
    /// cached text layouts. Storage grows on demand. Does not reserve text
    /// buffers or enable offscreen targets.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn mcu_standard() -> Self {
        Self {
            event_capacity: None,
            text_layout_limits: TextLayoutLimits::EMBEDDED,
            text_layout_capacity: None,
            text_engine: None,
            offscreen_pool_bytes: 0,
            path_capacity: PathStore::EMBEDDED_CAPACITY,
            motion_policy: MotionPolicy::Normal,
            drag_drop: false,
        }
    }

    /// The default with `std`. Allow 4,096 live paths, up to 128 MiB of cached
    /// text layouts, and up to 64 MiB of on-demand offscreen outputs.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn desktop() -> Self {
        Self {
            path_capacity: PathStore::HOST_CAPACITY,
            text_layout_limits: TextLayoutLimits::HOST,
            offscreen_pool_bytes: Self::DESKTOP_OFFSCREEN_POOL_BYTES,
            drag_drop: true,
            ..Self::mcu_standard()
        }
    }

    /// Set paragraph limits and the total text cache budget. The cache grows on
    /// demand unless an absolute reservation or tree requirements are supplied.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn text_layout_limits(mut self, limits: TextLayoutLimits) -> Self {
        self.text_layout_limits = limits;
        self
    }

    /// Reserve a fixed text cache and shaping workspace at build time. The
    /// final limits must cover the reservation, in either setter order.
    /// For independent subtrees, use [`App::require_text_layout_capacity`] instead.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn text_layout_capacity(mut self, capacity: TextLayoutCapacity) -> Self {
        self.text_layout_capacity = Some(capacity);
        self
    }

    /// Select the paragraph layout engine.
    ///
    /// Defaults to [`TextEngine::FULL`] when left unspecified on both
    /// [`AppConfig`] and [`AppBuilder`]. Selecting [`TextEngine::SIMPLE`]
    /// enables link-time dead-code elimination of the full Unicode,
    /// bidirectional, and shaping tables on embedded targets.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn text_engine(mut self, engine: TextEngine) -> Self {
        self.text_engine = Some(engine);
        self
    }

    /// Set the combined byte limit for widget textures, retained history, writable
    /// slots and shared effect workspaces. Pixel storage grows on demand.
    /// With zero, explicit offscreen rendering falls back to inline paint.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn offscreen_pool_budget(mut self, bytes: usize) -> Self {
        self.offscreen_pool_bytes = bytes;
        self
    }

    /// Reserve the declared notification buffers during construction.
    /// By default the bounded UI preset prepares them on first use.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn event_capacity(mut self, capacity: EventCapacity) -> Self {
        self.event_capacity = Some(capacity);
        self
    }

    /// Maximum number of simultaneously live paths. Slots grow on demand.
    /// Set this to zero to prevent dynamic registration of paths.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn path_capacity(mut self, capacity: usize) -> Self {
        self.path_capacity = capacity;
        self
    }

    /// Initial motion policy. [`App::set_motion_policy`] also updates live animations.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
        self
    }

    /// Eagerly install drag-and-drop tracking during app construction.
    ///
    /// Enabled by default in [`Self::desktop`]; disabled by default in
    /// [`Self::mcu_standard`], where drag-and-drop still activates automatically
    /// when a `Draggable`/`DropTarget` component or drag listener is registered.
    #[cfg_attr(target_os = "none", inline(always))]
    pub const fn drag_drop(mut self, enabled: bool) -> Self {
        self.drag_drop = enabled;
        self
    }
}

/// A rejected resource declaration or failed bounded reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppConfigError {
    Event(EventCapacityError),
    Path(PathStoreError),
    Text(TextLayoutError),
}

impl core::fmt::Display for AppConfigError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Event(error) => write!(f, "invalid event capacity ({error:?})"),
            Self::Path(error) => write!(f, "invalid path capacity ({error:?})"),
            Self::Text(error) => write!(f, "text storage reservation failed ({error:?})"),
        }
    }
}

impl core::error::Error for AppConfigError {}

mod sealed {
    pub trait Sealed {}
}

/// Internal marker for an [`AppBuilder`] that selects the surface's [`DefaultRenderer`].
#[doc(hidden)]
pub struct UseDefaultRenderer;

/// Internal wrapper for an explicitly chosen [`RendererFactory`] on [`AppBuilder`].
#[doc(hidden)]
pub struct ExplicitRenderer<F>(pub(crate) F);

impl sealed::Sealed for UseDefaultRenderer {}
impl<F> sealed::Sealed for ExplicitRenderer<F> {}

/// Internal resolution trait turning [`AppBuilder`]'s renderer selection into a concrete
/// [`RendererFactory`].
#[doc(hidden)]
pub trait ResolveRenderer<B: Surface>: sealed::Sealed {
    type Factory: RendererFactory<B>;
    fn resolve(self, backend: &B) -> Self::Factory;
}

impl<B: DefaultRenderer> ResolveRenderer<B> for UseDefaultRenderer {
    type Factory = B::Factory;

    #[inline(always)]
    fn resolve(self, backend: &B) -> Self::Factory {
        backend.default_renderer()
    }
}

impl<B: Surface, F: RendererFactory<B>> ResolveRenderer<B> for ExplicitRenderer<F> {
    type Factory = F;

    #[inline(always)]
    fn resolve(self, _backend: &B) -> Self::Factory {
        self.0
    }
}

/// Internal marker for an [`AppBuilder`] that installs the default font manager.
#[doc(hidden)]
pub struct UseDefaultFonts;

/// Internal wrapper for an explicitly supplied [`FontManager`] on [`AppBuilder`].
#[doc(hidden)]
pub struct ExplicitFonts(pub(crate) FontManager);

impl sealed::Sealed for UseDefaultFonts {}
impl sealed::Sealed for ExplicitFonts {}

/// Internal resolution trait turning [`AppBuilder`]'s font selection into a concrete
/// [`FontManager`].
#[doc(hidden)]
pub trait ResolveFonts: sealed::Sealed {
    fn resolve<B: Surface, F: RendererFactory<B>>(self, factory: &F) -> FontManager;
}

impl ResolveFonts for UseDefaultFonts {
    #[inline(always)]
    fn resolve<B: Surface, F: RendererFactory<B>>(self, factory: &F) -> FontManager {
        factory
            .default_fonts()
            .unwrap_or_else(crate::render::font::default_font_manager)
    }
}

impl ResolveFonts for ExplicitFonts {
    #[inline(always)]
    fn resolve<B: Surface, F: RendererFactory<B>>(self, _factory: &F) -> FontManager {
        self.0
    }
}

#[derive(Clone, Copy)]
enum ClockSelection {
    Auto,
    None,
    Manual,
    Custom(fn() -> u64),
}

/// Assemble an application before constructing its world and resources.
///
/// An unconfigured builder selects the surface's [`DefaultRenderer`], installs
/// default UI systems (animations, timers, hover, press, scroll inertia, i18n),
/// and wires a monotonic clock automatically when a platform time source is
/// available.
#[must_use = "call build or try_build to construct the app"]
pub struct AppBuilder<B: Surface, F = UseDefaultRenderer, M = UseDefaultFonts> {
    backend: B,
    factory: F,
    config: AppConfig,
    text_engine: Option<TextEngine>,
    fonts: M,
    theme: Option<ThemeSource>,
    clock: ClockSelection,
    fps_limit: FpsLimit,
    sleep_ns: Option<fn(u64)>,
    default_systems: bool,
    plugins: Vec<Box<dyn Plugin>>,
}

impl<B: Surface> App<B> {
    /// Choose initial settings, fonts, theme, clock, plugins, or a renderer for this surface.
    ///
    /// ```
    /// use mirui::prelude::*;
    /// use mirui::surface::framebuf::FramebufSurface;
    ///
    /// let app = App::builder(FramebufSurface::headless(128, 64))
    ///     .config(AppConfig::default().path_capacity(8))
    ///     .try_build()
    ///     .unwrap();
    /// ```
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn builder(backend: B) -> AppBuilder<B> {
        AppBuilder {
            backend,
            factory: UseDefaultRenderer,
            config: AppConfig::default(),
            text_engine: None,
            fonts: UseDefaultFonts,
            theme: None,
            clock: ClockSelection::Auto,
            fps_limit: FpsLimit::unlimited(),
            sleep_ns: None,
            default_systems: true,
            plugins: Vec::new(),
        }
    }
}

impl<B: Surface, F, M> AppBuilder<B, F, M> {
    /// Select a custom [`RendererFactory`] for the supplied surface.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn renderer<G: RendererFactory<B>>(
        self,
        factory: G,
    ) -> AppBuilder<B, ExplicitRenderer<G>, M> {
        AppBuilder {
            backend: self.backend,
            factory: ExplicitRenderer(factory),
            config: self.config,
            text_engine: self.text_engine,
            fonts: self.fonts,
            theme: self.theme,
            clock: self.clock,
            fps_limit: self.fps_limit,
            sleep_ns: self.sleep_ns,
            default_systems: self.default_systems,
            plugins: self.plugins,
        }
    }

    /// Supply the entire initial resource configuration.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn config(mut self, config: AppConfig) -> Self {
        self.config = config;
        self
    }

    /// Select the paragraph layout engine independently of [`AppConfig`].
    ///
    /// Takes precedence over [`AppConfig::text_engine`] regardless of builder
    /// call order. Omitting both defaults to [`TextEngine::FULL`].
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn text_engine(mut self, engine: TextEngine) -> Self {
        self.text_engine = Some(engine);
        self
    }

    /// Supply a font manager including its own fallback and cache budget.
    /// Omitting this uses the embedded bitmap font. To change the manager
    /// on a running app, use [`App::set_fonts`].
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn fonts(self, fonts: FontManager) -> AppBuilder<B, F, ExplicitFonts> {
        AppBuilder {
            backend: self.backend,
            factory: self.factory,
            config: self.config,
            text_engine: self.text_engine,
            fonts: ExplicitFonts(fonts),
            theme: self.theme,
            clock: self.clock,
            fps_limit: self.fps_limit,
            sleep_ns: self.sleep_ns,
            default_systems: self.default_systems,
            plugins: self.plugins,
        }
    }

    /// Select the initial theme or theme source. Defaults to [`ThemeSource::system`],
    /// which follows the host OS, browser, or terminal light/dark scheme and falls back
    /// to [`Theme::dark`] on surfaces without a system color scheme.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn theme(mut self, source: impl Into<ThemeSource>) -> Self {
        self.theme = Some(source.into());
        self
    }

    /// Bind a custom monotonic nanosecond clock.
    ///
    /// On `no_std` this registers the function with [`crate::core::time::set_clock`]
    /// and installs [`MonoClock`] in one step so subsystems and ECS share the same
    /// time source.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn clock(mut self, now_ns: fn() -> u64) -> Self {
        self.clock = ClockSelection::Custom(now_ns);
        self
    }

    /// Install a deterministic manual clock starting at 0 ns, driven explicitly
    /// by [`App::advance_ms`] or [`App::advance_clock_ns`].
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn manual_clock(mut self) -> Self {
        self.clock = ClockSelection::Manual;
        self
    }

    /// Omit installing a [`MonoClock`] resource automatically (used by [`App::headless`]
    /// so `app.tick()` steps at a fixed 16 ms until `advance_ms` lazily starts a manual clock).
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn without_clock(mut self) -> Self {
        self.clock = ClockSelection::None;
        self
    }

    /// Set the initial frame-rate cap.
    ///
    /// Accepts a non-zero FPS (`60`), `0` or `None` for unlimited, or an
    /// explicit [`FpsLimit`]. Defaults to [`FpsLimit::unlimited`]. Update at
    /// runtime through [`App::set_max_fps`] or the [`FpsLimit`] resource.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn max_fps(mut self, limit: impl Into<FpsLimit>) -> Self {
        self.fps_limit = limit.into();
        self
    }

    /// Bind a custom blocking sleep function (in nanoseconds) for frame pacing.
    ///
    /// On `std` targets, `AppBuilder` installs thread-sleep pacing automatically;
    /// on `no_std` targets (or deterministic tests), pass a platform delay
    /// (`embassy::time::Timer`, `Ets::delay_us`, FreeRTOS `vTaskDelay`).
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn sleep(mut self, sleep_ns: fn(u64)) -> Self {
        self.sleep_ns = Some(sleep_ns);
        self
    }

    /// Register a [`Plugin`] to be built when the app is constructed.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn plugin(mut self, plugin: impl Plugin + 'static) -> Self {
        self.plugins.push(Box::new(plugin));
        self
    }

    /// Skip installing the standard UI systems (animations, timers, hover, press,
    /// scroll inertia, i18n). Intended for bare ECS tests and minimal firmware.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn without_default_systems(mut self) -> Self {
        self.default_systems = false;
        self
    }
}

impl<B, M> AppBuilder<B, UseDefaultRenderer, M>
where
    B: DefaultRenderer,
    B::Factory: SoftwareFactory,
{
    /// Enable 3D perspective software rasterization (~27 KiB extra Flash on RV32IMC).
    ///
    /// When omitted on `no_std`, the 3D projection table is never referenced and is
    /// dead-code eliminated.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn projective(self) -> AppBuilder<B, ExplicitRenderer<B::Factory>, M> {
        self.renderer(B::Factory::projective())
    }

    /// Restrict software rasterization to 2D affine transforms (omitting 3D projection).
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn affine(self) -> AppBuilder<B, ExplicitRenderer<B::Factory>, M> {
        self.renderer(B::Factory::affine())
    }

    /// Configure per-primitive software rasterization quality while keeping
    /// the surface's default software rasterizer mode.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn sw_quality(self, quality: SwQuality) -> AppBuilder<B, ExplicitRenderer<B::Factory>, M> {
        let factory = self.backend.default_renderer().with_quality(quality);
        self.renderer(factory)
    }

    /// Select an explicit [`SwRasterizer`] preset without referencing the
    /// surface's default rasterizer table.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn rasterizer(
        self,
        rasterizer: SwRasterizer,
    ) -> AppBuilder<B, ExplicitRenderer<B::Factory>, M> {
        self.renderer(B::Factory::from_rasterizer(rasterizer))
    }
}

impl<B: Surface, F: SoftwareFactory + RendererFactory<B>, M> AppBuilder<B, ExplicitRenderer<F>, M> {
    /// Switch an already-selected software factory to 3D perspective projection
    /// while preserving previously configured rasterizer ops and [`SwQuality`].
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn projective(mut self) -> Self {
        let rasterizer = self.factory.0.rasterizer().with_projective();
        self.factory.0 = F::from_rasterizer(rasterizer);
        self
    }

    /// Switch an already-selected software factory to 2D affine rasterization
    /// while preserving previously configured rasterizer ops and [`SwQuality`].
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn affine(mut self) -> Self {
        let rasterizer = self.factory.0.rasterizer().without_projective();
        self.factory.0 = F::from_rasterizer(rasterizer);
        self
    }

    /// Configure per-primitive software rasterization quality on the active
    /// software factory.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn sw_quality(mut self, quality: SwQuality) -> Self {
        self.factory.0 = self.factory.0.with_quality(quality);
        self
    }

    /// Replace the active software factory's [`SwRasterizer`] preset directly.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn rasterizer(mut self, rasterizer: SwRasterizer) -> Self {
        self.factory.0 = F::from_rasterizer(rasterizer);
        self
    }
}

impl<B: ProjectiveFallbackSurface, M> AppBuilder<B, UseDefaultRenderer, M> {
    /// Enable 3D perspective rendering through a software fallback workspace on surfaces
    /// that require one (such as SDL-GPU and Web Canvas).
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn projective_fallback<S: AsRef<[u8]> + AsMut<[u8]>>(
        self,
        fallback: ProjectiveFallback<S>,
    ) -> AppBuilder<B, ExplicitRenderer<B::FallbackFactory<S>>, M> {
        let factory = self.backend.projective_fallback_renderer(fallback);
        self.renderer(factory)
    }
}

// On bare metal, inline both build paths through to the caller. This lets
// constant configs drop event and text reservations even at opt-level "z".
//
// `ResolveRenderer` and `ResolveFonts` resolve defaults only on their default
// typestate paths, so explicit choices dead-code-eliminate the default tables.
impl<B: Surface, F: ResolveRenderer<B>, M: ResolveFonts> AppBuilder<B, F, M> {
    /// Construct the app.
    ///
    /// # Panics
    /// Panics if [`Self::try_build`] rejects the configuration.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn build(self) -> App<B, F::Factory> {
        #[cfg(feature = "std")]
        {
            self.try_build()
                .unwrap_or_else(|error| panic!("invalid app configuration: {error}"))
        }
        #[cfg(not(feature = "std"))]
        {
            // Keep nested command and payload error formatters out of small firmware.
            self.try_build()
                .unwrap_or_else(|_| panic!("invalid app configuration, use try_build for details"))
        }
    }

    /// Validate resource declarations and construct the app with its final settings.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn try_build(self) -> Result<App<B, F::Factory>, AppConfigError> {
        let Self {
            backend,
            factory,
            config,
            text_engine,
            fonts,
            theme,
            clock,
            fps_limit,
            sleep_ns,
            default_systems,
            plugins,
        } = self;
        let factory = factory.resolve(&backend);
        let events = config
            .event_capacity
            .map(EventCapacity::resolve)
            .transpose()
            .map_err(AppConfigError::Event)?;
        let paths = PathStore::new(config.path_capacity).map_err(AppConfigError::Path)?;
        let text_engine = text_engine
            .or(config.text_engine)
            .unwrap_or(TextEngine::FULL);
        let (layouts, text_layout_reservation) = match config.text_layout_capacity {
            Some(capacity) => (
                TextLayoutCache::try_new_bounded(config.text_layout_limits, capacity, text_engine)
                    .map_err(AppConfigError::Text)?,
                TextLayoutReservation::Absolute,
            ),
            None => (
                TextLayoutCache::new(config.text_layout_limits, text_engine),
                TextLayoutReservation::Unspecified,
            ),
        };
        #[cfg(feature = "std")]
        install_default_log_sink_once();
        let mut world = World::new();
        world.insert_resource(config.motion_policy);
        world.insert_resource(super::power::PowerPolicy::default());
        world.insert_resource(super::power::PowerLevelSignal::new(
            super::power::PowerLevel::Active,
        ));
        init_world_input_resources(&mut world);
        if config.drag_drop {
            crate::input::event::drag_drop::install(&mut world);
        }
        init_world_surface_resources(
            &mut world,
            backend.display_info(),
            backend.safe_area_insets(),
            backend.screen_radius(),
            backend.screen_insets(),
            backend.window_chrome_insets(),
            backend.display_rotation(),
            backend.host_capabilities(),
            backend.viewport(),
        );
        let fonts = fonts.resolve(&factory);
        world.insert_resource(crate::input::event::scroll::ScrollPixelSnap(
            factory.snap_pixels() || factory.supports_scroll_blit(),
        ));
        let system_scheme = backend.color_scheme();
        init_world_ui_resources(&mut world, theme, system_scheme, fonts, layouts, paths);
        if config.offscreen_pool_bytes > 0 {
            world.insert_resource(Outputs::<WidgetTexture>::with_budget(
                config.offscreen_pool_bytes,
            ));
        }
        init_world_clock(&mut world, clock);
        frame_rate::install(&mut world, fps_limit, sleep_ns);
        if let Some(limits) = events {
            crate::input::event::runtime::initialize_configured(&mut world, limits)
                .map_err(AppConfigError::Event)?;
        } else {
            crate::input::event::runtime::initialize(&mut world);
        }
        let mut app = App {
            world,
            defaults: DefaultSystems::default(),
            sim_timeline_registered: false,
            backend,
            factory,
            layers: super::AppLayers::default(),
            widget_root_box: None,
            systems: SystemScheduler::new(),
            plugins: Vec::new(),
            #[cfg(feature = "perf")]
            perf: None,
            dirty_plan: DirtyRegions::with_rect_capacity(render_system::DIRTY_PLAN_RECT_CAPACITY),
            paint_scratch: render_system::PaintWalkScratch::new(),
            prev_frame_dirty: crate::ui::dirty::RegionSet::new(),
            prev_frame_shifts: super::frame::DoubleBufShifts::new(),
            prev_frame_full: true,
            timing: timing::OperationTiming::default(),
            needs_full_redraw: true,
            resource_wait_revision: None,
            painted_root_hidden: false,
            power_level: super::power::PowerLevel::Active,
            last_activity_ns: 0,
            suppressed_wake_pointer: None,
            started: false,
            host_focus: None,
            host_visibility: None,
            quitting: false,
            text_layout_started: false,
            dirty_reserved_slots: 0,
            dirty_reserved_live_entities: 0,
            text_layout_reservation,
            text_layout_preparation_error: None,
            text_raster_scratch_extent: None,
            text_raster_scratch_preparation_error: None,
        };
        if let Some(control) = app.backend.rotation_control() {
            app.world.insert_resource(control);
        }
        if let Some(control) = app.backend.power_control() {
            app.world.insert_resource(control);
        }
        #[cfg(feature = "std")]
        if let Some(control) = app.backend.window_mode_control() {
            app.world.insert_resource(control);
        }
        #[cfg(feature = "std")]
        if let Some(control) = app.backend.window_control() {
            app.world.insert_resource(control);
        }
        if default_systems {
            app.enable_default_systems();
        }
        for plugin in plugins {
            app.install_boxed_plugin(plugin);
        }
        app.sync_window_theme();
        Ok(app)
    }
}

#[inline(never)]
fn init_world_input_resources(world: &mut World) {
    world.insert_resource(alloc::rc::Rc::new(crate::core::reactive::PaintWake::new()));
    crate::input::event::hit_test::prepare_geometry_tracking(world);
    world.insert_resource(PointerCursor::default());
    world.insert_resource(crate::input::event::KeyboardState::default());
    world.insert_resource(crate::input::event::RawPointerCapture::default());
    world.insert_resource(GestureSystem::core_only());
    world.insert_resource(MultiTapTracker::new());
    world.insert_resource(FocusState::default());
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn init_world_surface_resources(
    world: &mut World,
    info: crate::surface::DisplayInfo,
    safe_area: crate::surface::SafeAreaInsets,
    screen_radius: crate::types::Fixed,
    screen_insets: crate::surface::SafeAreaInsets,
    window_chrome_insets: crate::surface::WindowChromeInsets,
    rotation: crate::surface::DisplayRotation,
    host_caps: crate::surface::HostCapabilities,
    viewport: crate::types::Viewport,
) {
    world.insert_resource(info);
    world.insert_resource(crate::surface::SafeAreaSignal::new(safe_area));
    world.insert_resource(crate::surface::ScreenRadiusSignal::new(screen_radius));
    world.insert_resource(crate::surface::ScreenInsetsSignal::new(screen_insets));
    world.insert_resource(crate::surface::WindowChromeInsetsSignal::new(
        window_chrome_insets,
    ));
    world.insert_resource(crate::surface::DisplayRotationSignal::new(rotation));
    world.insert_resource(host_caps);
    world.insert_resource(crate::surface::InputDeviceSignal::new(host_caps.last_input));
    world.insert_resource(RenderViewport(viewport));
}

#[inline(never)]
fn init_world_ui_resources(
    world: &mut World,
    theme: Option<ThemeSource>,
    system_scheme: Option<crate::ui::ColorScheme>,
    fonts: FontManager,
    layouts: TextLayoutCache,
    paths: PathStore,
) {
    world.insert_resource(ViewRegistry::base());
    world.insert_resource(ThemeCatalog::default());
    crate::ui::theme::init_theme(
        world,
        theme.unwrap_or_else(ThemeSource::system),
        system_scheme,
    );
    world.insert_resource(fonts);
    world.insert_resource(Outputs::<TextGeometry>::with_text_layouts(layouts));
    world.insert_resource(paths);
    world.insert_resource(crate::core::i18n::I18n::default());
    world.insert_resource(crate::ui::IdMap::new());
    world.insert_resource(crate::ui::dirty::ExactDirtyRegions::default());
    world.insert_resource(crate::ui::render_system::LastDirtyRegions(
        DirtyRegions::with_rects_only(render_system::DIRTY_PLAN_RECT_CAPACITY),
    ));
}

#[inline(never)]
fn init_world_clock(world: &mut World, clock: ClockSelection) {
    match clock {
        ClockSelection::Auto => {
            if crate::core::time::is_clock_installed() {
                world.insert_resource(MonoClock::from_time_source());
            }
        }
        ClockSelection::None => {}
        ClockSelection::Manual => {
            world.insert_resource(MonoClock::manual(0));
        }
        ClockSelection::Custom(now_ns) => {
            crate::core::time::set_clock(now_ns);
            world.insert_resource(MonoClock::new(now_ns));
        }
    }
}
