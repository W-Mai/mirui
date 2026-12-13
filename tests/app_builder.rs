//! Application construction through the public authoring surface.

use mirui::anim::MotionPolicy;
use mirui::app::{App, AppConfig, AppConfigError, RendererFactory, SwRendererFactory};
use mirui::core::cache::MaxSize;
use mirui::render::font::{Font, FontManager};
use mirui::render::path::{Path, PathStoreError};
use mirui::surface::{Surface, framebuf::FramebufSurface};

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;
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
        .with_config(config)
        .with_factory(factory)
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
            .with_text_layout_limits(TextLayoutLimits::EMBEDDED)
            .with_path_capacity(PathStore::EMBEDDED_CAPACITY)
    );
    assert_eq!(
        DESKTOP,
        DEVICE
            .with_text_layout_limits(TextLayoutLimits::HOST)
            .with_path_capacity(PathStore::HOST_CAPACITY)
    );

    let startup = |config| {
        let surface = FramebufSurface::headless(16, 16);
        tracking_allocator::tracked_requests(|| {
            drop(App::builder(surface).with_config(config).build())
        })
    };
    drop(App::headless(1, 1));
    assert_eq!(startup(DEVICE), startup(DESKTOP));

    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .with_config(DEVICE)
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
        .with_motion_policy(MotionPolicy::Reduced)
        .with_path_capacity(1);
    let mut first = custom(
        FramebufSurface::headless(16, 8),
        SwRendererFactory::affine(),
        config,
    );
    let mut second = App::builder(FramebufSurface::headless(16, 8))
        .with_factory(SwRendererFactory::affine())
        .with_config(config)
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
    let selected = App::builder(surface()).with_factory(SwRendererFactory::affine());
    assert!(size_of_val(&pending) < size_of_val(&selected));
    let mut app = pending.try_build().unwrap();
    assert_eq!(app.viewport(), selected.build().viewport());
    let root = app.spawn_root().id();
    app.render().unwrap();
    assert_eq!(app.root, Some(root));
}

#[test]
fn invalid_capacity_returns_before_allocating_app_resources() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let surface = FramebufSurface::headless(1, 1);
    assert_eq!(
        tracked_allocations(|| {
            let result = App::builder(surface)
                .with_config(AppConfig::default().with_path_capacity(usize::MAX))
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
            deferred = Some(
                App::builder(a)
                    .with_fonts(supplied)
                    .with_config(AppConfig::default()),
            );
        }),
        0
    );
    let supplied = tracked_allocations(|| drop(deferred.unwrap().build()));
    let defaults = tracked_allocations(|| drop(App::new(b)));
    let configured = tracked_allocations(|| drop(App::builder(c).with_fonts(fonts()).build()));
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
                    .with_config(AppConfig::default().with_event_capacity(capacity))
                    .try_build();
                assert_eq!(result.err(), Some(AppConfigError::Event(expected)));
            }),
            0
        );
    }
    let surface = FramebufSurface::headless(1, 1);
    App::builder(surface)
        .with_config(AppConfig::default().with_event_capacity(events.flush_limit(1)))
        .try_build()
        .unwrap();
}

#[test]
fn offscreen_budget_does_not_reserve_pixel_storage_at_startup() {
    let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    drop(App::headless(1, 1));
    let build = |config| {
        let surface = FramebufSurface::headless(16, 16);
        tracking_allocator::tracked_requests(|| {
            drop(App::builder(surface).with_config(config).build())
        })
    };
    let disabled = build(AppConfig::default());
    let small = build(AppConfig::default().with_offscreen_pool_budget(1));
    let large = build(AppConfig::default().with_offscreen_pool_budget(8 * 1024 * 1024));
    // A nonzero budget creates one shared ledger. Neither size allocates pixels.
    assert_eq!(small, large);
    assert_eq!(large.0, disabled.0 + 1);
    assert!(large.1 - disabled.1 <= size_of::<[usize; 8]>());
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
            .with_text_layout_limits(low)
            .with_text_layout_capacity(one),
        AppConfig::default()
            .with_text_layout_capacity(one)
            .with_text_layout_limits(low),
    ] {
        let build = |config| {
            App::builder(FramebufSurface::headless(16, 16))
                .with_config(config)
                .try_build()
        };
        assert!(matches!(
            build(config),
            Err(AppConfigError::Text(TextLayoutError::CacheBudget {
                budget: 0,
                ..
            }))
        ));
        let mut app = build(config.with_text_layout_limits(TextLayoutLimits::HOST)).unwrap();
        assert_eq!(
            app.require_text_layout_capacity(one).err(),
            Some(TextLayoutError::ConfigurationConflict)
        );
    }
}
