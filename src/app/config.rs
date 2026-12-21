//! Construction-time app policies and resources.

use super::*;
use crate::anim::MotionPolicy;
use crate::render::font::FontManager;
use crate::render::path::{PathStore, PathStoreError};
use crate::text::{TextLayoutCapacity, TextLayoutError, TextLayoutLimits, layout::TextLayoutCache};

/// Initial resource limits and policies. Apply overrides to a single
/// configuration, then pass it to [`AppBuilder::with_config`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct AppConfig {
    event_capacity: Option<EventCapacity>,
    offscreen_pool_bytes: usize,
    path_capacity: usize,
    text_layout_limits: TextLayoutLimits,
    text_layout_capacity: Option<TextLayoutCapacity>,
    motion_policy: MotionPolicy,
}

impl Default for AppConfig {
    fn default() -> Self {
        if cfg!(feature = "std") {
            Self::desktop()
        } else {
            Self::mcu_standard()
        }
    }
}

impl AppConfig {
    /// The default without `std`. Allow 32 live paths and up to 32 KiB of
    /// cached text layouts. Storage grows on demand. Neither preset reserves
    /// text buffers or enables offscreen targets.
    pub const fn mcu_standard() -> Self {
        Self {
            event_capacity: None,
            text_layout_limits: TextLayoutLimits::EMBEDDED,
            text_layout_capacity: None,
            offscreen_pool_bytes: 0,
            path_capacity: PathStore::EMBEDDED_CAPACITY,
            motion_policy: MotionPolicy::Normal,
        }
    }

    /// The default with `std`. Allow 4,096 live paths and up to 128 MiB of
    /// cached text layouts. Storage grows on demand.
    pub const fn desktop() -> Self {
        Self {
            path_capacity: PathStore::HOST_CAPACITY,
            text_layout_limits: TextLayoutLimits::HOST,
            ..Self::mcu_standard()
        }
    }

    /// Set paragraph limits and the total text cache budget. The cache grows on
    /// demand unless an absolute reservation or tree requirements are supplied.
    pub const fn with_text_layout_limits(mut self, limits: TextLayoutLimits) -> Self {
        self.text_layout_limits = limits;
        self
    }

    /// Reserve a fixed text cache and shaping workspace at build time. The
    /// final limits must cover the reservation, in either setter order.
    /// For independent subtrees, use [`App::require_text_layout_capacity`] instead.
    pub const fn with_text_layout_capacity(mut self, capacity: TextLayoutCapacity) -> Self {
        self.text_layout_capacity = Some(capacity);
        self
    }

    /// Set the combined byte limit for widget textures, retained history, writable
    /// slots and shared effect workspaces. Pixel storage grows on demand.
    /// With the default of zero, explicit offscreen rendering falls back to inline paint.
    pub const fn with_offscreen_pool_budget(mut self, bytes: usize) -> Self {
        self.offscreen_pool_bytes = bytes;
        self
    }

    /// Reserve the declared notification buffers during construction.
    /// By default the bounded UI preset prepares them on first use.
    pub const fn with_event_capacity(mut self, capacity: EventCapacity) -> Self {
        self.event_capacity = Some(capacity);
        self
    }

    /// Maximum number of simultaneously live paths. Slots grow on demand.
    /// Set this to zero to prevent dynamic registration of paths.
    pub const fn with_path_capacity(mut self, capacity: usize) -> Self {
        self.path_capacity = capacity;
        self
    }

    /// Initial motion policy. [`App::set_motion_policy`] also updates live animations.
    pub const fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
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

/// Assemble an application before constructing its world and resources.
/// An unconfigured builder selects the surface's default renderer on build.
#[must_use = "call build or try_build to construct the app"]
pub struct AppBuilder<B: Surface, F = UseDefaultRenderer> {
    backend: B,
    factory: F,
    config: AppConfig,
    fonts: Option<FontManager>,
}

impl<B: Surface> App<B> {
    /// Choose initial settings, fonts, or a renderer for this surface.
    ///
    /// ```
    /// use mirui::prelude::*;
    /// use mirui::surface::framebuf::FramebufSurface;
    ///
    /// let app = App::builder(FramebufSurface::headless(128, 64))
    ///     .with_config(AppConfig::default().with_path_capacity(8))
    ///     .try_build().unwrap();
    /// ```
    pub fn builder(backend: B) -> AppBuilder<B> {
        AppBuilder {
            backend,
            factory: UseDefaultRenderer,
            config: AppConfig::default(),
            fonts: None,
        }
    }
}

impl<B: Surface, F> AppBuilder<B, F> {
    /// Select a renderer for the supplied surface.
    pub fn with_factory<G: RendererFactory<B>>(
        self,
        factory: G,
    ) -> AppBuilder<B, ExplicitRenderer<G>> {
        AppBuilder {
            backend: self.backend,
            factory: ExplicitRenderer(factory),
            config: self.config,
            fonts: self.fonts,
        }
    }

    /// Supply the entire initial configuration.
    pub fn with_config(mut self, config: AppConfig) -> Self {
        self.config = config;
        self
    }

    /// Supply a font manager including its own fallback and cache budget.
    /// Omitting this uses the embedded bitmap font. To change the manager
    /// on a running app, use [`App::set_fonts`].
    pub fn with_fonts(mut self, fonts: FontManager) -> Self {
        self.fonts = Some(fonts);
        self
    }
}

// On bare metal, inline both build paths through to the caller. This lets
// constant configs drop event and text reservations even at opt-level "z".
//
// `ResolveRenderer` resolves `UseDefaultRenderer` to `DefaultRenderer` only on
// the default path, so switching renderers dead-code-eliminates the default one.
impl<B: Surface, F: ResolveRenderer<B>> AppBuilder<B, F> {
    /// Construct the app.
    ///
    /// # Panics
    /// Panics if [`Self::try_build`] rejects the configuration.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn build(self) -> App<B, F::Factory> {
        // Keep nested command and payload error formatters out of small firmware.
        self.try_build()
            .unwrap_or_else(|_| panic!("invalid app configuration, use try_build for details"))
    }

    /// Validate resource declarations and construct the app with its final settings.
    #[cfg_attr(target_os = "none", inline(always))]
    pub fn try_build(self) -> Result<App<B, F::Factory>, AppConfigError> {
        let Self {
            backend,
            factory,
            config,
            fonts,
        } = self;
        let factory = factory.resolve(&backend);
        let events = config
            .event_capacity
            .map(EventCapacity::resolve)
            .transpose()
            .map_err(AppConfigError::Event)?;
        let paths = PathStore::new(config.path_capacity).map_err(AppConfigError::Path)?;
        let (layouts, text_layout_reservation) = match config.text_layout_capacity {
            Some(capacity) => (
                TextLayoutCache::try_new_bounded(config.text_layout_limits, capacity)
                    .map_err(AppConfigError::Text)?,
                TextLayoutReservation::Absolute,
            ),
            None => (
                TextLayoutCache::new(config.text_layout_limits),
                TextLayoutReservation::Unspecified,
            ),
        };
        #[cfg(feature = "std")]
        install_default_log_sink_once();
        let mut world = World::new();
        world.insert_resource(config.motion_policy);
        world.insert_resource(alloc::rc::Rc::new(crate::core::reactive::PaintWake::new()));
        crate::input::event::hit_test::prepare_geometry_tracking(&mut world);
        world.insert_resource(PointerCursor::default());
        world.insert_resource(crate::input::event::RawPointerCapture::default());
        world.insert_resource(GestureSystem::default());
        world.insert_resource(MultiTapTracker::new());
        world.insert_resource(FocusState::default());
        let info = backend.display_info();
        world.insert_resource(info);
        world.insert_resource(backend.safe_area_insets());
        world.insert_resource(ViewRegistry::base());
        world.insert_resource(ThemeCatalog::default());
        world.insert_resource(Theme::default());
        world.insert_resource(fonts.unwrap_or_else(crate::render::font::default_font_manager));
        world.insert_resource(Outputs::<TextGeometry>::with_text_layouts(layouts));
        world.insert_resource(paths);
        world.insert_resource(crate::core::i18n::I18n::default());
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(
            config.offscreen_pool_bytes,
        ));
        world.insert_resource(crate::ui::IdMap::new());
        world.insert_resource(crate::ui::dirty::ExactDirtyRegions::default());
        world.insert_resource(RenderViewport(backend.viewport()));
        world.insert_resource(crate::ui::render_system::LastDirtyRegions(
            DirtyRegions::with_rect_capacity(render_system::DIRTY_PLAN_RECT_CAPACITY),
        ));
        if let Some(limits) = events {
            crate::input::event::runtime::initialize_configured(&mut world, limits)
                .map_err(AppConfigError::Event)?;
        } else {
            crate::input::event::runtime::initialize(&mut world);
        }
        Ok(App {
            world,
            defaults: DefaultSystems::default(),
            sim_timeline_registered: false,
            backend,
            factory,
            root: None,
            systems: SystemScheduler::new(),
            plugins: Vec::new(),
            #[cfg(feature = "perf")]
            perf: None,
            dirty_plan: DirtyRegions::with_rect_capacity(render_system::DIRTY_PLAN_RECT_CAPACITY),
            timing: timing::OperationTiming::default(),
            needs_full_redraw: true,
            resource_wait_revision: None,
            painted_root_hidden: false,
            suspended: false,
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
        })
    }
}
