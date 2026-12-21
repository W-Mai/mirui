use super::*;

#[test]
fn builtin_templates_are_consumed_only_when_installed_in_an_app() {
    let registry = ViewRegistry::with_builtins();
    let count: usize = registry.iter().map(|view| view.systems.len()).sum();
    assert!(count > 0);
    let mut app =
        crate::app::App::builder(crate::surface::framebuf::FramebufSurface::headless(8, 8))
            .without_default_systems()
            .without_clock()
            .build();
    let existing = app.systems.iter().count();
    app.with_widgets(registry);
    assert_eq!(app.systems.iter().count(), existing + count);
    assert!(
        app.world
            .resource::<ViewRegistry>()
            .unwrap()
            .iter()
            .all(|view| view.systems.is_empty())
    );
}
#[test]
fn registration_order_is_independent_from_paint_priority() {
    fn observe(_: &World, _: Entity, _: &mut ViewObservationBindings) {}
    struct Marker;
    impl crate::ecs::Component for Marker {}

    let mut registry = ViewRegistry::default();
    registry.insert(
        make_view("late", 80)
            .with_filter::<Marker>()
            .with_observation(observe, 0),
    );
    registry.insert(
        make_view("early", 20)
            .with_filter::<Marker>()
            .with_observation(observe, 0),
    );
    let views: Vec<_> = registry.iter().collect();
    assert_eq!((views[0].name(), views[0].registration_id()), ("late", 0));
    assert_eq!((views[1].name(), views[1].registration_id()), ("early", 1));
    assert!(views.iter().all(|view| view.observation().is_some()));

    let paint: Vec<_> = registry.paint_iter().map(View::name).collect();
    assert_eq!(paint, ["early", "late"]);
}
#[test]
fn systems_only_view_is_not_indexed_for_paint() {
    let mut registry = ViewRegistry::default();
    registry.insert(make_view("paint", 60));
    registry.insert(View::systems_only("behavior", &[]));

    assert_eq!(
        registry.iter().map(View::name).collect::<Vec<_>>(),
        ["paint", "behavior"]
    );
    assert_eq!(
        registry.paint_iter().map(View::name).collect::<Vec<_>>(),
        ["paint"]
    );
}
#[test]
fn niche_descriptors_keep_attach_without_paint_hooks() {
    crate::ui!(compose StaticNiche {
        @@body
    });
    crate::ui!(compose TypedNiche(label: &'static str) {
        @@body {
            Text(text: label)
        }
    });

    let mut registry = ViewRegistry::default();
    registry.insert(make_view("paint", 60));
    for (factory, name, component) in [
        (
            StaticNiche::__view as fn() -> View,
            "StaticNiche",
            TypeId::of::<StaticNiche>(),
        ),
        (TypedNiche::__view, "TypedNiche", TypeId::of::<TypedNiche>()),
    ] {
        let mut descriptor = None;
        assert_eq!(tracked_allocations(|| descriptor = Some(factory())), 0);
        let descriptor = descriptor.unwrap();
        assert_eq!(descriptor.name(), name);
        assert_eq!(descriptor.component_filter(), Some(component.into()));
        assert!(descriptor.auto_attach().is_some());
        assert!(descriptor.render().is_none());
        assert_eq!(descriptor.priority(), None);
        registry.insert(descriptor);
    }
    assert_eq!(
        registry.iter().map(View::name).collect::<Vec<_>>(),
        ["paint", "StaticNiche", "TypedNiche"],
    );
    assert_eq!(
        registry.paint_iter().map(View::name).collect::<Vec<_>>(),
        ["paint"],
    );
}
#[test]
fn observed_view_registration_tracks_its_component_type() {
    fn observe(_: &World, _: Entity, _: &mut ViewObservationBindings) {}
    struct Marker;
    impl crate::ecs::Component for Marker {}

    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(
        make_view("observed", 60)
            .with_filter::<Marker>()
            .with_observation(observe, 0),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(entity, Marker);
    ViewRegistry::reconcile_observations(&mut app.world);
    let registry = app.world.resource::<ViewRegistry>().expect("view registry");
    assert!(registry.bindings.iter().any(|binding| {
        binding.active
            && binding.entity == entity
            && binding.registration_id
                == registry
                    .iter()
                    .find(|view| view.name() == "observed")
                    .unwrap()
                    .registration_id()
    }));
}
#[test]
#[should_panic(expected = "did not create its declared subscription count")]
fn observed_view_rejects_too_few_subscriptions() {
    fn observe(_: &World, _: Entity, _: &mut ViewObservationBindings) {}

    let mut app = crate::app::App::headless(32, 32);
    app.with_widget(
        make_view("under-subscribed", 60)
            .with_filter::<VisualOnlyTile>()
            .with_observation(observe, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(entity, VisualOnlyTile);
    ViewRegistry::reconcile_observations(&mut app.world);
}
#[test]
#[should_panic(expected = "exceeded its declared subscription count")]
fn observed_view_rejects_too_many_subscriptions() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("over-subscribed", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 0),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(entity, BoundTile { model });
    ViewRegistry::reconcile_observations(&mut app.world);
}
#[test]
fn later_view_registration_replays_existing_components() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    app.with_widget(
        make_view("first", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    ViewRegistry::reconcile_observations(&mut app.world);

    app.world
        .resource_mut::<ViewRegistry>()
        .expect("view registry")
        .insert(
            make_view("second", 61)
                .with_filter::<BoundTile>()
                .with_observation(observe_bound_tile, 1),
        );
    ViewRegistry::reconcile_observations(&mut app.world);

    let registry = app.world.resource::<ViewRegistry>().expect("view registry");
    assert_eq!(
        registry
            .bindings
            .iter()
            .filter(|binding| binding.active && binding.entity == entity)
            .count(),
        2
    );

    app.world.remove::<VisualDirty>(entity);
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
#[should_panic(expected = "ViewRegistry belongs to a different App")]
fn view_registry_cannot_move_between_apps_with_live_bindings() {
    let mut first = crate::app::App::headless(32, 32);
    first.with_widget(make_view("owned", 60).with_filter::<VisualOnlyTile>());
    let entity = first.world.spawn_empty();
    first.world.insert(entity, VisualOnlyTile);
    ViewRegistry::reconcile_observations(&mut first.world);

    let registry = first
        .world
        .remove_resource::<ViewRegistry>()
        .expect("first registry");
    let mut second = crate::app::App::headless(32, 32);
    second.world.insert_resource(registry);
    ViewRegistry::reconcile_observations(&mut second.world);
}
#[test]
fn layout_view_model_subscription_invalidates_layout() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("layout-bound", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1)
            .with_invalidation(ViewInvalidation::Layout),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<Dirty>(entity);
    app.world.remove::<VisualDirty>(entity);

    model.set(1);
    flush_signal_dirty(&mut app.world);

    assert!(app.world.has::<Dirty>(entity));
    assert!(!app.world.has::<VisualDirty>(entity));
}
#[test]
fn replacing_a_component_rebinds_only_its_current_model() {
    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(BoundState { value: 0 }).finish();
    let second = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("bound", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: first.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    first.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    app.world.insert(
        entity,
        BoundTile {
            model: second.clone(),
        },
    );
    second.set(1);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    first.set(2);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
    second.set(2);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    app.world.remove::<BoundTile>(entity);
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);
    second.set(3);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
}
#[test]
fn mutable_query_rebinds_view_to_the_current_model_without_allocating() {
    type BoundTiles<'world> = SystemQuery<'world, ComponentDriver<BoundTile>, Write<BoundTile>, ()>;

    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(BoundState { value: 0 }).finish();
    let second = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("bound-query", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: first.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);

    for replacement in [second.clone(), first.clone()] {
        for mut tile in BoundTiles::new(&mut app.world) {
            tile.model = replacement.clone();
        }
        ViewRegistry::reconcile_observations(&mut app.world);
    }
    app.world.remove::<VisualDirty>(entity);

    let replacement = second.clone();
    let allocations = tracked_allocations(|| {
        for mut tile in BoundTiles::new(&mut app.world) {
            tile.model = replacement.clone();
        }
        ViewRegistry::reconcile_observations(&mut app.world);
    });
    assert_eq!(allocations, 0);

    app.world.remove::<VisualDirty>(entity);
    first.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
    second.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn raw_mutable_access_rebinds_view_to_final_model_without_allocating() {
    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(BoundState { value: 0 }).finish();
    let intermediate = app.add_model(BoundState { value: 0 }).finish();
    let final_model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("bound-mutable-access", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: first.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);

    for replacement in [intermediate.clone(), final_model.clone(), first.clone()] {
        app.world.get_mut::<BoundTile>(entity).unwrap().model = replacement;
        ViewRegistry::reconcile_observations(&mut app.world);
    }
    app.world.remove::<VisualDirty>(entity);

    let allocations = tracked_allocations(|| {
        app.world.get_mut::<BoundTile>(entity).unwrap().model = intermediate.clone();
        app.world.get_mut::<BoundTile>(entity).unwrap().model = final_model.clone();
        ViewRegistry::reconcile_observations(&mut app.world);
    });
    assert_eq!(allocations, 0);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    first.set(1);
    intermediate.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
    final_model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn pending_model_notifications_do_not_allocate_during_batch_rebind() {
    const ENTITY_COUNT: usize = 65;
    type BoundTiles<'world> = SystemQuery<'world, ComponentDriver<BoundTile>, Write<BoundTile>, ()>;

    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(BoundState { value: 0 }).finish();
    let second = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("bound-batch", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    let mut entities = Vec::with_capacity(ENTITY_COUNT);
    for _ in 0..ENTITY_COUNT {
        let entity = app.world.spawn_empty();
        app.world.insert(
            entity,
            BoundTile {
                model: first.clone(),
            },
        );
        entities.push(entity);
    }
    ViewRegistry::reconcile_observations(&mut app.world);
    for entity in entities.iter().copied() {
        app.world.remove::<VisualDirty>(entity);
    }

    // Keep one full generation of notifications pending while every View
    // binding moves to another model instance.
    first.set(1);
    let replacement = second.clone();
    let allocations = tracked_allocations(|| {
        for mut tile in BoundTiles::new(&mut app.world) {
            tile.model = replacement.clone();
        }
        ViewRegistry::reconcile_observations(&mut app.world);
    });

    assert_eq!(allocations, 0);
    flush_signal_dirty(&mut app.world);
}
#[test]
fn removing_one_view_binding_preserves_another_on_the_same_entity() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("first", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    app.with_widget(
        make_view("second", 61)
            .with_filter::<OtherBoundTile>()
            .with_observation(observe_other_bound_tile, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    app.world.insert(
        entity,
        OtherBoundTile {
            model: model.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);

    app.world.remove::<BoundTile>(entity);
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    app.world.remove::<OtherBoundTile>(entity);
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);
    model.set(2);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
}
#[test]
fn existing_components_attach_when_observed_view_is_registered() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    app.with_widget(paint_bound_tile::view());
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn generated_view_borrows_current_model_only_while_painting() {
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

    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    let view = paint_bound_tile::view();
    let style = Style::default();
    let rect = Rect::new(0, 0, 32, 32);
    let mut renderer = StubRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );
    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    assert!(!ctx.background_handled());

    model.set(1);
    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    assert!(ctx.background_handled());
    model.set(2);
}
#[test]
fn generated_view_reads_two_instances_and_two_aliases() {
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

    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(BoundState { value: 1 }).finish();
    let second = app.add_model(BoundState { value: 2 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        PairTile {
            first: first.clone(),
            second: second.clone(),
        },
    );
    let view = paint_pair_tile::view();
    let style = Style::default();
    let rect = Rect::new(0, 0, 32, 32);
    let mut renderer = StubRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );
    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    assert!(ctx.background_handled());

    app.world.insert(
        entity,
        PairTile {
            first: first.clone(),
            second: first,
        },
    );
    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    assert!(!ctx.background_handled());
}
#[test]
fn optional_model_view_runs_with_and_without_an_instance() {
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

    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 7 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        OptionalBoundTile {
            model: None,
            visits: Cell::new(0),
            seen: Cell::new(None),
        },
    );
    let view = paint_optional_bound_tile::view();
    let style = Style::default();
    let rect = Rect::new(0, 0, 32, 32);
    let mut renderer = StubRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );

    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    let component = app.world.get::<OptionalBoundTile>(entity).unwrap();
    assert_eq!(component.visits.get(), 1);
    assert_eq!(component.seen.get(), None);
    assert!(!ctx.background_handled());

    app.world.insert(
        entity,
        OptionalBoundTile {
            model: Some(model),
            visits: Cell::new(1),
            seen: Cell::new(None),
        },
    );
    (view.render().expect("paint view"))(&app.world, entity, &mut ctx);
    let component = app.world.get::<OptionalBoundTile>(entity).unwrap();
    assert_eq!(component.visits.get(), 2);
    assert_eq!(component.seen.get(), Some(7));
    assert!(ctx.background_handled());
}
#[test]
fn optional_model_observation_rebinds_without_allocating() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(paint_optional_bound_tile::view());
    let entity = app.world.spawn_empty();

    for bound in [None, Some(model.clone()), None, Some(model.clone())] {
        app.world.insert(
            entity,
            OptionalBoundTile {
                model: bound,
                visits: Cell::new(0),
                seen: Cell::new(None),
            },
        );
        ViewRegistry::reconcile_observations(&mut app.world);
    }
    app.world.remove::<VisualDirty>(entity);

    let allocations = tracked_allocations(|| {
        app.world.insert(
            entity,
            OptionalBoundTile {
                model: None,
                visits: Cell::new(0),
                seen: Cell::new(None),
            },
        );
        ViewRegistry::reconcile_observations(&mut app.world);
    });
    assert_eq!(allocations, 0);

    app.world.remove::<VisualDirty>(entity);
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));

    let allocations = tracked_allocations(|| {
        app.world.insert(
            entity,
            OptionalBoundTile {
                model: Some(model.clone()),
                visits: Cell::new(0),
                seen: Cell::new(None),
            },
        );
        ViewRegistry::reconcile_observations(&mut app.world);
    });
    assert_eq!(allocations, 0);
    app.world.remove::<VisualDirty>(entity);
    model.set(2);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn generated_view_subscribes_to_named_revision() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(VisualState { value: 0 }).finish();
    app.with_widget(paint_visual_tile::view());
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        VisualTile {
            visual: model.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    app.world.remove::<VisualDirty>(entity);
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}
#[test]
fn generic_component_view_creates_a_monomorphized_adapter() {
    let view = paint_generic_tile::view::<u8>();
    assert_eq!(
        view.component_filter(),
        Some(crate::ecs::ComponentKey::of::<GenericTile<u8>>())
    );
    let other = paint_generic_tile::view::<u16>();
    assert_eq!(
        other.component_filter(),
        Some(crate::ecs::ComponentKey::of::<GenericTile<u16>>())
    );
    assert_ne!(view.component_filter(), other.component_filter());
    let systems: [crate::ecs::System; 0] = [];
    let view = view.with_systems(systems);
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(
                view.component_filter(),
                Some(crate::ecs::ComponentKey::of::<GenericTile<u8>>())
            );
        }),
        0
    );
    assert_eq!(
        View::systems_only("unfiltered", &[]).component_filter(),
        None
    );
}
#[test]
fn generated_view_preserves_existing_builder_options() {
    let view = paint_options::view();
    assert_eq!(view.priority(), Some(42));
    assert!(view.auto_attach().is_some());
    assert!(view.inputs().is_some());
    assert_eq!(view.systems.len(), 1);
}
#[test]
fn generated_view_rejects_model_writes_and_restores_scope_after_panic() {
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

    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    let view = invalid_writing_view::view();
    let style = Style::default();
    let rect = Rect::new(0, 0, 32, 32);
    let mut renderer = StubRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        view.paint(&app.world, entity, &mut ctx);
    }));
    assert!(failure.is_err());
    assert_eq!(model.value(), 0);
    model.set(2);
    assert_eq!(model.value(), 2);
}
#[test]
fn despawned_observed_component_releases_its_subscription() {
    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(BoundState { value: 0 }).finish();
    app.with_widget(
        make_view("bound", 60)
            .with_filter::<BoundTile>()
            .with_observation(observe_bound_tile, 1),
    );
    let entity = app.world.spawn_empty();
    app.world.insert(
        entity,
        BoundTile {
            model: model.clone(),
        },
    );
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(app.world.despawn(entity));
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(
        app.world
            .resource::<ViewRegistry>()
            .unwrap()
            .bindings
            .iter()
            .all(|binding| !binding.active && binding.subscriptions.subscriptions.is_empty())
    );
    model.set(1);
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.is_alive(entity));
}
