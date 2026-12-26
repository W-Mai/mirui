//! Application construction through the public authoring surface.

use mirui::anim::MotionPolicy;
use mirui::app::{App, AppConfig, AppConfigError, RendererFactory, SwRendererFactory};
use mirui::core::cache::MaxSize;
use mirui::render::font::{Font, FontManager};
use mirui::render::path::{Path, PathStoreError};
use mirui::surface::{Surface, framebuf::FramebufSurface};

use mirui_test_support::alloc_track as tracking_allocator;
use tracking_allocator::tracked_allocations;

// Without the std feature, concurrent apps share process-wide reactive state.
// Keep unrelated construction and teardown out of each allocation sample.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

// A backend may not have framebuffer access. Only the final factory must match.
fn custom<B: Surface, F: RendererFactory<B>>(
    surface: B,
    factory: F,
    config: AppConfig,
) -> App<B, F> {
    App::builder(surface)
        .config(config)
        .renderer(factory)
        .build()
}

#[test]
fn presets_set_limits_without_reserving_their_maxima() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    use mirui::render::path::PathStore;
    use mirui::text::TextLayoutLimits;

    const DEVICE: AppConfig = AppConfig::mcu_standard();
    const DESKTOP: AppConfig = AppConfig::desktop();
    assert_eq!(
        AppConfig::default(),
        if cfg!(feature = "std") {
            DESKTOP
        } else {
            DEVICE
        }
    );
    assert_eq!(
        DEVICE,
        AppConfig::default()
            .text_layout_limits(TextLayoutLimits::EMBEDDED)
            .path_capacity(PathStore::EMBEDDED_CAPACITY)
            .offscreen_pool_budget(0)
            .drag_drop(false)
    );
    assert_eq!(
        DESKTOP,
        DEVICE
            .text_layout_limits(TextLayoutLimits::HOST)
            .path_capacity(PathStore::HOST_CAPACITY)
            .offscreen_pool_budget(AppConfig::DESKTOP_OFFSCREEN_POOL_BYTES)
            .drag_drop(true)
    );
    assert_eq!(AppConfig::DESKTOP_OFFSCREEN_POOL_BYTES, 64 * 1024 * 1024);

    let startup = |config| {
        let surface = FramebufSurface::headless(16, 16);
        tracking_allocator::tracked_requests(|| drop(App::builder(surface).config(config).build()))
    };
    drop(App::headless(1, 1));
    // Desktop preset enables eager drag-and-drop and the 64 MiB offscreen
    // resource + ledger (2 small metadata allocations, 0 pixels) without
    // reserving path/text maxima.
    let dev = startup(DEVICE);
    let dev_with_dnd = startup(DEVICE.drag_drop(true));
    let desk = startup(DESKTOP);
    let offscreen_metadata =
        size_of::<mirui::ui::Outputs<mirui::ui::WidgetTexture>>() + size_of::<[usize; 8]>();
    assert!(dev.0 < dev_with_dnd.0);
    assert_eq!(desk.0, dev_with_dnd.0 + 2);
    assert!(desk.1 - dev_with_dnd.1 <= offscreen_metadata);

    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .config(DEVICE)
        .build();
    for _ in 0..32 {
        app.paths().insert(Path::new()).unwrap();
    }
    assert_eq!(
        app.paths().insert(Path::new()),
        Err(PathStoreError::Full { capacity: 32 }.into())
    );
}

#[test]
fn config_and_factory_are_independent() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let config = AppConfig::default()
        .motion_policy(MotionPolicy::Reduced)
        .path_capacity(1);
    let mut first = custom(
        FramebufSurface::headless(16, 8),
        SwRendererFactory::affine(),
        config,
    );
    let mut second = App::builder(FramebufSurface::headless(16, 8))
        .renderer(SwRendererFactory::affine())
        .config(config)
        .try_build()
        .unwrap();
    for app in [&mut first, &mut second] {
        assert_eq!(app.motion_policy(), MotionPolicy::Reduced);
        assert_eq!(app.viewport(), App::headless(16, 8).viewport());
        app.set_motion_policy(MotionPolicy::Normal);
        assert_eq!(app.motion_policy(), MotionPolicy::Normal);
        let path = app.paths().insert(Path::new()).unwrap();
        assert_eq!(
            app.paths().insert(Path::new()),
            Err(PathStoreError::Full { capacity: 1 }.into())
        );
        app.paths().remove(path).unwrap();
    }
}

#[test]
fn unconfigured_builder_leaves_out_software_scratch_and_rasterizer() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let surface = || FramebufSurface::headless(12, 10);
    let pending = App::builder(surface());
    let selected = App::builder(surface()).renderer(SwRendererFactory::affine());
    assert!(size_of_val(&pending) < size_of_val(&selected));
    let mut app = pending.try_build().unwrap();
    assert_eq!(app.viewport(), selected.build().viewport());
    let root = app.spawn_root().id();
    app.render().unwrap();
    assert_eq!(app.root(), Some(root));
}

#[test]
fn invalid_capacity_returns_before_allocating_app_resources() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let surface = FramebufSurface::headless(1, 1);
    assert_eq!(
        tracked_allocations(|| {
            let result = App::builder(surface)
                .config(AppConfig::default().path_capacity(usize::MAX))
                .try_build();
            assert!(matches!(
                result,
                Err(AppConfigError::Path(PathStoreError::CapacityOverflow))
            ));
        }),
        0
    );
}

#[test]
fn building_defers_setup_and_constructs_only_the_selected_fonts() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    // Do process-global setup before comparing otherwise identical builds.
    drop(App::headless(1, 1));
    let surface = || FramebufSurface::headless(12, 10);
    let a = surface();
    let b = surface();
    let c = surface();
    let fonts = || FontManager::new(MaxSize::Unbound, Font::default());
    let mut deferred = None;
    let supplied = fonts();
    assert_eq!(
        tracked_allocations(|| {
            deferred = Some(App::builder(a).fonts(supplied).config(AppConfig::default()));
        }),
        0
    );
    let supplied = tracked_allocations(|| drop(deferred.unwrap().build()));
    let defaults = tracked_allocations(|| drop(App::new(b)));
    let configured = tracked_allocations(|| drop(App::builder(c).fonts(fonts()).build()));
    assert_eq!(defaults, configured);
    assert!(supplied < defaults);
}

#[test]
fn explicit_event_capacity_is_validated_before_allocating_resources() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    use mirui::app::{EventCapacity, EventCapacityError};
    use mirui::ui::widgets::progress_bar::ValueChanged;

    let events = EventCapacity::new().notifications::<ValueChanged>(1);
    for (capacity, expected) in [
        (events, EventCapacityError::MissingFlushLimit),
        (
            events.notifications::<ValueChanged>(usize::MAX),
            EventCapacityError::SizeOverflow,
        ),
    ] {
        let surface = FramebufSurface::headless(1, 1);
        assert_eq!(
            tracked_allocations(|| {
                let result = App::builder(surface)
                    .config(AppConfig::default().event_capacity(capacity))
                    .try_build();
                assert_eq!(result.err(), Some(AppConfigError::Event(expected)));
            }),
            0
        );
    }
    let surface = FramebufSurface::headless(1, 1);
    App::builder(surface)
        .config(AppConfig::default().event_capacity(events.flush_limit(1)))
        .try_build()
        .unwrap();
}

#[test]
fn offscreen_budget_does_not_reserve_pixel_storage_at_startup() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    drop(App::headless(1, 1));
    let build = |config| {
        let surface = FramebufSurface::headless(16, 16);
        tracking_allocator::tracked_requests(|| drop(App::builder(surface).config(config).build()))
    };
    let disabled = build(AppConfig::default().offscreen_pool_budget(0));
    let small = build(AppConfig::default().offscreen_pool_budget(1));
    let large = build(AppConfig::default().offscreen_pool_budget(64 * 1024 * 1024));
    // A zero budget omits the offscreen output resource altogether; a nonzero
    // budget creates the resource and shared ledger without reserving pixels.
    let offscreen_metadata =
        size_of::<mirui::ui::Outputs<mirui::ui::WidgetTexture>>() + size_of::<[usize; 8]>();
    assert_eq!(small, large);
    assert_eq!(large.0, disabled.0 + 2);
    assert!(large.1 - disabled.1 <= offscreen_metadata);
}

#[test]
fn text_limits_and_absolute_reservations_are_order_independent() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    use mirui::text::{TextLayoutCapacity, TextLayoutError, TextLayoutLimits};
    let one = TextLayoutCapacity {
        layout_slots: 1,
        ..Default::default()
    };
    let low = TextLayoutLimits::HOST.with_cache_bytes(0);
    for config in [
        AppConfig::default()
            .text_layout_limits(low)
            .text_layout_capacity(one),
        AppConfig::default()
            .text_layout_capacity(one)
            .text_layout_limits(low),
    ] {
        let build = |config| {
            App::builder(FramebufSurface::headless(16, 16))
                .config(config)
                .try_build()
        };
        assert!(matches!(
            build(config),
            Err(AppConfigError::Text(TextLayoutError::CacheBudget {
                budget: 0,
                ..
            }))
        ));
        let mut app = build(config.text_layout_limits(TextLayoutLimits::HOST)).unwrap();
        assert_eq!(
            app.require_text_layout_capacity(one).err(),
            Some(TextLayoutError::ConfigurationConflict)
        );
    }
}

#[test]
fn builder_installs_default_systems_clock_theme_and_order_independent_plugins() {
    use mirui::anim::PropertyAnimationPool;
    use mirui::app::plugin::{Plugin, PluginContext};
    use mirui::ecs::MonoClock;
    use mirui::ui::Theme;
    use std::cell::Cell;
    use std::rc::Rc;

    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    struct Built(Rc<Cell<bool>>);
    impl Plugin for Built {
        fn build(&mut self, _: &mut PluginContext<'_>) {
            self.0.set(true);
        }
    }

    let built = Rc::new(Cell::new(false));
    // Plugin registered BEFORE `.affine()` must still compile and execute on build.
    let app = App::builder(FramebufSurface::headless(16, 16))
        .theme(Theme::light())
        .plugin(Built(Rc::clone(&built)))
        .affine()
        .build();
    assert!(built.get());
    assert!(
        !app.factory.rasterizer().supports_projective(),
        "explicit .affine() selects 2D software rasterizer"
    );
    assert!(
        app.systems.iter().any(|s| s.name == "sync_delta_time_ms"),
        "default systems are installed automatically"
    );
    assert!(
        app.world.resource::<PropertyAnimationPool>().is_none(),
        "animation pool is installed on demand"
    );
    assert!(
        app.world.resource::<MonoClock>().is_some(),
        "std auto-installs MonoClock"
    );
    assert_eq!(
        app.world.resource::<Theme>().unwrap().name(),
        Theme::light().name()
    );

    // Explicit `.projective()` selects 3D software rasterizer without naming SwRendererFactory.
    let proj = App::builder(FramebufSurface::headless(16, 16))
        .projective()
        .without_default_systems()
        .build();
    assert!(proj.factory.rasterizer().supports_projective());
    assert!(
        proj.systems.iter().next().is_none(),
        "without_default_systems skips standard systems"
    );
    assert!(
        proj.world.resource::<PropertyAnimationPool>().is_none(),
        "without_default_systems skips standard systems"
    );

    // Custom clock and headless manual clock both work deterministically.
    fn custom_ns() -> u64 {
        42_000_000
    }
    let custom = App::builder(FramebufSurface::headless(16, 16))
        .clock(custom_ns)
        .build();
    assert_eq!(
        custom.world.resource::<MonoClock>().unwrap().now_ns(),
        42_000_000
    );

    let mut manual = App::builder(FramebufSurface::headless(16, 16))
        .manual_clock()
        .build();
    assert_eq!(manual.world.resource::<MonoClock>().unwrap().now_ns(), 0);
    manual.advance_ms(25);
    assert_eq!(
        manual.world.resource::<MonoClock>().unwrap().now_ns(),
        25_000_000
    );

    let mut headless = App::headless(16, 16);
    assert!(headless.world.resource::<MonoClock>().is_none());
    headless.advance_ms(25);
    assert_eq!(
        headless.world.resource::<MonoClock>().unwrap().now_ns(),
        25_000_000
    );
}

#[test]
fn app_setters_chain_and_preludes_cover_authoring_and_backends() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());

    mod app_authoring {
        use mirui::prelude::*;

        struct NoopPlugin;
        impl Plugin for NoopPlugin {
            fn build(&mut self, _cx: &mut PluginContext<'_>) {}
        }

        pub fn verify() {
            let mut dma = [0u8; 16 * 16 * 4];
            let surface = FramebufSurface::from_buffer(
                &mut dma[..],
                16,
                16,
                mirui::render::texture::ColorFormat::RGBA8888,
                |_, _| {},
            )
            .build()
            .expect("borrowed buffer fits");
            let mut app = App::builder(surface)
                .config(
                    AppConfig::mcu_standard()
                        .text_layout_limits(TextLayoutLimits::EMBEDDED)
                        .text_layout_capacity(TextLayoutCapacity::default())
                        .text_engine(TextEngine::SIMPLE),
                )
                .text_engine(TextEngine::FULL)
                .fonts(FontManager::new(MaxSize::Unbound, Font::default()))
                .plugin(NoopPlugin)
                .plugin(mirui::prelude::plugin::AutoSuspendPlugin)
                .max_fps(60)
                .sleep(|_| {})
                .affine()
                .build();
            let _: FpsLimit = FpsLimit::capped(60);
            assert_eq!(app.max_fps(), Some(60));
            let root = app.spawn_root().id();
            app.set_fonts(FontManager::new(MaxSize::Unbound, Font::default()))
                .set_motion_policy(MotionPolicy::Reduced)
                .set_max_fps(None)
                .set_root(root);
            assert_eq!(app.max_fps(), None);
            assert_eq!(app.motion_policy(), MotionPolicy::Reduced);
            assert_eq!(app.root(), Some(root));
            assert!(!SwRasterizer::AFFINE.supports_projective());

            #[cfg(feature = "std")]
            {
                let opts = WindowOptions::new()
                    .title("Prelude")
                    .size(320, 240)
                    .window_mode(WindowMode::Windowed);
                assert_eq!(opts.title, "Prelude");
                let _msaa = Msaa::Samples(4);
            }

            assert_eq!(app.try_step(), Ok(StepOutcome::Presented));
            let _runner: Runner<_, _> = app.into_runner();
        }
    }

    mod custom_backend {
        use mirui::prelude::backend::*;
        use mirui::types::{Fixed, PhysicalRect};

        struct CustomFb {
            pixels: [u8; 8 * 8 * 4],
        }

        impl Surface for CustomFb {
            fn display_info(&self) -> DisplayInfo {
                DisplayInfo {
                    width: 8,
                    height: 8,
                    scale: Fixed::ONE,
                    format: ColorFormat::RGBA8888,
                }
            }

            fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
                Ok(())
            }

            fn poll_event(&mut self) -> Option<InputEvent> {
                None
            }

            fn persistence(&self) -> BackbufferPersistence {
                BackbufferPersistence::Persistent
            }

            fn redraw_strategy(&self) -> RedrawStrategy {
                RedrawStrategy::BoundingBox
            }
        }

        impl FramebufferAccess for CustomFb {
            fn framebuffer(&mut self) -> Texture<'_> {
                Texture::new(&mut self.pixels, 8, 8, ColorFormat::RGBA8888).expect("valid")
            }
        }

        impl DefaultRenderer for CustomFb {
            type Factory = SwRendererFactory;

            fn default_renderer(&self) -> Self::Factory {
                SwRendererFactory::affine()
            }
        }

        pub fn verify() {
            let mut app = mirui::app::App::new(CustomFb {
                pixels: [0; 8 * 8 * 4],
            });
            let _ = app.spawn_root().id();
            app.render().unwrap();
            let err: FramebufError = FramebufSurface::from_buffer(
                &mut [0u8; 2][..],
                8,
                8,
                ColorFormat::RGBA8888,
                |_, _| {},
            )
            .build()
            .err()
            .unwrap();
            assert!(matches!(err, FramebufError::BufferTooSmall { .. }));
            fn _assert_cache_inspect<T: CacheInspect>() {}
            let _ = SwRasterizer::PROJECTIVE;
        }
    }

    app_authoring::verify();
    custom_backend::verify();
}

#[test]
fn text_engine_builder_precedence_is_order_independent() {
    use mirui::render::RenderError;
    use mirui::text::{TextEngine, TextLayoutError};
    use mirui::ui::render_system::TextLayoutFailureKind;
    use mirui::ui::widgets::{ParagraphStyle, Text, TextAlign};

    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let check = |mut app: App<_>, expect_simple: bool| {
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            cx.spawn(Text::new("AB CD").with_paragraph(ParagraphStyle {
                align: TextAlign::Justify,
                ..ParagraphStyle::default()
            }))
        });
        let result = app.render();
        if expect_simple {
            assert_eq!(result, Err(RenderError::TextLayout));
            assert_eq!(
                app.last_text_layout_failure().map(|f| f.kind),
                Some(TextLayoutFailureKind::Text(
                    TextLayoutError::UnsupportedCapability
                ))
            );
        } else {
            assert_eq!(result, Ok(()));
        }
    };

    // Builder `.text_engine(SIMPLE)` wins even if `.config(...)` follows with `FULL`.
    check(
        App::builder(FramebufSurface::headless(64, 32))
            .text_engine(TextEngine::SIMPLE)
            .config(AppConfig::desktop().text_engine(TextEngine::FULL))
            .build(),
        true,
    );
    // Builder `.text_engine(FULL)` wins over `AppConfig::text_engine(SIMPLE)`.
    check(
        App::builder(FramebufSurface::headless(64, 32))
            .config(AppConfig::mcu_standard().text_engine(TextEngine::SIMPLE))
            .text_engine(TextEngine::FULL)
            .build(),
        false,
    );
    // `AppConfig::text_engine(SIMPLE)` alone activates `SIMPLE`.
    check(
        App::builder(FramebufSurface::headless(64, 32))
            .config(AppConfig::mcu_standard().text_engine(TextEngine::SIMPLE))
            .build(),
        true,
    );
}

#[test]
fn fonts_typestate_composes_in_any_builder_order() {
    use mirui::app::SwRendererFactory;
    use mirui::render::{SwQuality, SwRasterizer};
    use mirui::text::TextEngine;

    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let make_fonts = || FontManager::new(MaxSize::Unbound, Font::default());

    let _ = App::builder(FramebufSurface::headless(16, 16))
        .fonts(make_fonts())
        .rasterizer(SwRasterizer::BASIC.with_arc())
        .sw_quality(SwQuality::CRISP)
        .text_engine(TextEngine::SIMPLE)
        .build();

    let _ = App::builder(FramebufSurface::headless(16, 16))
        .rasterizer(SwRasterizer::BASIC)
        .sw_quality(SwQuality::FAST)
        .text_engine(TextEngine::SIMPLE)
        .fonts(make_fonts())
        .build();

    let _ = App::builder(FramebufSurface::headless(16, 16))
        .fonts(make_fonts())
        .affine()
        .projective()
        .build();

    let _ = App::builder(FramebufSurface::headless(16, 16))
        .renderer(SwRendererFactory::affine())
        .fonts(make_fonts())
        .build();

    let _ = App::builder(FramebufSurface::headless(16, 16))
        .fonts(make_fonts())
        .renderer(SwRendererFactory::affine())
        .build();
}

#[test]
fn renderer_factory_default_fonts_and_surface_suspend_hooks() {
    use mirui::core::cache::MaxSize;
    use mirui::render::factory::{
        ActiveFlush, DefaultRenderer, FramePaintContext, FullFrameFactory, PresentError,
        PresentTimings, RendererFactory, SwRendererFactory, present_full_frame,
        snapshot_full_frame,
    };
    use mirui::render::font::{
        Font, FontFaceId, FontManager, FontMetrics, FontProvider, GlyphId, RasterGlyph,
    };
    use mirui::render::texture::{ColorFormat, Texture};
    use mirui::render::{RenderError, Renderer, SwRenderer};
    use mirui::surface::{DisplayInfo, FramebufferAccess, InputEvent, Surface};
    use mirui::types::{Fixed, PhysicalRect, Viewport};
    use std::cell::Cell;
    use std::rc::Rc;

    struct MarkerFont(FontFaceId);
    impl FontProvider for MarkerFont {
        fn face_id(&self) -> FontFaceId {
            self.0
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            Some(GlyphId::new(ch as u16))
        }
        fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
            Some(Fixed::ONE)
        }
        fn raster(
            &self,
            _glyph: GlyphId,
            _layout_ppem: u16,
            _output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            None
        }
        fn metrics(&self, _ppem: u16) -> FontMetrics {
            FontMetrics {
                ascender: Fixed::ONE,
                descender: Fixed::ZERO,
                line_height: Fixed::ONE,
            }
        }
    }

    struct HookedSurface {
        pixels: [u8; 8 * 8 * 4],
        suspends: Rc<Cell<u32>>,
        resumes: Rc<Cell<u32>>,
    }

    impl Surface for HookedSurface {
        fn display_info(&self) -> DisplayInfo {
            DisplayInfo {
                width: 8,
                height: 8,
                scale: Fixed::ONE,
                format: ColorFormat::RGBA8888,
            }
        }
        fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
            Ok(())
        }
        fn poll_event(&mut self) -> Option<InputEvent> {
            None
        }
        fn on_suspend(&mut self) {
            self.suspends.set(self.suspends.get() + 1);
        }
        fn on_resume(&mut self) {
            self.resumes.set(self.resumes.get() + 1);
        }
    }

    impl FramebufferAccess for HookedSurface {
        fn framebuffer(&mut self) -> Texture<'_> {
            Texture::new(&mut self.pixels, 8, 8, ColorFormat::RGBA8888).expect("valid")
        }
    }

    struct PairedFactory {
        inner: SwRendererFactory,
        face: FontFaceId,
    }

    impl FullFrameFactory<HookedSurface> for PairedFactory {
        type Renderer<'a> = SwRenderer<'a>;

        fn make<'a>(
            &'a mut self,
            backend: &'a mut HookedSurface,
            transform: &Viewport,
        ) -> Self::Renderer<'a> {
            self.inner.make(backend, transform)
        }
    }

    impl RendererFactory<HookedSurface> for PairedFactory {
        fn present_frame(
            &mut self,
            flush: ActiveFlush<'_, HookedSurface>,
            viewport: &Viewport,
            plan: &mirui::ui::dirty::DirtyRegions,
            physical: &[PhysicalRect],
            clock_ns: Option<fn() -> u64>,
            paint: &mut FramePaintContext<'_>,
        ) -> Result<PresentTimings, PresentError> {
            present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
        }

        fn snapshot_frame<R>(
            &mut self,
            flush: ActiveFlush<'_, HookedSurface>,
            viewport: &Viewport,
            plan: &mirui::ui::dirty::DirtyRegions,
            area: PhysicalRect,
            clock_ns: Option<fn() -> u64>,
            paint: &mut FramePaintContext<'_>,
            readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
        ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
            snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
        }

        fn default_fonts(&self) -> Option<FontManager> {
            Some(FontManager::new(
                MaxSize::Unbound,
                Font::from_provider("marker", 1, Rc::new(MarkerFont(self.face))),
            ))
        }
    }

    impl DefaultRenderer for HookedSurface {
        type Factory = PairedFactory;

        fn default_renderer(&self) -> Self::Factory {
            PairedFactory {
                inner: SwRendererFactory::affine(),
                face: FontFaceId::new(77),
            }
        }
    }

    let suspends = Rc::new(Cell::new(0));
    let resumes = Rc::new(Cell::new(0));
    let mut app = App::new(HookedSurface {
        pixels: [0; 8 * 8 * 4],
        suspends: Rc::clone(&suspends),
        resumes: Rc::clone(&resumes),
    });
    assert_eq!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resolve("default")
            .face_id(),
        FontFaceId::new(77)
    );

    // Explicit `.fonts(...)` overrides `RendererFactory::default_fonts`.
    let overridden = App::builder(HookedSurface {
        pixels: [0; 8 * 8 * 4],
        suspends: Rc::clone(&suspends),
        resumes: Rc::clone(&resumes),
    })
    .fonts(FontManager::new(
        MaxSize::Unbound,
        Font::from_provider("override", 1, Rc::new(MarkerFont(FontFaceId::new(88)))),
    ))
    .build();
    assert_eq!(
        overridden
            .world
            .resource::<FontManager>()
            .unwrap()
            .resolve("default")
            .face_id(),
        FontFaceId::new(88)
    );

    // `while_suspended` calls `Surface::on_suspend` and `Surface::on_resume` around the closure.
    let val = app.while_suspended(|| {
        assert_eq!(suspends.get(), 1);
        assert_eq!(resumes.get(), 0);
        42
    });
    assert_eq!(val, 42);
    assert_eq!(suspends.get(), 1);
    assert_eq!(resumes.get(), 1);
    assert!(!app.is_suspended());

    // `while_suspended` resumes even when the closure unwinds!
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.while_suspended(|| -> () { panic!("boom") });
    }));
    assert!(panicked.is_err());
    assert_eq!(suspends.get(), 2);
    assert_eq!(resumes.get(), 2);
    assert!(!app.is_suspended());
}
