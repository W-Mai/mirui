use super::*;
use crate::core::cache::MaxSize;
use crate::render::command::Paint;
use crate::render::path::PathCmd;
use crate::render::raster::FillRule;
use crate::render::renderer::{RenderError, Renderer};
use crate::render::texture::ColorFormat;
use crate::test_support::tracked_allocations;
use crate::ui::theme::WidgetState;
use crate::ui::{Style, Theme};

static RED: [u8; 4] = [255, 0, 0, 255];
static BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn explicit_handles_preserve_value_identity_independently_of_cache_invalidation() {
    let handle = Handle::new(Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap());
    let mut image = None;
    assert_eq!(
        tracked_allocations(|| image = Some(Image::new(handle.clone()))),
        0
    );
    let image = image.unwrap();
    assert_eq!(image.src, ImageSource::from(handle.clone()));
    let other = Handle::new(Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap());
    assert_ne!(image.src, ImageSource::from(other));
    handle.inner.invalid_set(true);
    assert_eq!(
        tracked_allocations(|| {
            let resolved = resolve_image(&image, None).unwrap();
            assert!(resolved.ptr_eq(&handle));
            assert_eq!(resolved.read_pixels().unwrap().bytes(), &RED);
        }),
        0
    );
    assert_eq!(handle.ref_count(), 2);
    drop(image);
    assert_eq!(handle.ref_count(), 1);
    let texture = Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap();
    let mut source = None;
    assert_eq!(
        tracked_allocations(|| source = Some(ImageSource::from(texture))),
        1
    );
    drop(source);
    assert_eq!(tracked_allocations(|| drop(ImageSource::from("static"))), 0);
}

#[test]
fn texture_measurement_bounds_destination_without_resolving_source() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Image::new("unloaded"));
    let measure = view().measurement().expect("image measurement");
    let rect = Rect {
        x: Fixed::from_f32(-2.5),
        y: Fixed::from_f32(3.25),
        w: Fixed::from_int(16),
        h: Fixed::from_int(12),
    };
    let mut measured = None;
    let allocations = tracked_allocations(|| {
        measured = measure(&world, entity, rect, Fixed::ONE, &|_| unreachable!());
    });
    let measured = measured.expect("texture destination bounds");
    assert_eq!(allocations, 0);
    assert_eq!(measured.coverage.outer, rect);
    assert!(measured.workspace.is_none());
    let empty = world.spawn_empty();
    assert!(measure(&world, empty, rect, Fixed::ONE, &|_| None).is_none());
}

#[test]
fn vector_measurement_preserves_conservative_fallback() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Image::new(Path::new()));
    let measure = view().measurement().expect("image measurement");
    assert!(
        measure(&world, entity, Rect::new(0, 0, 16, 16), Fixed::ONE, &|_| {
            None
        })
        .is_none()
    );
}

fn image_manager() -> ResourceManager<Texture<'static>> {
    ResourceManager::new(
        MaxSize::Bytes(64),
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    )
    .with_static(
        "blue",
        Texture::from_static(&BLUE, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    )
}

#[test]
fn source_property_preserves_paint_configuration_and_releases_vector_leases() {
    use crate::ui::property::{Property, PropertyChange, prop};

    let mut world = World::new();
    world.insert_resource(image_manager());
    let entity = world.spawn(
        Image::new("blue")
            .with_composite(CompositeMode::Screen)
            .with_radius(3)
            .with_color(ColorToken::Primary)
            .with_viewbox(16)
            .with_scale(2),
    );
    view().auto_attach().unwrap().invoke(&mut world, entity);
    let first = resolve_image(world.get::<Image>(entity).unwrap(), world.resource()).unwrap();
    world.watch_component_revision::<Image>();
    let revision = world.component_revision::<Image>();
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                prop::ImageSource::apply(&mut world, entity, "blue".into()),
                PropertyChange::Unchanged
            );
        }),
        0
    );
    assert_eq!(world.component_revision::<Image>(), revision);
    assert!(first.ptr_eq(&resolve_image(world.get(entity).unwrap(), world.resource()).unwrap()));
    let path = Path::from_static(&[PathCmd::Close]);
    assert_eq!(
        prop::ImageSource::apply(&mut world, entity, path.into()),
        PropertyChange::Visual
    );
    let image = world.get::<Image>(entity).unwrap();
    assert!(image.resource.borrow().is_none());
    assert_eq!(image.composite, CompositeMode::Screen);
    assert_eq!(image.radius, Fixed::from_int(3));
    assert_eq!(image.color, ColorToken::Primary.into());
    assert_eq!(image.viewbox, Fixed::from_int(16));
    assert_eq!(image.scale, Fixed::from_int(2));
    assert_eq!(
        prop::ImageSource::apply(&mut world, entity, "blue".into()),
        PropertyChange::Visual
    );
    assert_eq!(
        world
            .get::<Image>(entity)
            .unwrap()
            .resource
            .borrow()
            .as_ref()
            .unwrap()
            .token(),
        "blue"
    );
}

#[test]
fn source_property_moves_view_observation_to_the_current_resource() {
    use crate::ui::property::prop;

    let manager = image_manager().with_static(
        "red",
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap(),
    );
    let blue = manager.subscribe("blue");
    let red = manager.subscribe("red");
    let mut app = crate::app::App::headless(8, 8);
    app.with_widget(view());
    app.add_resource(manager);
    let root = app.spawn_root().id();
    let image = app.compose(root, |tree| tree.spawn(Image::build("blue")));
    app.render_dirty().unwrap();
    assert!(blue.has_subscribers());
    assert!(!red.has_subscribers());
    app.world
        .widget_mut(image)
        .unwrap()
        .set::<prop::ImageSource>("red".into());
    app.render_dirty().unwrap();
    assert!(!blue.has_subscribers());
    assert!(red.has_subscribers());
    app.world
        .widget_mut(image)
        .unwrap()
        .set::<prop::ImageSource>(
            Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888)
                .unwrap()
                .into(),
        );
    app.render_dirty().unwrap();
    assert!(!blue.has_subscribers());
    assert!(!red.has_subscribers());
    assert!(
        app.world
            .get::<Image>(image)
            .unwrap()
            .resource
            .borrow()
            .is_none()
    );
    app.world
        .widget_mut(image)
        .unwrap()
        .set::<prop::ImageSource>(Path::from_static(&[PathCmd::Close]).into());
    app.render_dirty().unwrap();
    assert!(!blue.has_subscribers());
    assert!(!red.has_subscribers());
}

#[test]
fn build_spawns_image_with_style() {
    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(view());
    let parent = app.spawn_root().id();
    let e = app.compose(parent, |tree| {
        tree.spawn(Image::build("thumbs_up").style(crate::ui::Style::default()))
    });
    let world = &app.world;
    assert!(world.has::<Image>(e));
    assert!(world.get::<Image>(e).unwrap().resource.borrow().is_none());
    assert!(world.has::<crate::ui::Style>(e));
    assert!(world.has::<crate::ui::Widget>(e));
}

#[test]
fn build_without_style_initializes_default_style() {
    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(view());
    let parent = app.spawn_root().id();
    let e = app.compose(parent, |tree| tree.spawn(Image::build("thumbs_up")));
    let world = &app.world;
    assert!(world.has::<Image>(e));
    assert!(world.get::<Image>(e).unwrap().resource.borrow().is_none());
    assert!(world.has::<crate::ui::Style>(e));
}

#[test]
fn static_sources_are_final_before_loading() {
    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(view());
    app.add_resource(image_manager());
    let root = app.spawn_root().id();
    let (dsl, builder) = app.compose(root, |cx| {
        let dsl = crate::ui! { Image ("blue") };
        let builder = cx.spawn(Image::build("blue"));
        (dsl, builder)
    });
    for entity in [dsl, builder] {
        let resource = app.world.get::<Image>(entity).unwrap().resource.borrow();
        assert_eq!(resource.as_ref().unwrap().token(), "blue");
    }
}

#[test]
fn new_accepts_str_and_string() {
    let a = Image::new("static");
    assert!(matches!(a.src, ImageSource::Texture(ref token) if token == "static"));
    let owned: alloc::string::String = "owned".into();
    let b = Image::new(owned);
    assert!(matches!(b.src, ImageSource::Texture(ref token) if token == "owned"));
}

#[test]
fn attached_image_reuses_lease_and_tracks_token_changes() {
    let mut world = World::new();
    world.insert_resource(image_manager());
    let entity = world.spawn(Image::new("blue"));
    view().auto_attach().unwrap().invoke(&mut world, entity);

    let image = world.get::<Image>(entity).unwrap();
    let manager = world.resource::<ResourceManager<Texture<'static>>>();
    let first = resolve_image(image, manager).unwrap();
    let second = resolve_image(image, manager).unwrap();
    assert!(first.ptr_eq(&second));
    assert_eq!(first.read_pixels().unwrap().bytes(), &BLUE);

    world.get_mut::<Image>(entity).unwrap().src = ImageSource::from("missing");
    let image = world.get::<Image>(entity).unwrap();
    let fallback =
        resolve_image(image, world.resource::<ResourceManager<Texture<'static>>>()).unwrap();
    assert_eq!(fallback.read_pixels().unwrap().bytes(), &RED);
    assert_eq!(
        world
            .get::<Image>(entity)
            .unwrap()
            .resource
            .borrow()
            .as_ref()
            .unwrap()
            .token(),
        "missing"
    );
}

#[test]
fn new_accepts_borrowed_vector_paths_without_allocating_commands() {
    use crate::render::path::PathCmd;

    static COMMANDS: &[PathCmd] = &[PathCmd::Close];
    let image = Image::new(Path::from_static(COMMANDS));
    assert!(matches!(image.src, ImageSource::Vector(ref path) if path.is_borrowed()));
}

#[test]
fn new_accepts_typed_icon_assets_without_allocating_commands() {
    let image = Image::new(crate::ui::icons::ICON_HOME);
    assert!(matches!(image.src, ImageSource::Vector(ref path) if path.is_borrowed()));
}

#[test]
fn unresolved_component_keeps_the_direct_manager_path() {
    let mut world = World::new();
    world.insert_resource(image_manager());
    let entity = world.spawn_empty();
    world.insert(entity, Image::new("blue"));

    let image = world.get::<Image>(entity).unwrap();
    assert_eq!(
        resolve_image(image, world.resource::<ResourceManager<Texture<'static>>>(),)
            .unwrap()
            .read_pixels()
            .unwrap()
            .bytes(),
        &BLUE
    );
}

#[test]
fn resource_leases_keep_their_manager_and_cached_values_across_replacement() {
    let original = image_manager();
    let replacement = ResourceManager::new(
        MaxSize::Bytes(64),
        Texture::from_static(&BLUE, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    )
    .with_static(
        "blue",
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    )
    .with_static(
        "other",
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let mut image = Image::new("blue");
    synchronize_resource(&image, Some(&original));
    assert!(resolve_image(&image, None).is_none());
    let first = resolve_image(&image, Some(&original)).unwrap();
    assert_eq!(first.read_pixels().unwrap().bytes(), &BLUE);
    assert!(first.ptr_eq(&resolve_image(&image, None).unwrap()));
    original.add_static(
        "blue",
        Texture::from_static(&BLUE, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    assert!(resolve_image(&image, None).is_none());
    assert_eq!(
        resolve_image(&image, Some(&replacement))
            .unwrap()
            .read_pixels()
            .unwrap()
            .bytes(),
        &BLUE
    );
    drop(original);
    assert_eq!(
        resolve_image(&image, None)
            .unwrap()
            .read_pixels()
            .unwrap()
            .bytes(),
        &BLUE
    );
    assert_eq!(
        resolve_image(&Image::new("blue"), Some(&replacement))
            .unwrap()
            .read_pixels()
            .unwrap()
            .bytes(),
        &RED
    );
    image.src = ImageSource::from("other");
    assert!(resolve_image(&image, None).is_none());
    assert_eq!(
        resolve_image(&image, Some(&replacement))
            .unwrap()
            .read_pixels()
            .unwrap()
            .bytes(),
        &RED
    );
    assert_eq!(image.resource.borrow().as_ref().unwrap().token(), "other");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Texture {
        ptr: *const u8,
        pos: Point,
        size: Point,
        transform: Transform,
        quad: Option<[Point; 4]>,
        clip: Rect,
        radius: Fixed,
        composite: CompositeMode,
        opa: u8,
    },
    Path {
        ptr: *const PathCmd,
        transform: Transform,
        clip: Rect,
        color: Color,
        rule: FillRule,
        opa: u8,
    },
}

#[derive(Default)]
struct Trace {
    request: Option<Request>,
    calls: usize,
    fail: bool,
}

impl Renderer for Trace {
    type TargetState = ();

    fn route(
        &self,
        _: &::mirui::render::DrawRequest<'_, '_>,
    ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
        Ok(::mirui::render::RenderRoute::Native)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        self.request = Some(match *request.command {
            DrawCommand::Blit {
                pos,
                size,
                transform,
                quad,
                texture,
                src_rect: _,
                radius,
                composite,
                opa,
            } => Request::Texture {
                ptr: texture.read_pixels().unwrap().bytes().as_ptr(),
                pos,
                size,
                transform,
                quad,
                clip: request.clip,
                radius,
                composite,
                opa,
            },
            DrawCommand::FillPath {
                path,
                transform,
                paint: Paint::Color(color),
                fill_rule,
                opa,
            } => Request::Path {
                ptr: path.cmds.as_ptr(),
                transform,
                clip: request.clip,
                color: (*color).into(),
                rule: fill_rule,
                opa,
            },
            _ => panic!("unexpected Image request"),
        });
        self.calls += 1;
        if self.fail {
            Err(RenderError::BackendFailure)
        } else {
            Ok(())
        }
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

#[test]
fn typed_paint_retains_borrowed_requests_early_returns_and_first_error_without_allocating() {
    static COMMANDS: &[PathCmd] = &[PathCmd::Close];
    let mut world = World::new();
    world.insert_resource(Theme::default());
    let entity = world.spawn(Image::default());
    let descriptor = view();
    assert_eq!(descriptor.name(), "Image");
    assert_eq!(descriptor.priority(), Some(70));
    assert_eq!(
        descriptor.component_filter(),
        Some(crate::ecs::ComponentKey::of::<Image>())
    );
    assert!(descriptor.auto_attach().is_some());
    let render = descriptor.render().unwrap();
    let style = Style::default();
    let rect = Rect::new(5, 7, 40, 20);
    let clip = Rect::new(7, 9, 12, 13);
    let transform = Transform::translate(Fixed::from_int(3), Fixed::from_int(11));
    let quad = Some([
        Point::new(5, 7),
        Point::new(45, 7),
        Point::new(45, 27),
        Point::new(5, 27),
    ]);
    for _ in 0..2 {
        let mut trace = Trace::default();
        let mut paint = PaintCtx::new(
            &mut trace,
            &style,
            &rect,
            &clip,
            transform,
            quad,
            WidgetState::Enabled,
        );
        assert_eq!(
            tracked_allocations(|| {
                render(&world, entity, &mut paint);
            }),
            0
        );
        assert_eq!(paint.error(), None);
        assert_eq!(trace.calls, 0);
    }
    world.insert(
        entity,
        Image::new(Path::from_static(COMMANDS)).with_viewbox(Fixed::ZERO),
    );
    let mut trace = Trace::default();
    {
        let mut paint = PaintCtx::new(
            &mut trace,
            &style,
            &rect,
            &clip,
            transform,
            quad,
            WidgetState::Enabled,
        );
        render(&world, entity, &mut paint);
        assert_eq!(paint.error(), None);
    }
    assert_eq!(trace.calls, 0);

    world.insert(entity, Image::new(Path::from_static(COMMANDS)));
    world.remove_resource::<Theme>();
    let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut trace = Trace::default();
        let mut paint = PaintCtx::new(
            &mut trace,
            &style,
            &rect,
            &clip,
            transform,
            quad,
            WidgetState::Enabled,
        );
        render(&world, entity, &mut paint);
    }));
    assert!(rejected.is_err(), "a drawable vector requires Theme");
    world.insert_resource(Theme::default());

    world.insert_resource(image_manager());
    world.insert(
        entity,
        Image::new("blue")
            .with_radius(3)
            .with_composite(CompositeMode::Screen),
    );
    world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .prefetch("blue");
    let expected = Request::Texture {
        ptr: BLUE.as_ptr(),
        pos: Point::new(5, 7),
        size: Point::new(40, 20),
        transform,
        quad,
        clip,
        radius: Fixed::from_int(3),
        composite: CompositeMode::Screen,
        opa: 255,
    };
    for cached in [false, true] {
        if cached {
            view().auto_attach().unwrap().invoke(&mut world, entity);
            let image = world.get::<Image>(entity).unwrap();
            resolve_image(image, world.resource::<ResourceManager<Texture<'static>>>());
            world.remove_resource::<ResourceManager<Texture<'static>>>();
        }
        for fail in [false, true] {
            for _ in 0..2 {
                let mut trace = Trace {
                    fail,
                    ..Trace::default()
                };
                {
                    let mut paint = PaintCtx::new(
                        &mut trace,
                        &style,
                        &rect,
                        &clip,
                        transform,
                        quad,
                        WidgetState::Disabled,
                    );
                    assert_eq!(
                        tracked_allocations(|| render(&world, entity, &mut paint)),
                        0
                    );
                    assert_eq!(paint.error(), fail.then_some(RenderError::BackendFailure));
                    if fail {
                        render(&world, entity, &mut paint);
                    }
                }
                assert_eq!(trace.calls, 1);
                assert_eq!(trace.request, Some(expected));
            }
        }
    }
    world.insert(entity, Image::new(Path::from_static(COMMANDS)));
    world.insert_resource(Theme::light());
    let color = world
        .resource::<Theme>()
        .unwrap()
        .resolve_in(ColorToken::OnSurface, WidgetState::Disabled);
    let expected = Request::Path {
        ptr: COMMANDS.as_ptr(),
        transform: vector_transform(
            &rect,
            Fixed::from_int(24),
            Fixed::from_int(20),
            Fixed::ONE,
            transform,
        )
        .unwrap(),
        clip,
        color,
        rule: FillRule::EvenOdd,
        opa: 255,
    };
    for _ in 0..2 {
        let mut trace = Trace::default();
        {
            let mut paint = PaintCtx::new(
                &mut trace,
                &style,
                &rect,
                &clip,
                transform,
                None,
                WidgetState::Disabled,
            );
            assert_eq!(
                tracked_allocations(|| render(&world, entity, &mut paint)),
                0
            );
            assert_eq!(paint.error(), None);
        }
        assert_eq!(trace.calls, 1);
        assert_eq!(trace.request, Some(expected));
    }
}

#[test]
fn source_writes_and_cache_membership_repaint_in_the_actual_app() {
    use crate::surface::FramebufferAccess;
    let mut app = crate::app::App::headless(8, 8);
    app.with_widget(view());
    app.add_resource(image_manager().with_static(
        "red",
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    ));
    let root = app.spawn_root().id();
    app.world.insert(root, Image::new("blue"));
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &BLUE
    );
    app.world.get_mut::<Image>(root).unwrap().src = ImageSource::from("red");
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &RED
    );
    view().auto_attach().unwrap().invoke(&mut app.world, root);
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &RED
    );
    app.world.get_mut::<Image>(root).unwrap().src = ImageSource::from("blue");
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &BLUE
    );
    app.world.insert(root, Image::new("blue"));
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &BLUE
    );
}

#[test]
fn resource_publication_uses_view_subscription_lifetime() {
    use crate::surface::FramebufferAccess;
    let mut app = crate::app::App::headless(8, 8);
    app.with_widget(view());
    app.add_resource(image_manager());
    let root = app.spawn_root().id();
    app.world.insert(root, Image::new("blue"));
    app.render_dirty().unwrap();
    let signal = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .subscribe("blue");
    assert!(signal.has_subscribers());
    app.world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .add_static(
            "blue",
            Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap(),
        );
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &RED
    );
    // Publication while absent must keep the same dependency alive.
    drop(signal);
    app.world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .remove_token("blue");
    app.render_dirty().unwrap();
    app.world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .add_static(
            "blue",
            Texture::from_static(&BLUE, 1, 1, ColorFormat::RGBA8888).unwrap(),
        );
    app.render_dirty().unwrap();
    assert_eq!(
        &app.backend.framebuffer().read_pixels().unwrap().bytes()[..4],
        &BLUE
    );
    let signal = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .subscribe("blue");
    app.world.get_mut::<Image>(root).unwrap().src = ImageSource::from("missing");
    app.render_dirty().unwrap();
    assert!(!signal.has_subscribers());
    let missing = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .subscribe("missing");
    assert!(missing.has_subscribers());
    app.world.remove::<Image>(root);
    app.render_dirty().unwrap();
    assert!(!missing.has_subscribers());
}

#[test]
fn ui_macro_accepts_src_rect_nine_slice_and_repeat_sized_modes() {
    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(view());
    app.add_resource(image_manager());
    let root = app.spawn_root().id();
    let crop = Rect::new(2, 2, 8, 8);
    let insets = NineSlice::all(4);
    let tile = Point::new(4, 6);
    let (panel, tiled) = app.compose(root, |cx| {
        let panel = crate::ui! {
            Image(
                src: "blue",
                src_rect: Some(crop),
                mode: ImageMode::NineSlice(insets),
            )
        };
        let tiled = crate::ui! {
            Image(
                src: "blue",
                mode: ImageMode::repeat_sized(tile),
            )
        };
        (panel, tiled)
    });

    let panel_img = app.world.get::<Image>(panel).unwrap();
    assert_eq!(panel_img.src_rect, Some(crop));
    assert_eq!(panel_img.mode, ImageMode::NineSlice(insets));

    let tiled_img = app.world.get::<Image>(tiled).unwrap();
    assert_eq!(tiled_img.src_rect, None);
    assert_eq!(
        tiled_img.mode,
        ImageMode::Repeat {
            tile_size: Some(tile)
        }
    );
}

#[test]
fn pending_resource_falls_back_across_stretch_repeat_and_nine_slice() {
    use core::task::{Context, Poll};

    struct PendingForBlue {
        blue_ptr: *const u8,
        submitted_ptrs: alloc::vec::Vec<*const u8>,
    }

    impl Renderer for PendingForBlue {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn prepare<'data>(
            &mut self,
            request: ::mirui::render::DrawRequest<'_, 'data>,
            route: ::mirui::render::RenderRoute,
            cx: &mut Context<'_>,
        ) -> Poll<Result<::mirui::render::PreparedDraw<'data>, RenderError>> {
            if let DrawCommand::Blit { texture, .. } = *request.command
                && texture.read_pixels().unwrap().bytes().as_ptr() == self.blue_ptr
            {
                return Poll::Pending;
            }
            ::mirui::render::PreparedDraw::poll_cpu(request, route, Fixed::ONE, cx)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            if let DrawCommand::Blit { texture, .. } = *draw.request().command {
                self.submitted_ptrs
                    .push(texture.read_pixels().unwrap().bytes().as_ptr());
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }

    static BLUE_4X4: [u8; 64] = [
        0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0,
        255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255,
    ];

    let manager = ResourceManager::new(
        MaxSize::Bytes(256),
        Texture::from_static(&RED, 1, 1, ColorFormat::RGBA8888).unwrap(),
    )
    .with_static(
        "blue",
        Texture::from_static(&BLUE_4X4, 4, 4, ColorFormat::RGBA8888).unwrap(),
    );

    let mut world = World::new();
    world.insert_resource(Theme::default());
    world.insert_resource(manager);
    let render = view().render().unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 16, 16);
    let clip = rect;

    for mode in [
        ImageMode::Stretch,
        ImageMode::repeat(),
        ImageMode::repeat_sized(Point::new(4, 4)),
        ImageMode::NineSlice(NineSlice::all(1)),
    ] {
        let entity = world.spawn(Image::new("blue").with_mode(mode));
        let mut renderer = PendingForBlue {
            blue_ptr: BLUE_4X4.as_ptr(),
            submitted_ptrs: alloc::vec::Vec::new(),
        };
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &clip,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        render(&world, entity, &mut paint);
        assert_eq!(
            paint.error(),
            None,
            "mode {mode:?} must not fail on fallback"
        );
        assert!(
            paint.resource_pending(),
            "mode {mode:?} must record pending wait"
        );
        assert_eq!(
            renderer.submitted_ptrs,
            alloc::vec![RED.as_ptr()],
            "mode {mode:?} must draw fallback texture on Poll::Pending"
        );
    }
}
