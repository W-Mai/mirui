use super::*;

#[test]
fn input_plan_retains_registration_order_and_shared_state() {
    fn check(registry: &ViewRegistry) {
        let mut expected = registry.iter().filter_map(|view| {
            view.inputs()
                .map(|inputs| (view.component_filter(), inputs))
        });
        for (filter, inputs) in registry.input_bindings() {
            let (expected_filter, expected_inputs) = expected.next().unwrap();
            assert_eq!(filter.map(crate::ecs::ComponentKey::Type), expected_filter);
            assert!(Rc::ptr_eq(inputs, expected_inputs));
        }
        assert!(expected.next().is_none());
    }
    let mut registry = ViewRegistry::with_builtins();
    check(&registry);
    assert_eq!(tracked_allocations(|| check(&registry)), 0);
    let retained_plan = registry.input_attach_plan().unwrap();
    let retained_len = retained_plan.len();
    registry.insert(crate::ui::widgets::button::view());
    check(&registry);
    assert_eq!(retained_plan.len(), retained_len);
    assert_eq!(
        registry.input_attach_plan().unwrap().len(),
        retained_len + 1
    );
    check(&ViewRegistry::default());
}
#[test]
fn binding_a_view_installs_its_system_once_when_composition_returns() {
    let mut app = crate::app::App::headless(32, 32);
    app.add_resource(BehaviorTicks(0));
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        cx.spawn(BehaviorOnlyTile);
    });
    assert!(!app.systems.iter().any(|s| s.name == "tick_behavior"));

    for _ in 0..2 {
        app.compose(root, |cx| {
            cx.spawn(behavior_only_view::bind(BehaviorOnlyTile));
        });
    }
    assert_eq!(
        app.systems
            .iter()
            .filter(|s| s.name == "tick_behavior")
            .count(),
        1
    );
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.world.resource::<BehaviorTicks>().unwrap().0, 1);
}
#[test]
fn empty_view_installs_its_system_only_when_registered_without_paint() {
    let mut app = crate::app::App::headless(32, 32);
    app.world.insert_resource(BehaviorTicks(0));
    let node = app.world.spawn_empty();
    app.world.insert(node, BehaviorOnlyTile);
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.world.resource::<BehaviorTicks>().unwrap().0, 0);
    assert!(
        !app.systems
            .iter()
            .any(|system| system.name == "tick_behavior")
    );

    let view = behavior_only_view::view();
    assert_eq!(view.name(), "BehaviorOnly");
    assert_eq!(
        view.component_filter().unwrap(),
        crate::ecs::ComponentKey::of::<BehaviorOnlyTile>()
    );
    assert!(view.render().is_none());
    assert_eq!(view.priority(), None);
    app.with_widget(view);
    let registry = app.world.resource::<ViewRegistry>().unwrap();
    assert!(registry.iter().any(|view| view.name() == "BehaviorOnly"));
    assert!(
        !registry
            .paint_iter()
            .any(|view| view.name() == "BehaviorOnly")
    );
    assert_eq!(
        app.systems
            .iter()
            .filter(|system| system.name == "tick_behavior")
            .count(),
        1
    );
    for expected in [1, 2] {
        assert_eq!(
            tracked_allocations(|| app.systems.run_all(&mut app.world).unwrap()),
            0
        );
        assert_eq!(app.world.resource::<BehaviorTicks>().unwrap().0, expected);
    }
    app.world.remove::<BehaviorOnlyTile>(node);
    assert_eq!(
        tracked_allocations(|| app.systems.run_all(&mut app.world).unwrap()),
        0
    );
    assert_eq!(app.world.resource::<BehaviorTicks>().unwrap().0, 2);
}
#[test]
fn builtin_behavior_views_preserve_system_slots_and_expect_without_paint() {
    use crate::ecs::SystemSlot;
    for (view, name, component, slot) in [
        (
            crate::ui::widgets::tab_pages::view(),
            "TabPages",
            TypeId::of::<crate::ui::widgets::tab_pages::TabContent>(),
            SystemSlot::TabPages,
        ),
        (
            crate::ui::widgets::lazy_list::view(),
            "LazyList",
            TypeId::of::<crate::ui::widgets::lazy_list::LazyList>(),
            SystemSlot::LazyList,
        ),
    ] {
        assert_eq!(view.name(), name);
        assert_eq!(view.component_filter().unwrap(), component.into());
        assert!(view.render().is_none());
        assert_eq!(view.priority(), None);
        let mut app = crate::app::App::headless(32, 32);
        assert!(
            !app.systems
                .iter()
                .any(|system| system.priority() == slot.priority())
        );
        app.with_widget(view);
        let mut matching = app
            .systems
            .iter()
            .filter(|system| system.priority() == slot.priority());
        let system = matching.next().unwrap();
        assert!(!system.metadata().is_empty());
        assert!(matching.next().is_none());
    }
}
#[test]
fn optional_resource_paint_refetches_borrowed_values_without_allocating() {
    struct StubRenderer;
    impl Renderer for StubRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            Ok(())
        }
        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }
    let mut world = World::new();
    world.insert_resource(crate::ui::Theme::default());
    let entity = world.spawn_empty();
    world.insert(
        entity,
        ResourceTile {
            seen: Cell::new(None),
            visits: Cell::new(0),
        },
    );
    let render = paint_resource_tile::view().render().unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 16, 16);
    let mut renderer = StubRenderer;
    let mut visits = 0;
    for value in [None, Some(7), Some(11), None] {
        if let Some(value) = value {
            world.insert_resource(OptionalPaintResource(value));
        } else {
            world.remove_resource::<OptionalPaintResource>();
        }
        for _ in 0..2 {
            let mut paint = PaintCtx::new(
                &mut renderer,
                &style,
                &rect,
                &rect,
                Transform::IDENTITY,
                None,
                WidgetState::Enabled,
            );
            assert_eq!(
                tracked_allocations(|| render(&world, entity, &mut paint)),
                0
            );
            visits += 1;
            let tile = world.get::<ResourceTile>(entity).unwrap();
            assert_eq!(tile.seen.get(), value);
            assert_eq!(tile.visits.get(), visits);
            assert_eq!(paint.background_handled(), value.is_some());
            assert_eq!(paint.error(), None);
        }
    }
    world.remove_resource::<crate::ui::Theme>();
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            render(&world, entity, &mut paint);
        }))
        .is_err()
    );
    assert_eq!(
        world.get::<ResourceTile>(entity).unwrap().visits.get(),
        visits
    );
}
#[cfg(feature = "gallery")]
#[test]
fn gallery_optional_resource_views_preserve_allocation_free_descriptors() {
    use crate::gallery::demos::{
        butterfly, clip_path, fill_rules, shapes, stroke_styles, vector_mandala,
    };
    for (factory, component, name) in [
        (
            shapes::shapes_view as fn() -> View,
            TypeId::of::<shapes::Shapes>(),
            "Shapes",
        ),
        (
            butterfly::butterfly_view,
            TypeId::of::<butterfly::Butterfly>(),
            "Butterfly",
        ),
        (
            vector_mandala::vector_mandala_view,
            TypeId::of::<vector_mandala::VectorMandala>(),
            "VectorMandala",
        ),
        (
            fill_rules::fill_rules_view,
            TypeId::of::<fill_rules::FillRules>(),
            "FillRules",
        ),
        (
            clip_path::clip_path_view,
            TypeId::of::<clip_path::ClipPath>(),
            "ClipPath",
        ),
        (
            stroke_styles::stroke_styles_view,
            TypeId::of::<stroke_styles::StrokeStyles>(),
            "StrokeStyles",
        ),
    ] {
        for _ in 0..2 {
            let mut view = None;
            assert_eq!(tracked_allocations(|| view = Some(factory())), 0);
            let view = view.unwrap();
            assert_eq!(view.name(), name);
            assert_eq!(view.component_filter(), Some(component.into()));
            assert_eq!(view.priority(), Some(60));
            assert_eq!(view.invalidation(), ViewInvalidation::Visual);
            assert!(view.render().is_some());
        }
    }
}
#[cfg(feature = "gallery")]
#[test]
fn gallery_paint_refetches_theme_and_optional_clock_without_allocating() {
    use crate::ecs::MonoClock;
    use crate::gallery::demos::{clip_path, fill_rules, stroke_styles};
    use crate::render::canvas::Paint;
    use crate::types::Color;
    use crate::ui::{ColorToken, Theme};

    #[derive(Default)]
    struct Trace {
        color: Option<Color>,
        motion: Option<(Transform, Point)>,
        calls: usize,
    }
    impl Renderer for Trace {
        type TargetState = ();

        fn route(
            &self,
            request: &DrawRequest<'_, '_>,
        ) -> Result<crate::render::RenderRoute, RenderError> {
            request.validate()?;
            Ok(crate::render::RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            assert_eq!(request.clip, Rect::new(13, 17, 460, 340));
            match *request.command {
                DrawCommand::Arc { color, .. } | DrawCommand::Fill { color, .. } => {
                    self.color.get_or_insert(color);
                }
                DrawCommand::Line { transform, p2, .. } => {
                    self.motion.get_or_insert((transform, p2));
                }
                DrawCommand::FillPath {
                    transform,
                    paint: Paint::Color(color),
                    ..
                }
                | DrawCommand::StrokePath {
                    transform,
                    paint: Paint::Color(color),
                    ..
                } => {
                    self.color.get_or_insert((*color).into());
                    self.motion.get_or_insert((
                        transform,
                        Point {
                            x: Fixed::ZERO,
                            y: Fixed::ZERO,
                        },
                    ));
                }
                DrawCommand::PushClip { .. } | DrawCommand::PopClip => {}
                _ => panic!("unexpected gallery paint request"),
            }
            self.calls += 1;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let mut world = World::new();
    let fill_rules_node = world.spawn_empty();
    let clip_path_node = world.spawn_empty();
    let stroke_styles_node = world.spawn_empty();
    world.insert(fill_rules_node, fill_rules::FillRules);
    world.insert(clip_path_node, clip_path::ClipPath);
    world.insert(stroke_styles_node, stroke_styles::StrokeStyles::default());
    let fixtures = [
        (
            fill_rules::fill_rules_view().render().unwrap(),
            fill_rules_node,
            ColorToken::Secondary,
            false,
        ),
        (
            clip_path::clip_path_view().render().unwrap(),
            clip_path_node,
            ColorToken::SurfaceVariant,
            false,
        ),
        (
            stroke_styles::stroke_styles_view().render().unwrap(),
            stroke_styles_node,
            ColorToken::Primary,
            false,
        ),
    ];
    let style = Style::default();
    let rect = Rect::new(7, 11, 480, 360);
    let clip = Rect::new(13, 17, 460, 340);
    let transform = Transform {
        m00: Fixed::from_f32(1.25),
        m11: Fixed::from_f32(0.75),
        tx: Fixed::from_int(9),
        ty: Fixed::from_int(13),
        ..Transform::IDENTITY
    };
    let mut initial = [None; 3];
    let mut previous = [None; 3];
    for stage in 0..4 {
        let mut current = [None; 3];
        let theme = match stage {
            1 => Theme::light(),
            _ => Theme::default(),
        };
        let colors = fixtures.map(|(_, _, token, _)| theme.resolve(token));
        world.insert_resource(theme);
        if stage == 1 || stage == 2 {
            world.insert_resource(MonoClock::new(if stage == 1 {
                || 1_337_000_000
            } else {
                || 2_000_000_000
            }));
        } else {
            world.remove_resource::<MonoClock>();
        }
        for (i, (render, entity, _, animated)) in fixtures.into_iter().enumerate() {
            for _ in 0..2 {
                let mut trace = Trace::default();
                let mut paint = PaintCtx::new(
                    &mut trace,
                    &style,
                    &rect,
                    &clip,
                    transform,
                    None,
                    WidgetState::Enabled,
                );
                assert_eq!(
                    tracked_allocations(|| render(&world, entity, &mut paint)),
                    0
                );
                assert_eq!(paint.error(), None);
                assert!(trace.calls > 0);
                assert_eq!(trace.color, Some(colors[i]));
                if stage == 0 {
                    initial[i] = trace.motion;
                }
                if animated && (stage == 1 || stage == 2) {
                    assert_ne!(trace.motion, previous[i]);
                }
                if stage == 3 {
                    assert_eq!(trace.motion, initial[i]);
                }
                current[i] = trace.motion;
            }
        }
        previous = current;
    }
}
#[test]
fn unresolved_text_ink_is_a_capability_error() {
    assert_eq!(
        PaintCtx::replay_error(crate::render::scene::replay::ReplayError::Bounds(
            crate::render::scene::bbox::BoundsError::GlyphInk,
        )),
        RenderError::Unsupported(crate::render::renderer::RenderFeature::TextInkBounds)
    );
}
#[test]
fn builtin_typed_views_preserve_descriptors_and_borrowed_paint_execution() {
    struct CountingRenderer(usize);
    impl Renderer for CountingRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            self.0 += 1;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    fn check<T: crate::ecs::Component>(
        component: T,
        view: View,
        name: &'static str,
        priority: u8,
        gesture: bool,
        draws: usize,
    ) {
        assert_eq!(view.name(), name);
        assert_eq!(view.priority(), Some(priority));
        assert_eq!(
            view.component_filter(),
            Some(crate::ecs::ComponentKey::of::<T>())
        );
        assert_eq!(view.inputs().is_some(), gesture);
        assert!(view.auto_attach().is_none());
        assert_eq!(view.invalidation(), ViewInvalidation::Visual);
        let mut world = World::new();
        world.insert_resource(crate::ui::Theme::default());
        let node = world.spawn_empty();
        world.insert(node, component);
        let render = view.render().unwrap();
        let style = Style::default();
        let rect = Rect::new(0, 0, 40, 20);
        let mut renderer = CountingRenderer(0);
        for _ in 0..2 {
            let mut paint = PaintCtx::new(
                &mut renderer,
                &style,
                &rect,
                &rect,
                Transform::IDENTITY,
                None,
                WidgetState::Hovered,
            );
            assert_eq!(tracked_allocations(|| render(&world, node, &mut paint)), 0);
            assert_eq!(paint.error(), None);
        }
        assert_eq!(renderer.0, 2 * draws);
    }

    use crate::ui::widgets::{Checkbox, Icon, ProgressBar, TabBar};
    check(
        Checkbox::new(),
        crate::ui::widgets::checkbox::view(),
        "Checkbox",
        40,
        true,
        1,
    );
    let mut progress = ProgressBar::new();
    progress.value = crate::types::Fixed::from_ratio(1, 2);
    check(
        progress,
        crate::ui::widgets::progress_bar::view(),
        "ProgressBar",
        60,
        true,
        2,
    );
    check(
        TabBar::new(4),
        crate::ui::widgets::tabbar::view(),
        "TabBar",
        60,
        true,
        1,
    );
    check(
        Icon::new(Path::from_static(&[])),
        crate::ui::widgets::icon::view(),
        "Icon",
        70,
        false,
        1,
    );
}
#[test]
fn children_changes_invalidate_only_the_modified_parent_without_paint() {
    use crate::ui::Children;

    let mut app = crate::app::App::headless(32, 32);
    let registry = app.world.resource::<ViewRegistry>().unwrap();
    let descriptor = registry
        .iter()
        .find(|view| view.name() == "Children")
        .unwrap();
    assert_eq!(
        descriptor.component_filter(),
        Some(crate::ecs::ComponentKey::of::<Children>())
    );
    assert_eq!(descriptor.invalidation(), ViewInvalidation::Layout);
    assert!(descriptor.render().is_none());
    assert_eq!(descriptor.priority(), None);
    assert!(!registry.paint_iter().any(|view| view.name() == "Children"));

    let parent = app.world.spawn_empty();
    let sibling = app.world.spawn_empty();
    let child = app.world.spawn_empty();
    app.world.insert(parent, Children(Vec::new()));
    app.world.insert(sibling, Children(Vec::new()));
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<Dirty>(parent);
    app.world.remove::<Dirty>(sibling);

    for operation in 0..3 {
        match operation {
            0 => app.world.insert(parent, Children(alloc::vec![child])),
            1 => app.world.get_mut::<Children>(parent).unwrap().0.clear(),
            _ => {
                app.world.remove::<Children>(parent).unwrap();
            }
        }
        ViewRegistry::reconcile_observations(&mut app.world);
        assert!(app.world.remove::<Dirty>(parent).is_some());
        for entity in [parent, sibling, child] {
            assert!(!app.world.has::<Dirty>(entity));
            assert!(!app.world.has::<VisualDirty>(entity));
        }
        ViewRegistry::reconcile_observations(&mut app.world);
        assert!(!app.world.has::<Dirty>(parent));
    }
}
#[test]
fn children_reorder_layout_settles_without_repeated_invalidation() {
    use crate::types::{Dimension, Viewport};
    use crate::ui::{Children, ComputedRect, Style};

    let mut app = crate::app::App::headless(32, 32);
    let root = app
        .spawn_root()
        .direction(crate::ui::layout::FlexDirection::Column)
        .id();
    let make_style = || {
        let mut style = Style::default();
        style.layout.width = Dimension::px(16);
        style.layout.height = Dimension::px(8);
        style
    };
    let (first, second) = app.compose(root, |tree| {
        (tree.spawn(make_style()), tree.spawn(make_style()))
    });
    app.render_dirty().unwrap();
    let first_slot = app.world.get::<ComputedRect>(first).unwrap().0;
    let second_slot = app.world.get::<ComputedRect>(second).unwrap().0;
    assert_ne!(first_slot, second_slot);

    app.world.get_mut::<Children>(root).unwrap().0.swap(0, 1);
    app.render_dirty().unwrap();
    assert_eq!(app.world.get::<ComputedRect>(second).unwrap().0, first_slot);
    assert_eq!(app.world.get::<ComputedRect>(first).unwrap().0, second_slot);

    for _ in 0..2 {
        let plan = crate::ui::render_system::collect_dirty_regions(
            &mut app.world,
            root,
            &Viewport::new(32, 32, Fixed::ONE),
        )
        .unwrap();
        assert!(plan.is_empty());
        for entity in [root, first, second] {
            assert!(!app.world.has::<Dirty>(entity));
            assert!(!app.world.has::<VisualDirty>(entity));
        }
    }
}
#[test]
fn filtered_views_invalidate_without_model_observations() {
    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(make_view("visual", 60).with_filter::<VisualOnlyTile>());
    app.with_widget(
        make_view("layout", 61)
            .with_filter::<LayoutTile>()
            .with_invalidation(ViewInvalidation::Layout),
    );
    let visual = app.world.spawn_empty();
    let layout = app.world.spawn_empty();
    app.world.insert(visual, VisualOnlyTile);
    app.world.insert(layout, LayoutTile);

    ViewRegistry::reconcile_observations(&mut app.world);

    assert!(app.world.has::<VisualDirty>(visual));
    assert!(!app.world.has::<Dirty>(visual));
    assert!(app.world.has::<Dirty>(layout));
    assert!(
        app.world
            .resource::<ViewRegistry>()
            .expect("view registry")
            .bindings
            .is_empty()
    );
}
#[test]
fn query_dependencies_invalidate_only_matching_views_with_their_declared_policy() {
    #[crate::component]
    struct Source(u32);

    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(
        make_view("query-visual", 60)
            .with_filter::<VisualOnlyTile>()
            .with_query_dependencies(&[TypeId::of::<Source>]),
    );
    app.with_widget(
        make_view("query-layout", 60)
            .with_filter::<LayoutTile>()
            .with_query_dependencies(&[TypeId::of::<Source>])
            .with_invalidation(ViewInvalidation::Layout),
    );
    let visual = app.world.spawn_empty();
    let layout = app.world.spawn_empty();
    let unrelated = app.world.spawn_empty();
    let source = app.world.spawn_empty();
    app.world.insert(visual, VisualOnlyTile);
    app.world.insert(layout, LayoutTile);
    app.world.insert(source, Source(0));
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(visual);
    app.world.remove::<Dirty>(layout);

    for _ in 0..2 {
        assert_eq!(
            tracked_allocations(|| {
                app.world.get_mut::<Source>(source).unwrap().0 += 1;
                ViewRegistry::invalidate_queries(&mut app.world);
            }),
            0
        );
        assert!(app.world.remove::<VisualDirty>(visual).is_some());
        assert!(!app.world.has::<Dirty>(visual));
        assert!(app.world.remove::<Dirty>(layout).is_some());
        assert!(!app.world.has::<Dirty>(unrelated));
        assert!(!app.world.has::<VisualDirty>(unrelated));
        ViewRegistry::invalidate_queries(&mut app.world);
        assert!(!app.world.has::<VisualDirty>(visual));
        assert!(!app.world.has::<Dirty>(layout));
    }
}
#[test]
fn late_query_registration_invalidates_existing_instances_without_observation_slots() {
    #[crate::component]
    struct Source;

    let mut app = crate::app::App::headless(32, 32);
    let entity = app.world.spawn_empty();
    app.world.insert(entity, VisualOnlyTile);
    app.with_widget(
        make_view("late-query", 60)
            .with_filter::<VisualOnlyTile>()
            .with_query_dependencies(&[TypeId::of::<Source>]),
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());
    assert!(
        app.world
            .resource::<ViewRegistry>()
            .unwrap()
            .bindings
            .is_empty()
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
    let source = app.world.spawn_empty();
    app.world.insert(source, Source);
    ViewRegistry::invalidate_queries(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn query_invalidation_rejects_a_registry_transferred_to_another_world() {
    let mut first = crate::app::App::headless(32, 32);
    let mut second = crate::app::App::headless(32, 32);
    first.with_widget(make_view("owned", 60));
    ViewRegistry::reconcile_observations(&mut first.world);
    let registry = first.world.remove_resource::<ViewRegistry>().unwrap();
    second.world.insert_resource(registry);
    let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ViewRegistry::invalidate_queries(&mut second.world);
    }));
    assert!(rejected.is_err());
    assert!(second.world.resource::<ViewRegistry>().is_some());
}
#[test]
fn install_preserves_system_expect_tag() {
    struct Marker;
    impl crate::ecs::Component for Marker {}
    fn dummy_run(_: &mut World) -> Result<(), crate::ecs::CommandError> {
        Ok(())
    }

    const EXPECT: &[crate::__macro_support::SystemAccess] =
        &[crate::__macro_support::SystemAccess::expect_component::<
            Marker,
        >()];
    const SYSTEMS: &[crate::ecs::System] =
        &[unsafe { crate::ecs::System::new("tagged", 100, dummy_run).with_metadata(EXPECT) }];

    let view = View::new("V", 60, dummy_render).with_systems(SYSTEMS);
    let mut installed: Vec<crate::ecs::System> = Vec::new();
    let view = view.install(|s| installed.push(s));

    assert!(view.systems.is_empty());
    assert_eq!(installed.len(), 1);
    assert_eq!(
        installed[0].metadata().len(),
        1,
        "expect must survive install"
    );
}
#[test]
fn system_sources_move_owned_values_and_copy_templates_without_allocating() {
    let mut template = tick_behavior::system();
    template.last_us = 2;
    template.total_us = 9;
    template.call_count = 4;
    let expected_metadata = template.metadata().as_ptr();
    let mut copied = None;
    assert_eq!(
        tracked_allocations(|| {
            let view = behavior_only_view::view()
                .with_invalidation(ViewInvalidation::Layout)
                .with_systems(core::slice::from_ref(&template))
                .install(|system| copied = Some(system));
            assert!(view.systems.is_empty());
            assert!(view.render().is_none());
            assert_eq!(view.invalidation(), ViewInvalidation::Layout);
            assert_eq!(
                view.component_filter(),
                Some(crate::ecs::ComponentKey::of::<BehaviorOnlyTile>())
            );
        }),
        0
    );
    let copied = copied.unwrap();
    assert_eq!(
        (copied.last_us, copied.total_us, copied.call_count),
        (0, 0, 0)
    );
    assert_eq!(copied.metadata().as_ptr(), expected_metadata);
    assert_eq!(copied.priority(), template.priority());

    let mut moved = None;
    assert_eq!(
        tracked_allocations(|| {
            let view = behavior_only_view::view()
                .with_systems([template])
                .with_invalidation(ViewInvalidation::Layout)
                .install(|system| moved = Some(system));
            assert!(view.systems.is_empty());
            assert!(view.render().is_none());
            assert_eq!(view.invalidation(), ViewInvalidation::Layout);
        }),
        0
    );
    let moved = moved.unwrap();
    assert_eq!((moved.last_us, moved.total_us, moved.call_count), (2, 9, 4));
    assert_eq!(moved.metadata().as_ptr(), expected_metadata);
}
#[test]
fn bound_source_replacement_and_installation_transfer_callback_ownership() {
    let mut app = crate::app::App::headless(8, 8);
    let model = app.add_model(BoundState { value: 0 }).finish();
    let retained = Rc::new(Cell::new(0));
    let make_system = || {
        let capture = retained.clone();
        crate::ecs::System::bound("retained", 100, &model, move |_| {
            capture.set(capture.get() + 1);
            Ok(())
        })
    };
    let replaced = behavior_only_view::view().with_systems([make_system()]);
    assert_eq!(Rc::strong_count(&retained), 2);
    let empty = replaced.with_systems([] as [crate::ecs::System; 0]);
    assert_eq!(Rc::strong_count(&retained), 1);
    drop(empty);

    let uninstalled = behavior_only_view::view().with_systems([make_system()]);
    assert_eq!(Rc::strong_count(&retained), 2);
    drop(uninstalled);
    assert_eq!(Rc::strong_count(&retained), 1);

    let before = app.world.resource::<ViewRegistry>().unwrap().len();
    app.with_widget(behavior_only_view::view().with_systems([make_system()]));
    let registry = app.world.resource::<ViewRegistry>().unwrap();
    assert!(registry.iter().all(|view| view.systems.is_empty()));
    assert_eq!(registry.len(), before + 1);
    assert_eq!(Rc::strong_count(&retained), 2);
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(retained.get(), 1);
    drop(app);
    assert_eq!(Rc::strong_count(&retained), 1);
}

#[test]
fn transform_opacity_and_offscreen_mutations_invalidate_dirty_flags() {
    use crate::types::Transform;
    use crate::ui::widgets::{TransformOrigin, WidgetTransform, WidgetTransform3D};
    use crate::ui::{NodeOpacity, OffscreenRender};

    let mut app = crate::app::App::headless(32, 32);
    let root = app.spawn_root().id();
    let mut node = None;
    app.compose(root, |cx| {
        node = Some(cx.spawn(crate::ui::Style::default()));
    });
    let node = node.unwrap();

    // First reconcile initializes watched component types and drains spawn changes.
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(node);
    assert_eq!(app.world.get::<VisualDirty>(node), None);

    // Inserting, mutating, and removing WidgetTransform all mark Transform dirty.
    app.world.insert(
        node,
        WidgetTransform(Transform::translate(Fixed::from_int(4), Fixed::ZERO)),
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.get_mut::<WidgetTransform>(node).unwrap().0 =
        Transform::translate(Fixed::from_int(8), Fixed::ZERO);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.remove::<WidgetTransform>(node);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    // WidgetTransform3D, TransformOrigin, and NodeOpacity mark Transform dirty.
    app.world.remove::<VisualDirty>(node);
    app.world.insert(node, WidgetTransform3D::default());
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.insert(node, TransformOrigin::TOP_LEFT);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.insert(node, NodeOpacity::new(128));
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.get_mut::<NodeOpacity>(node).unwrap().0 = 64;
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::Transform)
    );

    // Inserting and removing OffscreenRender marks both content and subtree transform dirty.
    app.world.remove::<VisualDirty>(node);
    app.world.insert(node, OffscreenRender::new());
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::NewTransform)
    );

    app.world.remove::<VisualDirty>(node);
    app.world.remove::<OffscreenRender>(node);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert_eq!(
        app.world.get::<VisualDirty>(node),
        Some(&VisualDirty::NewTransform)
    );
}
