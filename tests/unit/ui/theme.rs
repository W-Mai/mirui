use super::*;

#[test]
fn dark_primary_pinned() {
    assert_eq!(
        Theme::dark().resolve(ColorToken::Primary),
        Color::rgb(88, 166, 255),
    );
}

#[test]
fn bundled_themes_expose_stable_identity() {
    let dark = Theme::dark();
    assert_eq!(dark.id().as_str(), "dark");
    assert_eq!(dark.name(), "Dark");
    assert!(!dark.description().is_empty());

    let light = Theme::light();
    assert_eq!(light.id().as_str(), "light");
    assert_eq!(light.name(), "Light");
}

#[test]
fn custom_theme_metadata_is_all_borrowed() {
    let theme = Theme::dark().with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"));
    assert_eq!(theme.info().id.as_str(), "ocean");
    assert_eq!(theme.info().name, "Ocean");
}

#[test]
fn edit_mutates_active_theme_and_invalidates_root() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert_resource(super::super::WidgetRoot(root));
    world.insert_resource(Theme::dark());

    assert!(edit(&mut world, |theme| {
        theme.set(ColorToken::Primary, Color::rgb(1, 2, 3));
    }));
    assert_eq!(
        world
            .resource::<Theme>()
            .unwrap()
            .resolve(ColorToken::Primary),
        Color::rgb(1, 2, 3)
    );
    assert!(world.get::<crate::ui::dirty::Dirty>(root).is_some());
}

#[test]
fn default_is_dark() {
    let d = Theme::default();
    let dark = Theme::dark();
    for token in [
        ColorToken::Primary,
        ColorToken::OnPrimary,
        ColorToken::Surface,
        ColorToken::OnSurface,
        ColorToken::Success,
    ] {
        assert_eq!(d.resolve(token), dark.resolve(token));
    }
}

#[test]
fn custom_token_round_trip() {
    const BRAND: ColorToken = ColorToken::custom("brand_red");
    let mut t = Theme::dark();
    assert_eq!(t.resolve(BRAND), MISSING_TOKEN_FALLBACK);
    t.set(BRAND, Color::rgb(220, 60, 70));
    assert_eq!(t.resolve(BRAND), Color::rgb(220, 60, 70));
    t.unset(BRAND);
    assert_eq!(t.resolve(BRAND), MISSING_TOKEN_FALLBACK);
}

#[test]
fn set_chain_returns_self() {
    const A: ColorToken = ColorToken::custom("a");
    const B: ColorToken = ColorToken::custom("b");
    let mut t = Theme::dark();
    t.set(A, Color::rgb(1, 0, 0)).set(B, Color::rgb(0, 1, 0));
    assert_eq!(t.resolve(A), Color::rgb(1, 0, 0));
    assert_eq!(t.resolve(B), Color::rgb(0, 1, 0));
}

#[test]
fn themed_color_raw_ignores_theme() {
    let dark = Theme::dark();
    let light = Theme::light();
    let red = ThemedColor::Raw(Color::rgb(255, 0, 0));
    assert_eq!(red.resolve(&dark), Color::rgb(255, 0, 0));
    assert_eq!(red.resolve(&light), Color::rgb(255, 0, 0));
}

#[test]
fn themed_color_token_follows_theme() {
    let dark = Theme::dark();
    let light = Theme::light();
    let primary = ThemedColor::Token(ColorToken::Primary);
    assert_eq!(primary.resolve(&dark), Color::rgb(88, 166, 255));
    assert_eq!(primary.resolve(&light), Color::rgb(0, 100, 200));
}

#[test]
fn from_color_and_token() {
    let from_color: ThemedColor = Color::rgb(1, 2, 3).into();
    assert!(matches!(from_color, ThemedColor::Raw(_)));
    let from_token: ThemedColor = ColorToken::Surface.into();
    assert!(matches!(
        from_token,
        ThemedColor::Token(ColorToken::Surface)
    ));
}

#[test]
fn set_builtin_overrides_resolve() {
    let mut t = Theme::dark();
    t.set(ColorToken::Primary, Color::rgb(255, 0, 0));
    assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(255, 0, 0));
}

#[test]
fn unset_builtin_is_noop() {
    let mut t = Theme::dark();
    let before = t.resolve(ColorToken::Primary);
    t.unset(ColorToken::Primary);
    assert_eq!(t.resolve(ColorToken::Primary), before);
}

#[test]
fn with_chain_owning() {
    const ACCENT: ColorToken = ColorToken::custom("accent");
    let t = Theme::dark()
        .with(ColorToken::Primary, Color::rgb(255, 0, 0))
        .with(ACCENT, Color::rgb(0, 200, 0));
    assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(255, 0, 0));
    assert_eq!(t.resolve(ACCENT), Color::rgb(0, 200, 0));
    // untouched builtins keep their dark default
    assert_eq!(t.resolve(ColorToken::Surface), Theme::dark().surface);
}

#[test]
fn with_many_iterates_all_pairs() {
    let pairs = [
        (ColorToken::Primary, Color::rgb(1, 1, 1)),
        (ColorToken::Surface, Color::rgb(2, 2, 2)),
        (ColorToken::custom("brand"), Color::rgb(3, 3, 3)),
    ];
    let t = Theme::dark().with_many(pairs);
    assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(1, 1, 1));
    assert_eq!(t.resolve(ColorToken::Surface), Color::rgb(2, 2, 2));
    assert_eq!(t.resolve(ColorToken::custom("brand")), Color::rgb(3, 3, 3));
}

#[test]
fn resolve_in_enabled_falls_through() {
    let t = Theme::dark();
    for tok in [
        ColorToken::Primary,
        ColorToken::OnSurface,
        ColorToken::SurfaceVariant,
        ColorToken::Outline,
    ] {
        assert_eq!(t.resolve_in(tok, WidgetState::Enabled), t.resolve(tok));
    }
}

#[test]
fn resolve_in_disabled_text_blends_38() {
    let t = Theme::dark();
    let expected = t.surface.blend_with(t.on_surface, Fixed::from_f32(0.38));
    assert_eq!(
        t.resolve_in(ColorToken::OnSurface, WidgetState::Disabled),
        expected
    );
}

#[test]
fn resolve_in_disabled_container_blends_12() {
    let t = Theme::dark();
    let expected = t.surface.blend_with(t.on_surface, Fixed::from_f32(0.12));
    assert_eq!(
        t.resolve_in(ColorToken::Primary, WidgetState::Disabled),
        expected
    );
    assert_eq!(
        t.resolve_in(ColorToken::SurfaceVariant, WidgetState::Disabled),
        expected
    );
}

#[test]
fn resolve_in_outline_unchanged_when_disabled() {
    let t = Theme::dark();
    assert_eq!(
        t.resolve_in(ColorToken::Outline, WidgetState::Disabled),
        t.resolve(ColorToken::Outline),
    );
}

#[test]
fn themed_color_raw_passes_through_when_enabled() {
    let t = Theme::dark();
    let raw = ThemedColor::Raw(Color::rgb(7, 8, 9));
    assert_eq!(
        raw.resolve_in(&t, WidgetState::Enabled),
        Color::rgb(7, 8, 9)
    );
}

#[test]
fn themed_color_raw_blends_38_when_disabled() {
    let t = Theme::dark();
    let raw_color = Color::rgb(248, 81, 73);
    let expected = t.surface.blend_with(raw_color, Fixed::from_f32(0.38));
    assert_eq!(
        ThemedColor::Raw(raw_color).resolve_in(&t, WidgetState::Disabled),
        expected,
    );
}

#[test]
fn resolve_in_hovered_overlays_8_percent() {
    let t = Theme::dark();
    let base = t.resolve(ColorToken::Primary);
    let expected = base.blend_with(t.on_surface, Fixed::from_f32(0.08));
    assert_eq!(
        t.resolve_in(ColorToken::Primary, WidgetState::Hovered),
        expected,
    );
}

#[test]
fn resolve_in_pressed_overlays_12_percent() {
    let t = Theme::dark();
    let base = t.resolve(ColorToken::Primary);
    let expected = base.blend_with(t.on_surface, Fixed::from_f32(0.12));
    assert_eq!(
        t.resolve_in(ColorToken::Primary, WidgetState::Pressed),
        expected,
    );
}

#[test]
fn resolve_in_error_overlays_error_token() {
    let t = Theme::dark();
    let base = t.resolve(ColorToken::Primary);
    let expected = base.blend_with(t.error, Fixed::from_f32(0.16));
    assert_eq!(
        t.resolve_in(ColorToken::Primary, WidgetState::Error),
        expected,
    );
}

#[test]
fn raw_blends_in_hover_press_error() {
    let t = Theme::dark();
    let raw = Color::rgb(100, 200, 50);
    let h = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Hovered);
    assert_eq!(h, raw.blend_with(t.on_surface, Fixed::from_f32(0.08)));
    let p = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Pressed);
    assert_eq!(p, raw.blend_with(t.on_surface, Fixed::from_f32(0.12)));
    let er = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Error);
    assert_eq!(er, raw.blend_with(t.error, Fixed::from_f32(0.16)));
}

#[test]
fn custom_color_token_equality_and_size_invariant() {
    assert_eq!(core::mem::size_of::<ColorTokenKey>(), 8);
    assert_eq!(core::mem::align_of::<ColorTokenKey>(), 4);
    assert_eq!(core::mem::size_of::<ColorToken>(), 12);
    assert_eq!(core::mem::size_of::<ThemedColor>(), 12);
    assert_eq!(core::mem::size_of::<Option<ThemedColor>>(), 12);

    let low = ColorTokenKey(0, u32::MAX);
    let high = ColorTokenKey(1, 0);
    assert!(low < high);
    assert_eq!(low.raw(), u32::MAX as u64);
    assert_eq!(high.raw(), 1u64 << 32);

    let mut theme = Theme::dark();
    let accent = Color::rgb(42, 180, 210);
    let runtime_name = alloc::string::String::from("watch.accent");

    theme.set_custom(&runtime_name, accent);
    let dynamic_token = ColorToken::custom(&runtime_name);
    let static_token = ColorToken::custom("watch.accent");

    assert_eq!(dynamic_token, static_token);
    assert_eq!(theme.resolve(dynamic_token), accent);
    assert_eq!(theme.resolve(static_token), accent);
    assert_eq!(
        ColorToken::from_key(ColorTokenKey::from_str(&runtime_name)),
        dynamic_token
    );

    theme.unset(dynamic_token);
    assert_eq!(theme.resolve(static_token), MISSING_TOKEN_FALLBACK);
    assert_eq!(theme.resolve(dynamic_token), MISSING_TOKEN_FALLBACK);
}

#[test]
fn builtin_theme_catalog_stays_zero_heap_until_mutated() {
    let mut catalog = None;
    let allocs = crate::test_support::tracked_allocations(|| {
        let built = ThemeCatalog::with_builtins();
        assert_eq!(built.len(), 2);
        assert!(!built.is_empty());
        assert_eq!(built.iter().len(), 2);
        assert_eq!(
            built.get("dark").unwrap().resolve(ColorToken::Primary),
            Theme::dark().resolve(ColorToken::Primary)
        );
        assert_eq!(
            built.get("light").unwrap().resolve(ColorToken::Surface),
            Theme::light().resolve(ColorToken::Surface)
        );
        assert!(built.get("missing").is_none());
        let cloned = built.clone();
        assert!(matches!(cloned.storage, Storage::Builtins));
        catalog = Some(built);
    });
    assert_eq!(allocs, 0);
    let mut catalog = catalog.unwrap();
    assert!(matches!(catalog.storage, Storage::Builtins));

    // Overriding a built-in theme materializes storage while preserving entry order.
    let custom_dark = Theme::dark().with(ColorToken::Primary, Color::rgb(12, 34, 56));
    let replaced = catalog.insert(custom_dark);
    assert!(replaced.is_some());
    assert!(matches!(catalog.storage, Storage::Owned(_)));
    let ids: alloc::vec::Vec<&str> = catalog.iter().map(|theme| theme.id().as_str()).collect();
    assert_eq!(ids, alloc::vec!["dark", "light"]);
    assert_eq!(
        catalog.get("dark").unwrap().resolve(ColorToken::Primary),
        Color::rgb(12, 34, 56)
    );

    // Appending a custom theme keeps the existing order intact.
    let ocean = Theme::dark().with_info(ThemeInfo::new("ocean", "Ocean", "Cyan palette"));
    assert!(catalog.insert(ocean).is_none());
    let ids: alloc::vec::Vec<&str> = catalog.iter().map(|theme| theme.id().as_str()).collect();
    assert_eq!(ids, alloc::vec!["dark", "light", "ocean"]);
}

#[test]
fn edit_registered_missing_theme_does_not_materialize_builtins() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert_resource(super::super::WidgetRoot(root));
    world.insert_resource(ThemeCatalog::default());
    world.insert_resource(Theme::dark());

    let mut result = Ok(());
    let allocs = crate::test_support::tracked_allocations(|| {
        result = edit_registered(&mut world, "missing", |theme| {
            theme.set(ColorToken::Primary, Color::rgb(9, 9, 9));
        });
    });
    assert_eq!(allocs, 0);
    assert_eq!(result, Err(ThemeError::NotFound(ThemeId::new("missing"))));
    assert!(matches!(
        world.resource::<ThemeCatalog>().unwrap().storage,
        Storage::Builtins
    ));
    assert!(world.get::<crate::ui::dirty::Dirty>(root).is_none());

    edit_registered(&mut world, "dark", |theme| {
        theme.set(ColorToken::Primary, Color::rgb(11, 22, 33));
    })
    .unwrap();
    assert!(matches!(
        world.resource::<ThemeCatalog>().unwrap().storage,
        Storage::Owned(_)
    ));
    assert_eq!(
        world
            .resource::<Theme>()
            .unwrap()
            .resolve(ColorToken::Primary),
        Color::rgb(11, 22, 33)
    );
    assert_eq!(
        world
            .resource::<ThemeCatalog>()
            .unwrap()
            .get("light")
            .unwrap()
            .resolve(ColorToken::Surface),
        Theme::light().resolve(ColorToken::Surface)
    );
    assert!(world.get::<crate::ui::dirty::Dirty>(root).is_some());
}

#[test]
fn theme_color_scheme_classifies_builtin_and_custom_palettes() {
    assert_eq!(Theme::dark().color_scheme(), ColorScheme::Dark);
    assert_eq!(Theme::light().color_scheme(), ColorScheme::Light);
    assert_eq!(Theme::monochrome().color_scheme(), ColorScheme::Dark);
    assert_eq!(Theme::ansi16().color_scheme(), ColorScheme::Dark);

    let bright = Theme::dark().with(ColorToken::Surface, Color::rgb(240, 240, 240));
    assert_eq!(bright.color_scheme(), ColorScheme::Light);
    let dim = Theme::light().with(ColorToken::Surface, Color::rgb(24, 28, 34));
    assert_eq!(dim.color_scheme(), ColorScheme::Dark);
}

struct SchemeSurface {
    buf: alloc::vec::Vec<u8>,
    initial: Option<ColorScheme>,
    window_themes: alloc::vec::Vec<Option<ColorScheme>>,
}

impl SchemeSurface {
    fn new(initial: Option<ColorScheme>) -> Self {
        Self {
            buf: alloc::vec![0u8; 32 * 32 * 4],
            initial,
            window_themes: alloc::vec::Vec::new(),
        }
    }
}

impl crate::render::factory::DefaultRenderer for SchemeSurface {
    type Factory = crate::render::factory::SwRendererFactory;
    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
    }
}

impl crate::surface::Surface for SchemeSurface {
    fn display_info(&self) -> crate::surface::DisplayInfo {
        crate::surface::DisplayInfo::new(
            32,
            32,
            crate::types::Fixed::ONE,
            crate::render::texture::ColorFormat::RGBA8888,
        )
    }
    fn flush(&mut self, _: crate::types::PhysicalRect) -> Result<(), crate::render::RenderError> {
        Ok(())
    }
    fn poll_event(&mut self) -> Option<crate::surface::InputEvent> {
        None
    }
    fn color_scheme(&self) -> Option<ColorScheme> {
        self.initial
    }
    fn set_window_theme(&mut self, scheme: Option<ColorScheme>) {
        self.window_themes.push(scheme);
    }
}

impl crate::surface::FramebufferAccess for SchemeSurface {
    fn framebuffer(&mut self) -> crate::render::texture::Texture<'_> {
        crate::render::texture::Texture::new(
            &mut self.buf,
            32,
            32,
            crate::render::texture::ColorFormat::RGBA8888,
        )
        .unwrap()
    }
}

#[test]
fn app_defaults_to_system_theme_tracks_live_changes_and_syncs_window_theme() {
    use crate::app::App;
    use crate::surface::InputEvent;
    use alloc::vec;

    // 1. Default builder on a Light host automatically picks "light" and keeps native OS inheritance (None).
    let mut app = App::builder(SchemeSurface::new(Some(ColorScheme::Light))).build();
    assert_eq!(app.theme().id().as_str(), "light");
    assert_eq!(app.system_color_scheme(), Some(ColorScheme::Light));
    assert_eq!(app.backend.window_themes, vec![None]);

    // Live OS switch to Dark switches theme automatically without overriding native window inheritance.
    app.send_input(InputEvent::ColorSchemeChanged(ColorScheme::Dark));
    app.step();
    assert_eq!(app.theme().id().as_str(), "dark");
    assert_eq!(app.system_color_scheme(), Some(ColorScheme::Dark));
    assert_eq!(app.backend.window_themes, vec![None]);

    // Locking an explicit theme exits System mode and locks OS window chrome to match the canvas.
    app.set_theme("light").unwrap();
    assert_eq!(app.theme().id().as_str(), "light");
    assert_eq!(
        app.backend.window_themes,
        vec![None, Some(ColorScheme::Light)]
    );

    // While locked, OS changes update system_color_scheme() without overriding the user's fixed theme.
    app.send_input(InputEvent::ColorSchemeChanged(ColorScheme::Light));
    app.send_input(InputEvent::ColorSchemeChanged(ColorScheme::Dark));
    app.step();
    assert_eq!(app.theme().id().as_str(), "light");
    assert_eq!(app.system_color_scheme(), Some(ColorScheme::Dark));

    // Custom dark/light pair validation catches missing IDs eagerly, then follows OS once registered.
    assert!(
        app.set_theme(ThemeSource::system_pair("studio-dark", "studio-light"))
            .is_err()
    );
    app.register_theme(Theme::dark().with_info(ThemeInfo::new("studio-dark", "Studio Dark", "")))
        .register_theme(Theme::light().with_info(ThemeInfo::new(
            "studio-light",
            "Studio Light",
            "",
        )));
    app.set_theme(ThemeSource::system_pair("studio-dark", "studio-light"))
        .unwrap();
    assert_eq!(app.theme().id().as_str(), "studio-dark");
    assert_eq!(
        app.backend.window_themes,
        vec![None, Some(ColorScheme::Light), None]
    );

    app.send_input(InputEvent::ColorSchemeChanged(ColorScheme::Light));
    app.step();
    assert_eq!(app.theme().id().as_str(), "studio-light");

    // 2. Host without system color scheme (embedded / headless) defaults cleanly to "dark".
    let embedded = App::builder(SchemeSurface::new(None)).build();
    assert_eq!(embedded.theme().id().as_str(), "dark");
    assert_eq!(embedded.system_color_scheme(), None);

    // 3. Explicit fixed initial theme locks OS window chrome immediately at startup.
    let fixed_dark = App::builder(SchemeSurface::new(Some(ColorScheme::Light)))
        .theme(Theme::dark())
        .build();
    assert_eq!(fixed_dark.theme().id().as_str(), "dark");
    assert_eq!(
        fixed_dark.backend.window_themes,
        vec![Some(ColorScheme::Dark)]
    );

    // 4. `commands.set_theme(...)` executed inside an event notification callback
    // syncs OS window chrome in the SAME `step()` tick (not deferred).
    let mut notif_app = App::builder(SchemeSurface::new(Some(ColorScheme::Dark))).build();
    let root = notif_app.spawn_root().id();
    let btn = notif_app.compose(root, |cx| {
        mirui_macros::ui! {
            Button (
                "Light",
                position: crate::ui::layout::Position::Absolute,
                left: 10,
                top: 10,
                width: 80,
                height: 28
            ) on Tap(switch_to_light::callback())
        }
    });
    notif_app.step();
    let count_before = notif_app.backend.window_themes.len();
    let rect = notif_app
        .world
        .get::<crate::ui::ComputedRect>(btn)
        .unwrap()
        .0;
    notif_app.send_input(InputEvent::PointerDown {
        kind: crate::input::event::input::PointerKind::Mouse,
        id: 1,
        button: crate::input::event::input::PointerButton::Primary,
        x: rect.x + crate::types::Fixed::from_int(10),
        y: rect.y + crate::types::Fixed::from_int(10),
    });
    notif_app.send_input(InputEvent::PointerUp {
        kind: crate::input::event::input::PointerKind::Mouse,
        id: 1,
        button: crate::input::event::input::PointerButton::Primary,
        x: rect.x + crate::types::Fixed::from_int(10),
        y: rect.y + crate::types::Fixed::from_int(10),
    });
    notif_app.step();
    assert_eq!(notif_app.theme().id().as_str(), "light");
    assert_eq!(
        notif_app.backend.window_themes.len(),
        count_before + 1,
        "notification commands.set_theme must sync window theme within the same tick"
    );
    assert_eq!(
        notif_app.backend.window_themes.last().copied(),
        Some(Some(ColorScheme::Light))
    );
}

#[crate::event]
fn switch_to_light(commands: commands!()) {
    commands.set_theme("light");
}

#[test]
fn system_pair_activates_when_custom_themes_registered_after_build() {
    use crate::app::App;
    let surface = SchemeSurface::new(Some(ColorScheme::Light));
    let mut app = App::builder(surface)
        .theme(ThemeSource::system_pair("ocean-dark", "ocean-light"))
        .build();
    // Before registration, falls back to built-in light matching OS scheme.
    assert_eq!(app.theme().id().as_str(), "light");

    let ocean_dark = Theme::dark().with_info(ThemeInfo::new("ocean-dark", "Ocean Dark", ""));
    let ocean_light = Theme::light().with_info(ThemeInfo::new("ocean-light", "Ocean Light", ""));

    // Registering the inactive dark half does not override the active light scheme.
    app.register_theme(ocean_dark);
    assert_eq!(app.theme().id().as_str(), "light");

    // Registering the matching light half activates it immediately under System binding.
    app.register_theme(ocean_light);
    assert_eq!(app.theme().id().as_str(), "ocean-light");
}
