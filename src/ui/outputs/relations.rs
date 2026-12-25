use alloc::vec::Vec;
use core::any::TypeId;
use core::cell::Cell;

use crate::ecs::{Entity, World};
use crate::ui::dirty::{Dirty, VisualDirty};
use crate::ui::view::ViewInvalidation;

use super::{OutputDependency, OutputDescriptor};

mod dirty_index;
use dirty_index::SourceDirtyIndex;

#[derive(Default)]
pub(crate) struct OutputRelations {
    active_registry: Option<u64>,
    next_registry: u64,
    structure_revision: u64,
    bindings: Vec<Binding>,
    demands: Vec<Demand>,
    descriptors: Vec<&'static OutputDescriptor>,
    dirty_index: SourceDirtyIndex,
}

struct Binding {
    consumer: Entity,
    registration: u64,
    slot: usize,
    source: Option<Entity>,
    dependency: &'static OutputDependency,
    invalidation: ViewInvalidation,
    active: bool,
    visible: bool,
    // Propagated or painted source version; pending paint remains on the consumer.
    version: Cell<Option<u64>>,
}

struct Demand {
    source: Entity,
    kind: TypeId,
    descriptor: &'static OutputDescriptor,
    current: usize,
    history: usize,
    requested: bool,
    propagated: bool,
}

impl Binding {
    fn update(
        &mut self,
        world: &mut World,
        visible: bool,
        version: Option<u64>,
        dirty: bool,
    ) -> bool {
        let changed = self.visible != visible || self.version.get() != version || dirty;
        self.visible = visible;
        if !changed {
            return false;
        }
        let propagated = self.invalidate(world);
        self.version.set(version);
        propagated
    }

    fn invalidate(&self, world: &mut World) -> bool {
        match self.invalidation {
            ViewInvalidation::Visual
                if !world
                    .get::<VisualDirty>(self.consumer)
                    .is_some_and(|dirty| dirty.content_pending() == VisualDirty::New) =>
            {
                world.invalidate_visual(self.consumer);
            }
            ViewInvalidation::Layout if !world.has::<Dirty>(self.consumer) => {
                world.invalidate(self.consumer);
            }
            _ => return false,
        }
        true
    }
}

impl OutputRelations {
    pub(crate) fn has_current_bindings(&self) -> bool {
        self.bindings
            .iter()
            .any(|binding| binding.active && !binding.dependency.retain_previous)
    }

    pub(crate) fn structure_revision(&self) -> u64 {
        self.structure_revision
    }

    fn changed_structure(&mut self) {
        self.structure_revision = self
            .structure_revision
            .checked_add(1)
            .expect("output relationship revision exhausted");
    }

    pub(crate) fn activate(&mut self, world: &mut World, registry: &mut Option<u64>) -> bool {
        if registry.is_some() && *registry == self.active_registry {
            return false;
        }
        self.clear(world);
        let identity = self.next_registry;
        self.next_registry = identity
            .checked_add(1)
            .expect("output registration identity exhausted");
        self.active_registry = Some(identity);
        *registry = Some(identity);
        true
    }

    pub(crate) fn clear(&mut self, world: &mut World) {
        self.trim_memory();
        let changed = self.bindings.iter().any(|binding| binding.active);
        for binding in &mut self.bindings {
            if binding.active {
                if binding.dependency.retain_previous {
                    (binding.dependency.descriptor.reset)(world, binding.consumer);
                }
                if world.is_alive(binding.consumer) {
                    binding.invalidate(world);
                }
            }
            binding.active = false;
        }
        self.active_registry = None;
        if changed {
            self.changed_structure();
        }
    }

    pub(crate) fn register(&mut self, descriptor: &'static OutputDescriptor) {
        let kind = (descriptor.kind)();
        if !self
            .descriptors
            .iter()
            .any(|existing| (existing.kind)() == kind)
        {
            self.descriptors.push(descriptor);
        }
    }

    pub(crate) fn bind(
        &mut self,
        world: &World,
        consumer: Entity,
        registration: u64,
        slot: usize,
        dependency: &'static OutputDependency,
        invalidation: ViewInvalidation,
    ) {
        let source = (dependency.source)(world, consumer);
        let existing = self.bindings.iter().position(|binding| {
            binding.active
                && binding.consumer == consumer
                && binding.registration == registration
                && binding.slot == slot
        });
        if let Some(index) = existing {
            if self.bindings[index].source != source {
                self.reset_history(world, consumer);
                let binding = &mut self.bindings[index];
                binding.source = source;
                binding.visible = false;
                binding.version.set(None);
                self.changed_structure();
            }
            return;
        }
        let binding = Binding {
            consumer,
            registration,
            slot,
            source,
            dependency,
            invalidation,
            active: true,
            visible: false,
            version: Cell::new(None),
        };
        if let Some(inactive) = self.bindings.iter_mut().find(|binding| !binding.active) {
            *inactive = binding;
        } else {
            self.bindings.push(binding);
        }
        self.changed_structure();
    }

    pub(crate) fn remove(&mut self, consumer: Entity, registration: u64) {
        let mut changed = false;
        for binding in &mut self.bindings {
            if binding.active
                && binding.consumer == consumer
                && binding.registration == registration
            {
                binding.active = false;
                changed = true;
            }
        }
        if changed {
            self.changed_structure();
        }
    }

    pub(crate) fn visit_current_dependencies(
        &self,
        mut visit: impl FnMut(Entity, Entity, &'static OutputDescriptor),
    ) {
        for binding in &self.bindings {
            if !binding.active || !binding.visible || binding.dependency.retain_previous {
                continue;
            }
            if let Some(source) = binding.source {
                visit(binding.consumer, source, &binding.dependency.descriptor);
            }
        }
    }

    pub(crate) fn acknowledge_world(world: &World, consumers: &[Entity]) {
        if let Some(relations) = world.resource::<Self>() {
            relations.acknowledge(world, consumers);
        }
    }

    pub(crate) fn acknowledge(&self, world: &World, consumers: &[Entity]) {
        if consumers.is_empty() {
            return;
        }
        for binding in &self.bindings {
            if !binding.active
                || binding.dependency.retain_previous
                || !consumers.contains(&binding.consumer)
                || !world.is_alive(binding.consumer)
            {
                continue;
            }
            let version = binding
                .source
                .filter(|&source| world.is_alive(source))
                .filter(|&source| !crate::ui::branch::is_hidden_in_tree(world, source))
                .and_then(|source| (binding.dependency.descriptor.version)(world, source));
            binding.version.set(version);
        }
    }

    fn reset_history(&self, world: &World, consumer: Entity) {
        for binding in &self.bindings {
            if binding.active && binding.consumer == consumer && binding.dependency.retain_previous
            {
                (binding.dependency.descriptor.reset)(world, consumer);
            }
        }
    }

    pub(crate) fn reconcile(&mut self, world: &mut World) {
        self.reconcile_demands(world);
        self.propagate_invalidations(world);
    }

    pub(crate) fn propagate_publications(&mut self, world: &mut World) {
        if self.bindings.is_empty() {
            return;
        }
        self.propagate_sources(world, false);
    }

    fn reconcile_demands(&mut self, world: &mut World) {
        let mut changed = false;
        // Apply final aggregate counts before any producer releases storage.
        for demand in &mut self.demands {
            demand.current = 0;
            demand.history = 0;
        }
        for binding in &mut self.bindings {
            if binding.active && !world.is_alive(binding.consumer) {
                binding.active = false;
                changed = true;
            }
            if !binding.active {
                continue;
            }
            let Some(source) = binding.source.filter(|&source| world.is_alive(source)) else {
                continue;
            };
            let descriptor = &binding.dependency.descriptor;
            let kind = (descriptor.kind)();
            let index = self
                .demands
                .iter()
                .position(|demand| demand.source == source && demand.kind == kind)
                .unwrap_or_else(|| {
                    self.demands.push(Demand {
                        source,
                        kind,
                        descriptor,
                        current: 0,
                        history: 0,
                        requested: false,
                        propagated: false,
                    });
                    self.demands.len() - 1
                });
            let demand = &mut self.demands[index];
            if binding.dependency.retain_previous {
                demand.history += 1;
            } else {
                demand.current += 1;
            }
        }
        for demand in &mut self.demands {
            (demand.descriptor.set_demand)(world, demand.source, demand.current, demand.history);
            let requested = demand.current != 0 || demand.history != 0;
            changed |= requested != demand.requested;
            if requested != demand.requested && world.is_alive(demand.source) {
                world.invalidate_visual(demand.source);
            }
            demand.requested = requested;
        }
        self.demands
            .retain(|demand| demand.current != 0 || demand.history != 0);
        for descriptor in &self.descriptors {
            (descriptor.reconcile)(world);
        }
        self.prepare_dirty_sources(world);
        if changed {
            self.changed_structure();
        }
    }

    fn prepare_dirty_sources(&mut self, world: &mut World) {
        self.dirty_index.begin(
            world,
            self.demands
                .iter()
                .filter_map(|demand| (demand.current != 0).then_some(demand.source)),
        );
    }

    fn propagate_invalidations(&mut self, world: &mut World) {
        if self.bindings.is_empty() {
            return;
        }
        for demand in &mut self.demands {
            demand.propagated = false;
        }
        // Marker propagation is bounded by the number of current relationships.
        // History retention never introduces a current dependency edge.
        for _ in 0..=self.bindings.len() {
            if !self.propagate_sources(world, true) {
                break;
            }
        }
    }

    fn propagate_sources(&mut self, world: &mut World, check_dirty: bool) -> bool {
        let mut propagated = false;
        let mut changed = false;
        let mut summary_ready = !check_dirty;
        for demand in &mut self.demands {
            if demand.current == 0
                || !world.is_alive(demand.source)
                || (check_dirty && demand.propagated)
            {
                continue;
            }
            if !summary_ready {
                // Only prepare a summary when a live source will read it. Each
                // pass still sees the preceding pass's writes, including chains.
                self.dirty_index.refresh(world);
                summary_ready = true;
            }
            let visible = !crate::ui::branch::is_hidden_in_tree(world, demand.source);
            let dirty = check_dirty && visible && self.dirty_index.get(world, demand.source);
            if dirty {
                (demand.descriptor.invalidate)(world, demand.source);
                demand.propagated = true;
            }
            let version = visible
                .then(|| (demand.descriptor.version)(world, demand.source))
                .flatten();
            for binding in &mut self.bindings {
                if !binding.active
                    || binding.dependency.retain_previous
                    || binding.source != Some(demand.source)
                    || (binding.dependency.descriptor.kind)() != demand.kind
                    || !world.is_alive(binding.consumer)
                {
                    continue;
                }
                changed |= binding.visible != visible;
                propagated |= binding.update(world, visible, version, dirty);
            }
        }
        for binding in &mut self.bindings {
            if binding.active
                && !binding.dependency.retain_previous
                && world.is_alive(binding.consumer)
                && binding.source.is_none_or(|source| !world.is_alive(source))
            {
                changed |= binding.visible;
                propagated |= binding.update(world, false, None, false);
            }
        }
        if changed {
            self.changed_structure();
        }
        propagated
    }

    pub(crate) fn trim_memory(&mut self) {
        self.dirty_index = SourceDirtyIndex::default();
    }
}

fn source_is_dirty(world: &World, source: Entity) -> bool {
    fn contains<T: 'static>(world: &World, source: Entity) -> bool {
        world.storage::<T>().is_some_and(|storage| {
            storage.entities().iter().copied().any(|entity| {
                crate::ui::branch::is_in_subtree(world, source, entity)
                    && !crate::ui::branch::is_hidden_in_tree(world, entity)
            })
        })
    }
    contains::<Dirty>(world, source)
        || world.storage::<VisualDirty>().is_some_and(|storage| {
            storage.iter().any(|(entity, state)| {
                (if entity == source {
                    state.content_pending()
                } else {
                    state.parent_pending()
                }) == VisualDirty::New
                    && crate::ui::branch::is_in_subtree(world, source, entity)
                    && !crate::ui::branch::is_hidden_in_tree(world, entity)
            })
        })
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/outputs/relations.rs"]
mod tests;
