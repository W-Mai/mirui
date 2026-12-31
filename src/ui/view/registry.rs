use crate::ecs::ComponentKey;
use alloc::{rc::Rc, vec::Vec};
use core::any::TypeId;
use core::cell::Cell;

use super::{
    ActiveCursorFn, CursorHook, LayoutStyleHook, LeafIntrinsicHook, PaintPhase, QueryScope, View,
    ViewInvalidation, ViewObservationBindings,
};
use crate::ecs::{Entity, World};
use crate::ui::{self, Style, outputs::relations::OutputRelations};

#[derive(Default)]
pub struct ViewRegistry {
    layout_updates: Option<Rc<Vec<super::LayoutUpdate>>>,
    pub(super) pending_systems: bool,
    pub(super) views: Vec<View>,
    input_attach_plan: Option<Rc<Vec<crate::ui::lifecycle::InputAttach>>>,
    input_attach_ready: Cell<bool>,
    has_reconcile_hooks: bool,
    has_output_views: bool,
    prepared_layout_plan: Option<Rc<Vec<ui::prepared_layout::RegisteredLayout>>>,
    paint_order: Vec<usize>,
    after_children_paint_order: Vec<usize>,
    leaf_intrinsics: Vec<LeafIntrinsicHook>,
    layout_style_overrides: Vec<LayoutStyleHook>,
    cursor_hooks: Vec<CursorHook>,
    active_cursor_hooks: Vec<ActiveCursorFn>,
    font_metric_components: Vec<ComponentKey>,
    has_font_metric_intrinsics: bool,
    /// Moves each time a paint hook is added or removed, so a cache keyed
    /// by paint position can tell the order changed though its length did
    /// not.
    paint_revision: u64,
    next_registration: u64,
    pub(super) bindings: Vec<ViewBinding>,
    typography: ui::style::TypographyDeclarations,
    owner: Option<crate::ecs::world::WorldId>,
    output_registration: Option<u64>,
}

pub(super) struct ViewBinding {
    pub(super) entity: Entity,
    pub(super) registration_id: u64,
    pub(super) active: bool,
    pub(super) subscriptions: ViewObservationBindings,
}

impl ViewRegistry {
    // Automatic installation can happen during composition or while the
    // scheduler is running. Keep the static templates on their View until
    // composition returns to App or the next systems pass starts.
    pub(crate) fn install_pending(&mut self, scheduler: &mut crate::ecs::SystemScheduler) -> bool {
        if !core::mem::take(&mut self.pending_systems) {
            return false;
        }
        while let Some(view) = self
            .views
            .iter_mut()
            .filter(|v| !v.systems.is_empty())
            .min_by_key(|v| v.definition.order)
        {
            for system in core::mem::take(&mut view.systems) {
                scheduler.add(system.into());
            }
        }
        true
    }

    /// Rebind changed components before layout and paint inspect their state.
    pub(crate) fn reconcile_observations(world: &mut World) {
        ui::lifecycle::prepare(world);
        let registered = world.with_resource_box::<Self, _>(|registry, world| {
            let owner = world.id();
            match registry.owner {
                None => registry.owner = Some(owner),
                Some(registered) => {
                    assert_eq!(registered, owner, "ViewRegistry belongs to a different App")
                }
            }
            if registry.has_output_views && world.resource::<OutputRelations>().is_none() {
                world.insert_resource(OutputRelations::default());
            }
            let tracking_changed = registry.prepare_tracking(world);
            if world.resource::<OutputRelations>().is_some() {
                registry.reconcile_with_output_relations(world, tracking_changed);
            } else {
                world.drain_component_changes(|world, change| {
                    registry.apply_change(world, change, None);
                });
                registry.invalidate_pending_queries(world);
            }
        });
        if registered.is_none() {
            Self::reconcile_unregistered(world);
        }
    }

    #[cold]
    #[inline(never)]
    fn reconcile_with_output_relations(&mut self, world: &mut World, tracking_changed: bool) {
        world.with_resource_box::<OutputRelations, _>(|relations, world| {
            let activated = relations.activate(world, &mut self.output_registration);
            if activated {
                ui::render_system::output_plan::invalidate_measurements(world);
                for view in &self.views {
                    if !view.definition.output_dependencies.is_empty() {
                        world.watch_component_type(
                            view.component_filter().expect("output component filter"),
                        );
                    }
                }
            }
            if tracking_changed || activated {
                for view in &self.views {
                    for dependency in view.definition.output_dependencies {
                        relations.register(&dependency.descriptor);
                    }
                }
            }
            world.drain_component_changes(|world, change| {
                self.apply_change(world, change, Some(relations));
            });
            self.invalidate_pending_queries(world);
            relations.reconcile(world);
        });
    }

    #[cold]
    #[inline(never)]
    fn reconcile_unregistered(world: &mut World) {
        ui::render_system::output_plan::invalidate_measurements(world);
        world.with_resource_box::<OutputRelations, _>(|relations, world| {
            relations.clear(world);
            relations.reconcile(world);
        });
    }

    pub(crate) fn invalidate_queries(world: &mut World) {
        Self::reconcile_observations(world);
    }

    #[inline]
    fn prepare_tracking(&mut self, world: &mut World) -> bool {
        // Views are appended and prepared in registration order; the ready prefix is contiguous.
        if self
            .views
            .last()
            .is_none_or(|view| view.definition.component_tracking_ready)
        {
            return false;
        }
        self.prepare_tracking_cold(world)
    }

    #[cold]
    #[inline(never)]
    fn prepare_tracking_cold(&mut self, world: &mut World) -> bool {
        ui::render_system::output_plan::invalidate_measurements(world);
        if !self.views[0].definition.component_tracking_ready {
            world.watch_component_type(TypeId::of::<Style>());
            world.watch_component_type(TypeId::of::<ui::Outline>());
            world.watch_component_type(TypeId::of::<ui::Parent>());
            world.watch_component_type(TypeId::of::<ui::widgets::WidgetTransform>());
            world.watch_component_type(TypeId::of::<ui::widgets::WidgetTransform3D>());
            world.watch_component_type(TypeId::of::<ui::widgets::TransformOrigin>());
            world.watch_component_type(TypeId::of::<ui::NodeOpacity>());
            world.watch_component_type(TypeId::of::<ui::OffscreenRender>());
        }
        for view in self
            .views
            .iter_mut()
            .filter(|view| !view.definition.component_tracking_ready)
        {
            // A standalone registry can be populated before it has an owning
            // World. App also prepares these resources eagerly for first input.
            view.setup(world);
            for dependency in view.definition.output_dependencies {
                (dependency.descriptor.install)(world);
            }
            if let Some(type_id) = view.component_filter() {
                world.watch_component_type(type_id);
            }
            view.definition.query_dependencies.for_each(|dependency| {
                world.watch_query_dependency_type(dependency);
                if view.component_filter() != Some(dependency) {
                    world.watch_component_type(dependency);
                }
            });
            if !view.definition.query_dependencies.is_empty() {
                Self::invalidate_instances(world, view);
            }
            view.definition.component_tracking_ready = true;
        }
        true
    }

    /// Invalidate readers of a published component without re-running attachment or output preparation.
    pub(crate) fn component_published<T: crate::ecs::Component>(world: &mut World, entity: Entity) {
        let changed = ComponentKey::of::<T>();
        world.with_resource_box::<Self, _>(|registry, world| {
            for view in &registry.views {
                let owns_component = view.component_filter() == Some(changed);
                if !owns_component && !view.definition.query_dependencies.contains(changed) {
                    continue;
                }
                if !owns_component && view.definition.query_scope.get() != QueryScope::Local {
                    Self::invalidate_instances(world, view);
                } else if owns_component
                    || view
                        .component_filter()
                        .is_some_and(|kind| world.has_type(entity, kind))
                {
                    match view.invalidation() {
                        ViewInvalidation::Visual => world.invalidate_visual(entity),
                        ViewInvalidation::Layout => world.invalidate(entity),
                    }
                }
            }
        });
    }

    /// Mark consumers of newly published results without invalidating prepared producers.
    #[inline(never)]
    pub(crate) fn propagate_output_publications(world: &mut World) {
        world.with_resource_box::<OutputRelations, _>(|relations, world| {
            relations.propagate_publications(world);
        });
    }

    fn is_derived_layout_handle(key: ComponentKey) -> bool {
        key == ComponentKey::of::<crate::text::TextLayoutHandle>()
            || key
                == ComponentKey::of::<
                    crate::ui::widgets::text_editing::geometry::TextEditingLayoutHandle,
                >()
    }

    fn invalidate_pending_queries(&self, world: &mut World) {
        world.drain_query_dependency_changes(|world, changed, cause| {
            let visual_only = cause == crate::ecs::world::QueryDependencyCause::Component
                && Self::is_derived_layout_handle(changed);
            for view in &self.views {
                if (cause == crate::ecs::world::QueryDependencyCause::Source
                    || view.definition.query_scope.get() != QueryScope::Local)
                    && view.definition.query_dependencies.contains(changed)
                {
                    if visual_only {
                        Self::invalidate_instances_visual(world, view);
                    } else {
                        Self::invalidate_instances(world, view);
                    }
                }
            }
        });
    }

    fn invalidate_instances(world: &mut World, view: &View) {
        if let Some(type_id) = view.component_filter() {
            world.for_each_stable_type(type_id, |world, entity| match view.invalidation() {
                ViewInvalidation::Visual => world.invalidate_visual(entity),
                ViewInvalidation::Layout => world.invalidate(entity),
            });
        }
    }

    fn invalidate_instances_visual(world: &mut World, view: &View) {
        if let Some(type_id) = view.component_filter() {
            world.for_each_stable_type(type_id, |world, entity| {
                world.invalidate_visual(entity);
            });
        }
    }

    fn apply_change(
        &mut self,
        world: &mut World,
        change: crate::ecs::world::ComponentChange,
        mut relations: Option<&mut OutputRelations>,
    ) {
        if change.key == ComponentKey::of::<Style>() {
            use crate::ecs::world::ComponentChangeKind;
            let affects_geometry = match change.kind {
                ComponentChangeKind::Visual | ComponentChangeKind::Transform => false,
                ComponentChangeKind::Layout | ComponentChangeKind::Component => true,
                ComponentChangeKind::InheritedStyle(fields) => {
                    ui::style::metrics_changed(fields)
                        || fields & ComponentChangeKind::LOCAL_LAYOUT != 0
                }
            };
            if affects_geometry && !ui::branch::is_hidden_in_tree(world, change.entity) {
                world.bump_revision_group(crate::ecs::world::RevisionGroup::Geometry);
            }
            match change.kind {
                ComponentChangeKind::Component | ComponentChangeKind::InheritedStyle(_) => {
                    self.typography.update(world, change.entity, false);
                }
                _ => {}
            }
        } else if change.key == ComponentKey::of::<ui::Outline>() {
            ui::render_system::output_plan::invalidate_measurements(world);
            if world.is_alive(change.entity) {
                world.invalidate_visual(change.entity);
            }
            return;
        } else if change.key == ComponentKey::of::<ui::OffscreenRender>() {
            ui::render_system::output_plan::invalidate_measurements(world);
            if world.is_alive(change.entity) {
                world.invalidate_visual(change.entity);
                world.invalidate_transform(change.entity);
            }
            return;
        } else if change.key == ComponentKey::of::<ui::widgets::WidgetTransform>()
            || change.key == ComponentKey::of::<ui::widgets::WidgetTransform3D>()
            || change.key == ComponentKey::of::<ui::widgets::TransformOrigin>()
            || change.key == ComponentKey::of::<ui::NodeOpacity>()
        {
            if world.is_alive(change.entity) {
                world.invalidate_transform(change.entity);
            }
        } else if change.key == ComponentKey::of::<ui::Parent>() {
            self.typography.update(world, change.entity, true);
        } else if change.key == ComponentKey::of::<ui::Children>() {
            self.typography.update(world, change.entity, false);
        }
        for view in &self.views {
            if view.component_filter() != Some(change.key) {
                if view.definition.query_scope.get() == QueryScope::Local
                    && view.definition.query_dependencies.contains(change.key)
                    && world.is_alive(change.entity)
                    && view
                        .component_filter_ref()
                        .is_some_and(|kind| world.has_type_ref(change.entity, kind))
                {
                    let invalidation = if Self::is_derived_layout_handle(change.key) {
                        ViewInvalidation::Visual
                    } else {
                        view.invalidation()
                    };
                    match invalidation {
                        ViewInvalidation::Visual => world.invalidate_visual(change.entity),
                        ViewInvalidation::Layout => world.invalidate(change.entity),
                    }
                }
                continue;
            }
            let invalidation = if view.definition.component_layout_invalidation {
                if !ui::branch::is_hidden_in_tree(world, change.entity) {
                    world.bump_revision_group(crate::ecs::world::RevisionGroup::Geometry);
                }
                ViewInvalidation::Layout
            } else {
                Self::invalidation_for_change(view, change)
            };
            if let Some(relations) = relations.as_deref_mut() {
                if world.is_alive(change.entity) && world.has_type(change.entity, change.key) {
                    for (slot, dependency) in view.definition.output_dependencies.iter().enumerate()
                    {
                        relations.bind(
                            world,
                            change.entity,
                            view.registration_id(),
                            slot,
                            dependency,
                            invalidation,
                        );
                    }
                } else {
                    relations.remove(change.entity, view.registration_id());
                }
            }
            if let Some(observe) = view.observation() {
                let registration_id = view.registration_id();
                let slot = self.bindings.iter().position(|binding| {
                    binding.entity == change.entity && binding.registration_id == registration_id
                });
                let slot = slot.or_else(|| {
                    self.bindings.iter().position(|binding| {
                        !binding.active && binding.registration_id == registration_id
                    })
                });
                let slot =
                    slot.or_else(|| self.bindings.iter().position(|binding| !binding.active));
                let index = slot.unwrap_or_else(|| {
                    self.bindings.push(ViewBinding {
                        entity: change.entity,
                        registration_id,
                        active: false,
                        subscriptions: ViewObservationBindings::default(),
                    });
                    self.bindings.len() - 1
                });
                let binding = &mut self.bindings[index];
                binding.subscriptions.reset(
                    invalidation,
                    view.definition.observation_count,
                    view.definition.data,
                );
                binding.entity = change.entity;
                binding.registration_id = registration_id;
                binding.active =
                    world.is_alive(change.entity) && world.has_type(change.entity, change.key);
                if binding.active {
                    observe(world, change.entity, &mut binding.subscriptions);
                    binding.subscriptions.assert_complete();
                }
            }
            if world.is_alive(change.entity) {
                match invalidation {
                    ViewInvalidation::Visual => world.invalidate_visual(change.entity),
                    ViewInvalidation::Layout => world.invalidate(change.entity),
                }
            }
        }
    }

    fn invalidation_for_change(
        view: &View,
        change: crate::ecs::world::ComponentChange,
    ) -> ViewInvalidation {
        if view.component_filter() != Some(ComponentKey::of::<Style>()) {
            return view.invalidation();
        }
        match change.kind {
            crate::ecs::world::ComponentChangeKind::Visual => ViewInvalidation::Visual,
            crate::ecs::world::ComponentChangeKind::Layout => ViewInvalidation::Layout,
            crate::ecs::world::ComponentChangeKind::Transform => ViewInvalidation::Visual,
            crate::ecs::world::ComponentChangeKind::Component => view.invalidation(),
            crate::ecs::world::ComponentChangeKind::InheritedStyle(fields) => {
                if ui::style::metrics_changed(fields)
                    || fields & crate::ecs::world::ComponentChangeKind::LOCAL_LAYOUT != 0
                {
                    ViewInvalidation::Layout
                } else {
                    ViewInvalidation::Visual
                }
            }
        }
    }

    pub(crate) fn has_layout_updates(world: &World) -> bool {
        world
            .resource::<Self>()
            .and_then(|registry| registry.layout_updates.as_deref())
            .is_some_and(|plan| plan.iter().any(|entry| (entry.active)(world)))
    }

    // Updating a list may construct more widgets and extend this plan.
    // Visit a stable snapshot and pick up new participants on the next pass.
    pub(crate) fn update_layout(world: &mut World) -> bool {
        let Some(plan) = world
            .resource::<Self>()
            .and_then(|registry| registry.layout_updates.clone())
        else {
            return false;
        };
        let mut changed = false;
        for entry in plan.iter() {
            changed |= (entry.update)(world);
        }
        changed
    }

    /// Add a View descriptor in registration order and index its optional
    /// paint hook independently by paint priority. Returns its registration
    /// id, which [`Self::remove`] takes.
    pub fn insert(&mut self, mut view: View) -> u64 {
        assert!(
            view.definition.query_dependencies.is_empty() || view.component_filter().is_some(),
            "queried View requires a component filter"
        );
        if view.observation().is_some() {
            assert!(
                view.component_filter().is_some(),
                "observed View requires a component filter"
            );
        }
        view.definition.registration_id = Some(self.next_registration);
        view.definition.component_tracking_ready = false;
        self.next_registration = self
            .next_registration
            .checked_add(1)
            .expect("View registration identity exhausted");
        let index = self.views.len();
        if let Some(update) = view.definition.layout_update {
            let plan = self
                .layout_updates
                .get_or_insert_with(|| Rc::new(Vec::new()));
            Rc::make_mut(plan).push(update);
        }
        let order = view.definition.order;
        let paint_priority = view.priority();
        let paint_phase = view.paint_phase();
        if let Some((apply, depends_on_font_metrics)) = view.definition.leaf_intrinsic.clone() {
            let component = view
                .component_filter()
                .expect("View with leaf_intrinsic requires a component filter");
            self.leaf_intrinsics.push(LeafIntrinsicHook {
                component,
                apply,
                depends_on_font_metrics,
            });
            self.has_font_metric_intrinsics |= depends_on_font_metrics;
        }
        if let Some(apply) = view.definition.layout_style {
            let component = view
                .component_filter()
                .expect("View with layout_style requires a component filter");
            self.layout_style_overrides
                .push(LayoutStyleHook { component, apply });
        }
        if let Some(resolve) = view.definition.cursor {
            let component = view
                .component_filter()
                .expect("View with cursor requires a component filter");
            self.cursor_hooks.push(CursorHook { component, resolve });
        }
        if let Some(resolve) = view.definition.active_cursor {
            self.active_cursor_hooks.push(resolve);
        }
        if view.definition.font_metric_layout {
            let component = view
                .component_filter()
                .expect("View with font_metric_layout requires a component filter");
            self.font_metric_components.push(component);
            self.has_font_metric_intrinsics = true;
        }
        if view.measurement().is_some() || !view.definition.output_dependencies.is_empty() {
            self.has_output_views = true;
        }
        if let Some(hook) = crate::ui::lifecycle::InputAttach::for_view(&view) {
            if hook.has_reconcile() {
                self.has_reconcile_hooks = true;
            }
            self.input_attach_ready.set(false);
            let plan = self
                .input_attach_plan
                .get_or_insert_with(|| Rc::new(Vec::new()));
            let pos = self
                .views
                .iter()
                .filter(|other| {
                    other.definition.order <= view.definition.order && other.has_input_hooks()
                })
                .count();
            Rc::make_mut(plan).insert(pos, hook);
        }
        if let Some(hook) = view.definition.prepared_layout {
            let plan = self
                .prepared_layout_plan
                .get_or_insert_with(|| Rc::new(Vec::new()));
            let plan = Rc::make_mut(plan);
            plan.reserve_exact(1);
            plan.push(ui::prepared_layout::RegisteredLayout {
                registration: view.registration_id(),
                hook,
            });
        }
        self.views.push(view);
        if let Some(priority) = paint_priority {
            let target_order = match paint_phase.unwrap_or(PaintPhase::BeforeChildren) {
                PaintPhase::BeforeChildren => &mut self.paint_order,
                PaintPhase::AfterChildren => &mut self.after_children_paint_order,
            };
            let pos = target_order
                .iter()
                .position(|&index| {
                    self.views[index].priority().is_some_and(|p| {
                        (p, self.views[index].definition.order) > (priority, order)
                    })
                })
                .unwrap_or(target_order.len());
            target_order.insert(pos, index);
            self.paint_revision = self.paint_revision.wrapping_add(1);
        }
        self.views[index].registration_id()
    }

    /// Take out the View registered as `registration`. Only a View without
    /// attachment, input, reconcile, retire, prepared layout or output
    /// dependencies can be removed, as [`super::dynamic_view`] makes. Any
    /// model observation bindings owned by the View are torn down, each
    /// entity it painted is invalidated as its invalidation says, and the
    /// paint measurements are dropped. `None` when no View is registered
    /// as `registration`.
    pub fn remove(world: &mut World, registration: u64) -> Option<View> {
        world
            .with_resource_box::<Self, _>(|registry, world| {
                let index = registry
                    .views
                    .iter()
                    .position(|view| view.definition.registration_id == Some(registration))?;
                let definition = &registry.views[index].definition;
                assert!(
                    definition.auto_attach.is_none()
                        && definition.input.is_none()
                        && definition.reconcile.is_none()
                        && definition.layout_update.is_none()
                        && definition.leaf_intrinsic.is_none()
                        && definition.layout_style.is_none()
                        && definition.cursor.is_none()
                        && definition.active_cursor.is_none()
                        && !definition.font_metric_layout
                        && definition.retire.is_none()
                        && definition.prepared_layout.is_none()
                        && definition.output_dependencies.is_empty(),
                    "only a View without attach, input, reconcile, retire, layout or outputs can be removed"
                );
                let view = registry.views.remove(index);
                if view.measurement().is_some() {
                    registry.has_output_views = registry.views.iter().any(|other| {
                        other.measurement().is_some()
                            || !other.definition.output_dependencies.is_empty()
                    });
                }
                for binding in &mut registry.bindings {
                    if binding.registration_id == registration {
                        binding.active = false;
                        binding.subscriptions.clear();
                    }
                }
                let painted = registry.paint_order.len();
                registry.paint_order.retain(|&at| at != index);
                for at in &mut registry.paint_order {
                    if *at > index {
                        *at -= 1;
                    }
                }
                let after_painted = registry.after_children_paint_order.len();
                registry.after_children_paint_order.retain(|&at| at != index);
                for at in &mut registry.after_children_paint_order {
                    if *at > index {
                        *at -= 1;
                    }
                }
                if registry.paint_order.len() != painted
                    || registry.after_children_paint_order.len() != after_painted
                {
                    registry.paint_revision = registry.paint_revision.wrapping_add(1);
                }
                Self::invalidate_instances(world, &view);
                ui::render_system::output_plan::invalidate_measurements(world);
                Some(view)
            })
            .flatten()
    }

    pub(crate) fn paint_revision(&self) -> u64 {
        self.paint_revision
    }

    /// Iterate all descriptors in registration order, including those without paint.
    pub fn iter(&self) -> impl Iterator<Item = &View> {
        self.views.iter()
    }

    /// Iterate every registered [`View`] whose component filter matches `entity`.
    pub fn views_for_entity<'a>(
        &'a self,
        world: &'a World,
        entity: Entity,
    ) -> impl Iterator<Item = &'a View> + 'a {
        self.views.iter().filter(move |view| {
            view.component_filter()
                .is_some_and(|key| world.has_type(entity, key))
        })
    }

    pub(crate) fn input_attach_plan(&self) -> Option<Rc<Vec<crate::ui::lifecycle::InputAttach>>> {
        self.input_attach_plan.as_ref().map(Rc::clone)
    }

    pub(crate) fn input_attach_fast_settled(&self) -> bool {
        self.input_attach_plan.is_none()
            || (self.input_attach_ready.get() && !self.has_reconcile_hooks)
    }

    pub(crate) fn mark_input_attach_ready(&self) {
        self.input_attach_ready.set(true);
    }

    pub(crate) fn input_attach_version(&self) -> (usize, u64, bool) {
        let plan_ptr = self
            .input_attach_plan
            .as_ref()
            .map_or(0, |plan| Rc::as_ptr(plan) as usize);
        (
            plan_ptr,
            self.next_registration,
            self.input_attach_ready.get(),
        )
    }

    pub(crate) fn prepared_layout_plan(
        &self,
    ) -> Option<Rc<Vec<ui::prepared_layout::RegisteredLayout>>> {
        self.prepared_layout_plan.as_ref().map(Rc::clone)
    }

    pub(crate) fn prepared_layout_count(world: &World) -> usize {
        world
            .resource::<Self>()
            .and_then(|registry| registry.prepared_layout_plan.as_deref())
            .map_or(0, |plan| {
                plan.iter()
                    .filter(|entry| (entry.hook.needed)(world))
                    .count()
            })
    }

    pub(crate) fn input_bindings(
        &self,
    ) -> impl Iterator<
        Item = (
            &Option<TypeId>,
            &crate::input::event::view_input::SharedInputs,
        ),
    > {
        self.input_attach_plan
            .as_deref()
            .map_or(&[][..], |plan| plan.as_slice())
            .iter()
            .filter_map(crate::ui::lifecycle::InputAttach::inputs)
    }

    pub(crate) fn paint_iter(&self) -> impl ExactSizeIterator<Item = &View> {
        self.paint_order.iter().map(|&index| &self.views[index])
    }

    pub(crate) fn paint_at(&self, position: usize) -> Option<&View> {
        self.paint_order
            .get(position)
            .map(|&index| &self.views[index])
    }

    #[inline]
    pub(crate) fn has_after_children_paint(&self) -> bool {
        !self.after_children_paint_order.is_empty()
    }

    pub(crate) fn after_children_paint_iter(&self) -> impl ExactSizeIterator<Item = &View> {
        self.after_children_paint_order
            .iter()
            .map(|&index| &self.views[index])
    }

    pub(crate) fn has_after_children_for(&self, world: &World, entity: Entity) -> bool {
        self.after_children_paint_iter().any(|view| {
            view.component_filter_ref()
                .is_none_or(|ty| world.has_type_ref(entity, ty))
        })
    }

    #[inline]
    pub(crate) fn leaf_intrinsic_iter(&self) -> core::slice::Iter<'_, LeafIntrinsicHook> {
        self.leaf_intrinsics.iter()
    }

    #[inline]
    pub(crate) fn has_leaf_intrinsics(&self) -> bool {
        !self.leaf_intrinsics.is_empty()
    }

    pub(crate) fn has_leaf_intrinsic_for(&self, world: &World, entity: Entity) -> bool {
        self.leaf_intrinsics
            .iter()
            .any(|hook| world.has_type_ref(entity, &hook.component))
    }

    pub(crate) fn has_font_metric_leaf_in(&self, world: &World) -> bool {
        self.has_font_metric_intrinsics
            && (self.leaf_intrinsics.iter().any(|hook| {
                hook.depends_on_font_metrics && world.has_any_by_key_ref(&hook.component)
            }) || self
                .font_metric_components
                .iter()
                .any(|component| world.has_any_by_key_ref(component)))
    }

    pub(crate) fn is_font_metric_entity(&self, world: &World, entity: Entity) -> bool {
        self.has_font_metric_intrinsics
            && (self.leaf_intrinsics.iter().any(|hook| {
                hook.depends_on_font_metrics && world.has_type_ref(entity, &hook.component)
            }) || self
                .font_metric_components
                .iter()
                .any(|component| world.has_type_ref(entity, component)))
    }

    #[inline]
    pub(crate) fn active_layout_style_hooks(&self, world: &World) -> &[LayoutStyleHook] {
        if !self.layout_style_overrides.is_empty()
            && self
                .layout_style_overrides
                .iter()
                .any(|hook| world.has_any_by_key_ref(&hook.component))
        {
            self.layout_style_overrides.as_slice()
        } else {
            &[]
        }
    }

    #[inline]
    pub(crate) fn cursor_hooks(&self) -> &[CursorHook] {
        self.cursor_hooks.as_slice()
    }

    #[inline]
    pub(crate) fn active_cursor_hooks(&self) -> &[ActiveCursorFn] {
        self.active_cursor_hooks.as_slice()
    }

    /// Returns `true` if `entity` owns the primary component of any registered
    /// View that installs interactive input handlers.
    #[cfg(feature = "std")]
    pub(crate) fn entity_has_input_hook(&self, world: &World, entity: Entity) -> bool {
        self.views.iter().any(|view| {
            view.inputs().is_some()
                && view
                    .component_filter()
                    .is_some_and(|key| world.has_type_ref(entity, &key))
        })
    }

    pub fn len(&self) -> usize {
        self.views.len()
    }

    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }
}

impl IntoIterator for ViewRegistry {
    type Item = View;
    type IntoIter = alloc::vec::IntoIter<View>;

    fn into_iter(self) -> Self::IntoIter {
        self.views.into_iter()
    }
}
