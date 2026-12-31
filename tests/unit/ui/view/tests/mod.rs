use super::*;
use crate::core::model::ModelHandle;
use crate::core::reactive::flush_signal_dirty;
use crate::ecs::query::system::{ComponentDriver, SystemQuery, Write};
use crate::test_support::tracked_allocations;
use crate::types::Fixed;
use crate::ui::dirty::{Dirty, VisualDirty};
use core::cell::Cell;
#[crate::model]
struct BoundState {
    #[observe]
    value: u32,
}

#[crate::model]
impl BoundState {
    fn set(&mut self, value: u32) {
        self.value = value;
    }
}

#[derive(Clone, Copy)]
struct VisualChange(u8);

impl VisualChange {
    const REDRAW: Self = Self(1);

    fn contains(self, mask: Self) -> bool {
        self.0 & mask.0 == mask.0
    }
}

#[crate::model(change = VisualChange, watch(visual = VisualChange::REDRAW))]
struct VisualState {
    value: u32,
}

#[crate::model]
impl VisualState {
    fn set(&mut self, value: u32) -> VisualChange {
        self.value = value;
        VisualChange::REDRAW
    }
}

#[crate::component]
struct VisualTile {
    visual: model!(VisualState),
}

#[crate::component]
struct GenericTile<T: Copy + 'static> {
    value: T,
}

#[crate::component]
struct VisualOnlyTile;

#[crate::component]
struct LayoutTile;

#[crate::component]
struct BehaviorOnlyTile;

struct BehaviorTicks(u32);

#[crate::system(order = Normal, expect = [BehaviorOnlyTile])]
fn tick_behavior(ticks: res!(mut BehaviorTicks)) {
    ticks.0 += 1;
}

#[crate::view(component = BehaviorOnlyTile, name = "BehaviorOnly", systems = [tick_behavior::system()])]
fn behavior_only_view() {}

#[crate::component]
struct BoundTile {
    model: model!(BoundState),
}

#[crate::component]
struct OtherBoundTile {
    model: model!(BoundState),
}

#[crate::component]
struct PairTile {
    first: model!(BoundState),
    second: model!(BoundState),
}

#[crate::component]
struct OptionalBoundTile {
    model: model!(optional BoundState),
    visits: Cell<u8>,
    seen: Cell<Option<u32>>,
}

struct OptionalPaintResource(u32);

#[crate::component]
struct ResourceTile {
    seen: Cell<Option<u32>>,
    visits: Cell<u32>,
}

#[crate::view(component = ResourceTile)]
fn paint_resource_tile(
    tile: component!(),
    value: res!(optional self::OptionalPaintResource),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    tile.seen.set(value.as_deref().map(|value| value.0));
    tile.visits.set(tile.visits.get() + 1);
    let _ = theme;
    paint.set_background_handled(value.is_some());
}

fn observe_bound_tile(world: &World, entity: Entity, bindings: &mut ViewObservationBindings) {
    let tile = world.get::<BoundTile>(entity).expect("bound tile");
    bindings.watch(|invalidation| {
        tile.model
            .subscribe_observed(0, world, entity, invalidation)
    });
}

fn observe_other_bound_tile(world: &World, entity: Entity, bindings: &mut ViewObservationBindings) {
    let tile = world
        .get::<OtherBoundTile>(entity)
        .expect("other bound tile");
    bindings.watch(|invalidation| {
        tile.model
            .subscribe_observed(0, world, entity, invalidation)
    });
}

#[crate::view(component = BoundTile, priority = 62)]
fn paint_bound_tile(model: model!(component.model, watch(value)), paint: paint!()) {
    paint.set_background_handled(model.value > 0);
}

#[crate::view(component = PairTile)]
fn paint_pair_tile(
    first: model!(component.first, watch(value)),
    second: model!(component.second, watch(value)),
    paint: paint!(),
) {
    paint.set_background_handled(first.value < second.value);
}

#[crate::view(component = OptionalBoundTile)]
fn paint_optional_bound_tile(
    component_data: component!(),
    model: model!(optional component.model, watch(value)),
    paint: paint!(),
) {
    component_data.visits.set(component_data.visits.get() + 1);
    component_data.seen.set(model.map(|model| model.value));
    paint.set_background_handled(model.is_some());
}

#[crate::view(component = VisualTile)]
fn paint_visual_tile(_visual: model!(component.visual, watch(visual_revision)), paint: paint!()) {
    paint.set_background_handled(true);
}

#[crate::view(component = GenericTile<T>)]
fn paint_generic_tile<T: Copy + 'static>(component: component!(), paint: paint!()) {
    let _ = component.value;
    paint.set_background_handled(true);
}

#[crate::view(component = BoundTile)]
fn invalid_writing_view(component: component!()) {
    component.model.set(7);
}

#[crate::event]
fn options_attach() {}

#[crate::event]
fn options_gesture(_tap: event!(crate::input::event::gesture::Tap)) -> bool {
    false
}

fn options_system(_: &mut World) -> Result<(), crate::ecs::CommandError> {
    Ok(())
}

#[crate::view(
        component = GenericTile<u8>,
        priority = 42,
        attach = options_attach::callback(),
        input = options_gesture::callback(),
        systems = [crate::ecs::System::new("options", 100, options_system)]
    )]
fn paint_options(component: component!(), theme: res!(crate::ui::Theme)) {
    let _ = (component.value, theme);
}

fn dummy_render(_world: &World, _entity: Entity, _ctx: &mut PaintCtx<'_>) {}

fn make_view(name: &'static str, priority: u8) -> View {
    View::new(name, priority, dummy_render)
}

mod output_contracts {
    use super::*;
    use crate::render::texture::ColorFormat;
    use crate::ui::offscreen::{BufferKey, OffscreenRender, WidgetTexture};
    use crate::ui::outputs::Outputs;
    use crate::ui::widgets::WidgetTransform;
    use crate::ui::{Hidden, Parent};

    struct Sources {
        first: Entity,
        second: Option<Entity>,
    }

    impl crate::ecs::Component for Sources {
        const DECLARATION: crate::ecs::bundle::ComponentDeclaration = crate::ui::defaults::declare(
            &crate::ui::defaults::Mount {
                require: None,
                outputs: &[
                    OutputDependency::current::<WidgetTexture>(|world, owner| {
                        Some(world.get::<Self>(owner)?.first)
                    }),
                    OutputDependency::current::<WidgetTexture>(|world, owner| {
                        world.get::<Self>(owner)?.second
                    }),
                ],
            },
            &mirui_schema::widget::DefaultStyle::Plain,
        );
    }

    struct OtherSource(Entity);

    impl crate::ecs::Component for OtherSource {
        const DECLARATION: crate::ecs::bundle::ComponentDeclaration = crate::ui::defaults::declare(
            &crate::ui::defaults::Mount {
                require: None,
                outputs: &[OutputDependency::current::<WidgetTexture>(
                    |world, owner| Some(world.get::<Self>(owner)?.0),
                )],
            },
            &mirui_schema::widget::DefaultStyle::Plain,
        );
    }

    struct RetainedSource(Entity);

    impl crate::ecs::Component for RetainedSource {
        const DECLARATION: crate::ecs::bundle::ComponentDeclaration = crate::ui::defaults::declare(
            &crate::ui::defaults::Mount {
                require: None,
                outputs: &[
                    OutputDependency::current::<WidgetTexture>(|world, owner| {
                        Some(world.get::<Self>(owner)?.0)
                    }),
                    OutputDependency::previous::<WidgetTexture>(),
                ],
            },
            &mirui_schema::widget::DefaultStyle::Plain,
        );
    }

    struct OwnerHistory;

    impl crate::ecs::Component for OwnerHistory {
        const DECLARATION: crate::ecs::bundle::ComponentDeclaration = crate::ui::defaults::declare(
            &crate::ui::defaults::Mount {
                require: None,
                outputs: &[OutputDependency::previous::<WidgetTexture>()],
            },
            &mirui_schema::widget::DefaultStyle::Plain,
        );
    }

    struct OtherOwnerHistory;

    impl crate::ecs::Component for OtherOwnerHistory {
        const DECLARATION: crate::ecs::bundle::ComponentDeclaration = crate::ui::defaults::declare(
            &crate::ui::defaults::Mount {
                require: None,
                outputs: &[OutputDependency::previous::<WidgetTexture>()],
            },
            &mirui_schema::widget::DefaultStyle::Plain,
        );
    }

    fn registry<C: crate::ecs::Component>() -> ViewRegistry {
        let mut registry = ViewRegistry::default();
        registry.insert(make_view("output-reader", 60).with_filter::<C>());
        registry
    }

    fn requested(world: &World, entity: Entity) -> bool {
        world
            .resource::<Outputs<WidgetTexture>>()
            .is_some_and(|outputs| outputs.is_requested(entity))
    }

    fn clear_dirty(world: &mut World, entities: &[Entity]) {
        for &entity in entities {
            world.remove::<Dirty>(entity);
            world.remove::<VisualDirty>(entity);
        }
    }

    fn publish(world: &World, entity: Entity, generation: u32) {
        let outputs = world.resource::<Outputs<WidgetTexture>>().unwrap();
        let _batch = outputs.begin_batch();
        let write = outputs
            .prepare_test_texture(BufferKey {
                entity,
                w: 2,
                h: 2,
                format: ColorFormat::RGBA8888,
                generation,
                layout_rect: Rect::new(0, 0, 2, 2),
                local_bounds: Rect::new(0, 0, 2, 2),
                scale: Fixed::ONE,
            })
            .expect("output write");
        assert!(write.publish());
    }

    #[test]
    fn output_declarations_are_cold_until_a_matching_view_is_registered() {
        let mut world = World::default();
        let source = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(
            owner,
            Sources {
                first: source,
                second: None,
            },
        );
        let mut views = ViewRegistry::default();
        views.insert(make_view("unrelated", 60).with_filter::<VisualOnlyTile>());
        world.insert_resource(views);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(world.resource::<Outputs<WidgetTexture>>().is_none());
        assert!(world.resource::<OutputRelations>().is_none());

        world
            .resource_mut::<ViewRegistry>()
            .unwrap()
            .insert(View::systems_only("late-reader", &[]).with_filter::<Sources>());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(requested(&world, source));
        assert!(!world.has::<OffscreenRender>(source));
    }

    #[test]
    fn late_output_kinds_install_once_and_reconcile_each_pass() {
        #[derive(Default)]
        struct Calls {
            installed: [usize; 2],
            reconciled: [Cell<usize>; 2],
        }
        struct Probe<const N: usize>;
        impl<const N: usize> crate::ui::outputs::private::OutputKind for Probe<N> {
            type Driver = ();
            fn install(world: &mut World) {
                world.resource_mut::<Calls>().unwrap().installed[N] += 1;
            }
            fn reconcile(world: &World) {
                let calls = &world.resource::<Calls>().unwrap().reconciled[N];
                calls.set(calls.get() + 1);
            }
        }
        impl<const N: usize> crate::ui::outputs::Output for Probe<N> {
            type Storage = ();
            type Record = ();
            type Read<'a> = ();
            fn read<'a>(_: core::cell::Ref<'a, ()>, _: ()) -> Option<()> {
                Some(())
            }
        }
        impl<const N: usize> crate::ecs::Component for Probe<N> {
            const DECLARATION: crate::ecs::bundle::ComponentDeclaration =
                crate::ui::defaults::declare(
                    &crate::ui::defaults::Mount {
                        require: None,
                        outputs: &[OutputDependency::current::<Self>(|_, _| None)],
                    },
                    &mirui_schema::widget::DefaultStyle::Plain,
                );
        }
        let mut world = World::default();
        world.insert_resource(Calls::default());
        world.insert_resource(registry::<Probe<0>>());
        ViewRegistry::reconcile_observations(&mut world);
        ViewRegistry::reconcile_observations(&mut world);
        world
            .resource_mut::<ViewRegistry>()
            .unwrap()
            .insert(make_view("late output", 0).with_filter::<Probe<1>>());
        ViewRegistry::reconcile_observations(&mut world);
        ViewRegistry::reconcile_observations(&mut world);
        let calls = world.resource::<Calls>().unwrap();
        assert_eq!(calls.installed, [1, 1]);
        assert_eq!(calls.reconciled.each_ref().map(Cell::get), [4, 2]);
        world.remove_resource::<OutputRelations>();
        ViewRegistry::reconcile_observations(&mut world);
        let calls = world.resource::<Calls>().unwrap();
        assert_eq!(calls.installed, [1, 1]);
        assert_eq!(calls.reconciled.each_ref().map(Cell::get), [5, 3]);
    }

    #[test]
    fn output_registration_survives_relation_storage_replacement() {
        let mut world = World::default();
        let source = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(owner, OtherSource(source));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(requested(&world, source));

        for _ in 0..3 {
            world.remove_resource::<OutputRelations>();
            ViewRegistry::reconcile_observations(&mut world);
            assert!(requested(&world, source));
            world.remove::<OtherSource>(owner);
            ViewRegistry::reconcile_observations(&mut world);
            assert!(!requested(&world, source));
            world.insert(owner, OtherSource(source));
            ViewRegistry::reconcile_observations(&mut world);
            assert!(requested(&world, source));
        }
        assert_eq!(
            tracked_allocations(|| ViewRegistry::reconcile_observations(&mut world)),
            0,
        );
    }

    #[test]
    fn output_publications_use_the_registered_views_invalidation_policy() {
        let mut world = World::default();
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(1024));
        let source = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(owner, OtherSource(source));
        let mut views = ViewRegistry::default();
        views.insert(
            make_view("layout-output-reader", 60)
                .with_filter::<OtherSource>()
                .with_invalidation(ViewInvalidation::Layout),
        );
        world.insert_resource(views);
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[source, owner]);
        publish(&world, source, 0);
        ViewRegistry::propagate_output_publications(&mut world);
        assert!(world.has::<Dirty>(owner));
        assert!(!world.has::<Dirty>(source));
        assert!(
            world
                .resource::<Outputs<WidgetTexture>>()
                .unwrap()
                .get(source)
                .is_some()
        );
    }

    #[test]
    fn independent_slots_components_and_registrations_share_only_source_storage() {
        let mut world = World::default();
        let first = world.spawn_empty();
        let second = world.spawn_empty();
        let third = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(
            owner,
            Sources {
                first,
                second: Some(second),
            },
        );
        world.insert(owner, OtherSource(third));
        let transform = Transform::translate(Fixed::from_int(7), Fixed::from_int(11));
        world.insert(owner, WidgetTransform(transform));
        let explicit = OffscreenRender::with_scale(Fixed::HALF);
        world.insert(first, explicit);
        let mut views = registry::<Sources>();
        views.insert(make_view("another-registration", 61).with_filter::<Sources>());
        views.insert(make_view("another-component", 62).with_filter::<OtherSource>());
        world.insert_resource(views);
        ViewRegistry::reconcile_observations(&mut world);
        for source in [first, second, third] {
            assert!(requested(&world, source));
        }
        assert_eq!(world.get::<WidgetTransform>(owner).unwrap().0, transform);
        assert_eq!(
            world.get::<OffscreenRender>(first).unwrap().scale,
            Fixed::HALF
        );

        world.remove::<Sources>(owner);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, first));
        assert!(!requested(&world, second));
        assert!(requested(&world, third));
        assert_eq!(
            world.get::<OffscreenRender>(first).unwrap().scale,
            Fixed::HALF
        );
        assert_eq!(world.get::<WidgetTransform>(owner).unwrap().0, transform);
    }

    #[test]
    fn final_source_swaps_do_not_transiently_release_shared_outputs() {
        let mut world = World::default();
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(1024));
        let first = world.spawn_empty();
        let second = world.spawn_empty();
        let left = world.spawn_empty();
        let right = world.spawn_empty();
        world.insert(left, OtherSource(first));
        world.insert(right, OtherSource(second));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[first, second, left, right]);
        publish(&world, first, 0);
        publish(&world, second, 0);

        world.get_mut::<OtherSource>(left).unwrap().0 = second;
        world.get_mut::<OtherSource>(right).unwrap().0 = first;
        ViewRegistry::reconcile_observations(&mut world);
        let outputs = world.resource::<Outputs<WidgetTexture>>().unwrap();
        assert!(outputs.get(first).is_some());
        assert!(outputs.get(second).is_some());
    }

    #[test]
    fn source_subtree_changes_visibility_and_generation_invalidate_consumers() {
        let mut world = World::default();
        let source = world.spawn_empty();
        let child = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(child, Parent(source));
        world.insert(owner, OtherSource(source));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[source, child, owner]);
        world.invalidate_visual(child);
        ViewRegistry::invalidate_queries(&mut world);
        assert!(world.has::<VisualDirty>(owner));

        clear_dirty(&mut world, &[source, child, owner]);
        world.insert(source, Hidden);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(world.remove::<VisualDirty>(owner).is_some());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!world.has::<VisualDirty>(owner));

        world.remove::<Hidden>(source);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(world.remove::<VisualDirty>(owner).is_some());
        assert!(world.despawn(source));
        let replacement = world.spawn_empty();
        assert_eq!(replacement.id, source.id);
        assert_ne!(replacement.generation, source.generation);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(world.has::<VisualDirty>(owner));
        assert!(!requested(&world, source));
        assert!(!requested(&world, replacement));
    }

    #[test]
    fn source_identity_changes_reset_only_the_consumers_own_history() {
        let mut world = World::default();
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(1024));
        let first = world.spawn_empty();
        let second = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(owner, RetainedSource(first));
        world.insert_resource(registry::<RetainedSource>());
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[first, second, owner]);
        publish(&world, owner, 0);
        publish(&world, owner, 1);
        assert!(
            world
                .resource::<Outputs<WidgetTexture>>()
                .unwrap()
                .previous(owner)
                .is_some()
        );

        world.invalidate_visual(first);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(
            world
                .resource::<Outputs<WidgetTexture>>()
                .unwrap()
                .previous(owner)
                .is_some()
        );
        world.get_mut::<RetainedSource>(owner).unwrap().0 = second;
        ViewRegistry::reconcile_observations(&mut world);
        let outputs = world.resource::<Outputs<WidgetTexture>>().unwrap();
        assert!(outputs.previous(owner).is_none());
        assert!(outputs.state(owner).unwrap().retained);
        assert!(!requested(&world, first));
        assert!(requested(&world, second));
    }

    #[test]
    fn publication_invalidates_current_consumers_only_once() {
        let mut world = World::default();
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(1024));
        let source = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(owner, OtherSource(source));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[source, owner]);
        publish(&world, source, 0);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(world.remove::<VisualDirty>(owner).is_some());
        world
            .resource::<crate::ui::outputs::relations::OutputRelations>()
            .unwrap()
            .acknowledge(&world, &[owner]);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!world.has::<VisualDirty>(owner));
    }

    #[test]
    fn history_requests_share_storage_without_creating_self_invalidation() {
        let mut world = World::default();
        world.insert_resource(Outputs::<WidgetTexture>::with_budget(1024));
        let owner = world.spawn_empty();
        world.insert(owner, OwnerHistory);
        world.insert(owner, OtherOwnerHistory);
        let mut views = registry::<OwnerHistory>();
        views.insert(make_view("other-history", 61).with_filter::<OtherOwnerHistory>());
        world.insert_resource(views);
        ViewRegistry::reconcile_observations(&mut world);
        clear_dirty(&mut world, &[owner]);
        publish(&world, owner, 0);
        publish(&world, owner, 1);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!world.has::<VisualDirty>(owner));

        world.remove::<OwnerHistory>(owner);
        ViewRegistry::reconcile_observations(&mut world);
        let outputs = world.resource::<Outputs<WidgetTexture>>().unwrap();
        assert!(outputs.state(owner).unwrap().retained);
        assert!(outputs.previous(owner).is_some());
        world.remove::<OtherOwnerHistory>(owner);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, owner));
    }

    #[test]
    fn replacing_removing_and_reusing_registries_reconciles_old_demands() {
        let mut world = World::default();
        let first = world.spawn_empty();
        let second = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(
            owner,
            Sources {
                first,
                second: None,
            },
        );
        world.insert(owner, OtherSource(second));
        world.insert_resource(registry::<Sources>());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(requested(&world, first));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, first));
        assert!(requested(&world, second));

        let views = world.remove_resource::<ViewRegistry>().unwrap();
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, second));
        world.insert_resource(views);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(requested(&world, second));
        clear_dirty(&mut world, &[first, second, owner]);
        world.insert_resource(ViewRegistry::default());
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, second));
        assert!(world.has::<VisualDirty>(owner));

        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        world.despawn(owner);
        ViewRegistry::reconcile_observations(&mut world);
        assert!(!requested(&world, second));
    }

    #[test]
    fn output_rebinding_reads_final_fields_without_steady_allocations() {
        let mut world = World::default();
        let first = world.spawn_empty();
        let intermediate = world.spawn_empty();
        let final_source = world.spawn_empty();
        let owner = world.spawn_empty();
        world.insert(owner, OtherSource(first));
        world.insert_resource(registry::<OtherSource>());
        ViewRegistry::reconcile_observations(&mut world);
        for source in [intermediate, final_source, first] {
            world.get_mut::<OtherSource>(owner).unwrap().0 = source;
            ViewRegistry::reconcile_observations(&mut world);
        }
        clear_dirty(&mut world, &[first, intermediate, final_source, owner]);
        let allocations = tracked_allocations(|| {
            world.get_mut::<OtherSource>(owner).unwrap().0 = intermediate;
            world.get_mut::<OtherSource>(owner).unwrap().0 = final_source;
            ViewRegistry::reconcile_observations(&mut world);
        });
        assert_eq!(allocations, 0);
        assert!(!requested(&world, first));
        assert!(!requested(&world, intermediate));
        assert!(requested(&world, final_source));
    }
}

mod catalog {
    use crate::app::App;
    use crate::test_support::tracked_allocations;
    use crate::ui::{ViewRegistry, widgets::Checkbox};
    fn names(w: &crate::ecs::World) -> Vec<&'static str> {
        w.resource::<ViewRegistry>()
            .unwrap()
            .iter()
            .map(|v| v.name())
            .collect()
    }
    #[test]
    fn matching_is_per_app_and_repeated_check_is_allocation_free() {
        for _ in 0..2 {
            let mut app = App::headless(64, 40);
            let _root = app.spawn_root().id();
            ViewRegistry::demand::<Checkbox>(&mut app.world);
            let again = tracked_allocations(|| {
                for _ in 0..1000 {
                    ViewRegistry::demand::<Checkbox>(&mut app.world);
                }
            });
            assert_eq!(again, 0);
            assert_eq!(names(&app.world), ["Children", "Style", "Checkbox"]);
        }
    }
    #[test]
    fn all_fixed_declarations_match_their_actual_factory() {
        use crate::ui::widgets::*;
        let mut app = App::headless(64, 40);
        macro_rules! demand {($($c:ty),+)=>{$(ViewRegistry::demand::<$c>(&mut app.world);)+};}
        demand!(
            Button,
            Checkbox,
            ProgressBar,
            TabBar,
            TextInput,
            TextEditing,
            CodeEditor,
            Image,
            Text,
            StaticGlyphRun,
            Slider,
            Switch,
            TabContent,
            LazyList,
            Table,
            TreeNavigation,
            ListSelection,
            FollowBounds,
            Popover,
            SplitPane,
            crate::input::event::scroll::ScrollOffset,
            MirrorOf,
            TemporalMix,
            BackgroundBlur,
            DropShadow,
            DropGlow,
            Icon,
            Canvas,
            Scrollbar,
            Divider,
            Spinner,
            TreeGuides,
            HelpBar,
            Disclosure,
            Tooltip,
            tooltip::TooltipOverlay,
            Dialog,
            FloatingPanel,
            Select,
            select::SelectPopup,
            NumberInput,
            ColorPicker,
            color_picker::ColorPickerPopup,
            ContextMenu,
            context_menu::ContextMenuPopup
        );
        let mut actual = names(&app.world);
        let full = ViewRegistry::with_builtins();
        let mut expected: Vec<_> = full.iter().map(|v| v.name()).collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 47);
    }
}

mod paint_and_layout;
mod queries_and_models;
mod registration_and_input;
