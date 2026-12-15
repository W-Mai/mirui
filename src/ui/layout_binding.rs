use alloc::borrow::Cow;
use alloc::boxed::Box;

use crate::ecs::{Entity, World};
use crate::types::Fixed;

use super::{ComputedRect, IdMap, Parent};

pub const LAYOUT_DEPENDENCY_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutAxis {
    Width,
    Height,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutSource {
    Entity(Entity),
    Named(Cow<'static, str>),
    NearestContainer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutDependency {
    source: LayoutSource,
    axis: LayoutAxis,
}

impl LayoutDependency {
    pub const fn new(source: LayoutSource, axis: LayoutAxis) -> Self {
        Self { source, axis }
    }

    pub const fn entity(entity: Entity, axis: LayoutAxis) -> Self {
        Self::new(LayoutSource::Entity(entity), axis)
    }

    pub const fn container(axis: LayoutAxis) -> Self {
        Self::new(LayoutSource::NearestContainer, axis)
    }

    pub const fn named(name: &'static str, axis: LayoutAxis) -> Self {
        Self::new(LayoutSource::Named(Cow::Borrowed(name)), axis)
    }

    pub fn named_dynamic(name: impl Into<Cow<'static, str>>, axis: LayoutAxis) -> Self {
        Self::new(LayoutSource::Named(name.into()), axis)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutValues {
    values: [Fixed; LAYOUT_DEPENDENCY_CAPACITY],
    len: u8,
}

impl LayoutValues {
    const EMPTY: Self = Self {
        values: [Fixed::ZERO; LAYOUT_DEPENDENCY_CAPACITY],
        len: 0,
    };

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, index: usize) -> Fixed {
        assert!(index < self.len(), "layout value index out of bounds");
        self.values[index]
    }
}

type LayoutApplyFn = fn(&mut World, Entity, &LayoutValues) -> bool;
type DynamicLayoutApplyFn = Box<dyn FnMut(&mut World, Entity, &LayoutValues) -> bool>;

struct DynamicBinding {
    dependencies: Box<[LayoutDependency]>,
    apply: DynamicLayoutApplyFn,
}

enum BindingKind {
    Static {
        dependencies: &'static [LayoutDependency],
        apply: LayoutApplyFn,
    },
    Dynamic(Box<DynamicBinding>),
    Running,
}

const INVALID_ENTITY: Entity = Entity {
    id: u32::MAX,
    generation: u32::MAX,
};

pub struct LayoutBinding {
    kind: BindingKind,
    resolved: [Entity; LAYOUT_DEPENDENCY_CAPACITY],
    values: LayoutValues,
    initialized: bool,
}

impl crate::ecs::Component for LayoutBinding {}

impl LayoutBinding {
    pub fn new(dependencies: &'static [LayoutDependency], apply: LayoutApplyFn) -> Self {
        assert!(
            !dependencies.is_empty(),
            "layout binding requires at least one dependency"
        );
        assert!(
            dependencies.len() <= LAYOUT_DEPENDENCY_CAPACITY,
            "layout binding supports at most {LAYOUT_DEPENDENCY_CAPACITY} dependencies"
        );
        Self {
            kind: BindingKind::Static {
                dependencies,
                apply,
            },
            resolved: [INVALID_ENTITY; LAYOUT_DEPENDENCY_CAPACITY],
            values: LayoutValues {
                len: dependencies.len() as u8,
                ..LayoutValues::EMPTY
            },
            initialized: false,
        }
    }

    pub fn dynamic(
        dependencies: impl Into<Box<[LayoutDependency]>>,
        apply: impl FnMut(&mut World, Entity, &LayoutValues) -> bool + 'static,
    ) -> Self {
        let dependencies = dependencies.into();
        assert!(
            !dependencies.is_empty(),
            "layout binding requires at least one dependency"
        );
        assert!(
            dependencies.len() <= LAYOUT_DEPENDENCY_CAPACITY,
            "layout binding supports at most {LAYOUT_DEPENDENCY_CAPACITY} dependencies"
        );
        let len = dependencies.len() as u8;
        Self {
            kind: BindingKind::Dynamic(Box::new(DynamicBinding {
                dependencies,
                apply: Box::new(apply),
            })),
            resolved: [INVALID_ENTITY; LAYOUT_DEPENDENCY_CAPACITY],
            values: LayoutValues {
                len,
                ..LayoutValues::EMPTY
            },
            initialized: false,
        }
    }

    fn dependencies(&self) -> &[LayoutDependency] {
        match &self.kind {
            BindingKind::Static { dependencies, .. } => dependencies,
            BindingKind::Dynamic(dynamic) => &dynamic.dependencies,
            BindingKind::Running => &[],
        }
    }

    fn dependency_count(&self) -> usize {
        self.values.len()
    }
}

#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutContainer;

impl crate::ecs::Component for LayoutContainer {}

fn nearest_container(world: &World, entity: Entity) -> Option<Entity> {
    let mut current = world.get::<Parent>(entity).map(|parent| parent.0);
    while let Some(candidate) = current {
        if world.has::<LayoutContainer>(candidate) {
            return Some(candidate);
        }
        current = world.get::<Parent>(candidate).map(|parent| parent.0);
    }
    None
}

fn resolve_cached_source(
    world: &World,
    owner: Entity,
    source: &LayoutSource,
    cached: Entity,
) -> Option<Entity> {
    match source {
        LayoutSource::Entity(entity) => (*entity == cached && world.is_alive(cached))
            .then_some(cached)
            .or_else(|| world.is_alive(*entity).then_some(*entity)),
        LayoutSource::Named(name) => {
            let current = world.resource::<IdMap>()?.get(name.as_ref())?;
            world.is_alive(current).then_some(current)
        }
        LayoutSource::NearestContainer => nearest_container(world, owner),
    }
}

enum PendingApply {
    Static(LayoutApplyFn),
    Dynamic(Box<DynamicBinding>),
}

pub(crate) fn apply_layout_bindings(world: &mut World, invoke: bool) -> bool {
    let mut any_changed = false;
    world.for_each_stable::<LayoutBinding>(|world, owner| {
        let (resolved, next, ready) = {
            let binding = world
                .get::<LayoutBinding>(owner)
                .expect("stable layout binding disappeared");
            let dependencies = binding.dependencies();
            let count = binding.dependency_count();
            let mut resolved = binding.resolved;
            let mut next = LayoutValues {
                len: count as u8,
                ..LayoutValues::EMPTY
            };
            let mut ready = !dependencies.is_empty();
            for (index, dependency) in dependencies.iter().enumerate() {
                let Some(entity) =
                    resolve_cached_source(world, owner, &dependency.source, resolved[index])
                else {
                    ready = false;
                    break;
                };
                resolved[index] = entity;
                let Some(rect) = world.get::<ComputedRect>(entity).map(|computed| computed.0)
                else {
                    ready = false;
                    break;
                };
                next.values[index] = match dependency.axis {
                    LayoutAxis::Width => rect.w,
                    LayoutAxis::Height => rect.h,
                };
            }
            (resolved, next, ready)
        };
        if !ready {
            return;
        }

        let apply = {
            let binding = world
                .get_mut::<LayoutBinding>(owner)
                .expect("stable layout binding disappeared");
            binding.resolved = resolved;
            if binding.initialized && binding.values == next {
                None
            } else if !invoke {
                any_changed = true;
                None
            } else {
                binding.values = next;
                binding.initialized = true;
                match &binding.kind {
                    BindingKind::Static { apply, .. } => Some(PendingApply::Static(*apply)),
                    BindingKind::Dynamic(_) => {
                        let BindingKind::Dynamic(dynamic) =
                            core::mem::replace(&mut binding.kind, BindingKind::Running)
                        else {
                            unreachable!();
                        };
                        Some(PendingApply::Dynamic(dynamic))
                    }
                    BindingKind::Running => None,
                }
            }
        };

        match apply {
            Some(PendingApply::Static(apply)) => {
                any_changed |= apply(world, owner, &next);
            }
            Some(PendingApply::Dynamic(mut dynamic)) => {
                any_changed |= (dynamic.apply)(world, owner, &next);
                if let Some(binding) = world.get_mut::<LayoutBinding>(owner)
                    && matches!(binding.kind, BindingKind::Running)
                {
                    binding.kind = BindingKind::Dynamic(dynamic);
                }
            }
            None => {}
        }
    });
    any_changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Dimension, Rect, Viewport};
    use crate::ui::layout::LayoutStyle;
    use crate::ui::{Children, Style, Widget};

    #[derive(Default)]
    struct Probe {
        calls: usize,
        last: Fixed,
    }

    fn widget(world: &mut World, width: i32, height: i32) -> Entity {
        let entity = world.spawn_empty();
        world.insert(entity, Widget::default());
        world.insert(
            entity,
            Style {
                layout: LayoutStyle {
                    width: Dimension::px(width),
                    height: Dimension::px(height),
                    ..LayoutStyle::default()
                },
                ..Style::default()
            },
        );
        entity
    }

    fn record_width(world: &mut World, _: Entity, values: &LayoutValues) -> bool {
        let probe = world.resource_mut::<Probe>().unwrap();
        probe.calls += 1;
        probe.last = values.get(0);
        false
    }

    #[test]
    fn unchanged_layout_does_not_invoke_binding_again() {
        let mut world = World::new();
        world.insert_resource(Probe::default());
        let root = widget(&mut world, 320, 240);
        let target = widget(&mut world, 40, 20);
        world.insert(root, LayoutContainer);
        world.insert(root, Children(vec![target]));
        world.insert(target, Parent(root));
        world.insert(
            target,
            LayoutBinding::new(
                const { &[LayoutDependency::container(LayoutAxis::Width)] },
                record_width,
            ),
        );
        let viewport = Viewport::new(320, 240, Fixed::ONE);

        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(world.resource::<Probe>().unwrap().calls, 1);
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(320)
        );

        world.get_mut::<Style>(root).unwrap().layout.width = Dimension::px(280);
        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(world.resource::<Probe>().unwrap().calls, 2);
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(280)
        );
    }

    fn size_child(world: &mut World, target: Entity, values: &LayoutValues) -> bool {
        let width = Dimension::Px(values.get(0) / Fixed::from_int(2));
        crate::ui::property::apply_to_world::<crate::ui::property::prop::Width>(
            world, target, width,
        )
        .changed()
    }

    #[test]
    fn binding_changes_converge_in_the_same_update() {
        let mut world = World::new();
        let root = widget(&mut world, 300, 200);
        let target = widget(&mut world, 20, 20);
        world.insert(root, LayoutContainer);
        world.insert(root, Children(vec![target]));
        world.insert(target, Parent(root));
        world.insert(
            target,
            LayoutBinding::new(
                const { &[LayoutDependency::container(LayoutAxis::Width)] },
                size_child,
            ),
        );

        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(300, 200, Fixed::ONE),
        )
        .unwrap();
        assert_eq!(
            world.get::<ComputedRect>(target).unwrap().0.w,
            Fixed::from_int(150)
        );
    }

    #[test]
    fn dirty_layout_reconciles_bindings_before_rendering() {
        let mut world = World::new();
        let root = widget(&mut world, 300, 200);
        let target = widget(&mut world, 20, 20);
        world.insert(root, LayoutContainer);
        world.insert(root, Children(vec![target]));
        world.insert(target, Parent(root));
        world.insert(
            target,
            LayoutBinding::new(
                const { &[LayoutDependency::container(LayoutAxis::Width)] },
                size_child,
            ),
        );
        world.insert(root, crate::ui::dirty::Dirty);
        world.insert(target, crate::ui::dirty::Dirty);

        let viewport = Viewport::new(300, 200, Fixed::ONE);
        let mut plan = crate::ui::dirty::DirtyRegions::default();
        crate::ui::render_system::try_collect_dirty_regions_into(
            &mut world, root, &viewport, &mut plan,
        )
        .unwrap();

        assert_eq!(
            world.get::<ComputedRect>(target).unwrap().0.w,
            Fixed::from_int(150)
        );
        assert!(!plan.is_empty());
    }

    fn oscillate(world: &mut World, target: Entity, _: &LayoutValues) -> bool {
        let probe = world.resource_mut::<Probe>().unwrap();
        probe.calls += 1;
        let next = if probe.calls % 2 == 0 { 100 } else { 200 };
        world.get_mut::<Style>(target).unwrap().layout.width = Dimension::px(next);
        true
    }

    #[test]
    fn cyclic_binding_stops_with_a_completed_snapshot() {
        let mut world = World::new();
        world.insert_resource(Probe::default());
        let root = widget(&mut world, 100, 100);
        let mut ids = IdMap::new();
        ids.insert("root", root);
        world.insert_resource(ids);
        world.insert(
            root,
            LayoutBinding::new(
                const { &[LayoutDependency::named("root", LayoutAxis::Width)] },
                oscillate,
            ),
        );

        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(300, 200, Fixed::ONE),
        )
        .unwrap();
        assert_eq!(world.resource::<Probe>().unwrap().calls, 2);
        assert_eq!(
            world.get::<ComputedRect>(root).unwrap().0.w,
            Fixed::from_int(100)
        );
    }

    #[test]
    fn dependency_chain_longer_than_three_passes_converges() {
        let mut world = World::new();
        let root = widget(&mut world, 320, 200);
        let first = widget(&mut world, 20, 20);
        let second = widget(&mut world, 20, 20);
        let third = widget(&mut world, 20, 20);
        let fourth = widget(&mut world, 20, 20);
        world.insert(root, Children(vec![first, second, third, fourth]));
        for child in [first, second, third, fourth] {
            world.insert(child, Parent(root));
        }
        let mut ids = IdMap::new();
        for (name, node) in [
            ("root", root),
            ("first", first),
            ("second", second),
            ("third", third),
        ] {
            ids.insert(name, node);
        }
        world.insert_resource(ids);
        for (target, dependencies) in [
            (
                first,
                const { &[LayoutDependency::named("root", LayoutAxis::Width)] },
            ),
            (
                second,
                const { &[LayoutDependency::named("first", LayoutAxis::Width)] },
            ),
            (
                third,
                const { &[LayoutDependency::named("second", LayoutAxis::Width)] },
            ),
            (
                fourth,
                const { &[LayoutDependency::named("third", LayoutAxis::Width)] },
            ),
        ] {
            world.insert(target, LayoutBinding::new(dependencies, size_child));
        }

        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(320, 200, Fixed::ONE),
        )
        .unwrap();
        assert_eq!(
            world.get::<ComputedRect>(fourth).unwrap().0.w,
            Fixed::from_int(20)
        );
    }

    #[test]
    fn named_and_nearest_container_sources_resolve_once_available() {
        const DEPENDENCIES: &[LayoutDependency] = &[
            LayoutDependency::container(LayoutAxis::Width),
            LayoutDependency::named("stage", LayoutAxis::Height),
        ];
        let mut world = World::new();
        world.insert_resource(Probe::default());
        world.insert_resource(IdMap::new());
        let root = widget(&mut world, 320, 240);
        let container = widget(&mut world, 180, 120);
        let target = widget(&mut world, 40, 20);
        world.insert(root, Children(vec![container]));
        world.insert(container, Parent(root));
        world.insert(container, Children(vec![target]));
        world.insert(container, LayoutContainer);
        world.insert(target, Parent(container));
        world
            .resource_mut::<IdMap>()
            .unwrap()
            .insert("stage", container);
        world.insert(
            target,
            LayoutBinding::new(DEPENDENCIES, |world, _, values| {
                let probe = world.resource_mut::<Probe>().unwrap();
                probe.calls += 1;
                probe.last = values.get(0) + values.get(1);
                false
            }),
        );

        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(320, 240, Fixed::ONE),
        )
        .unwrap();
        let probe = world.resource::<Probe>().unwrap();
        assert_eq!(probe.calls, 1);
        assert_eq!(probe.last, Fixed::from_int(300));
        assert_eq!(
            world.get::<ComputedRect>(target).unwrap().0,
            Rect::new(0, 0, 40, 20)
        );
    }

    #[test]
    fn named_source_follows_an_explicit_id_rebind() {
        const DEPENDENCIES: &[LayoutDependency] =
            &[LayoutDependency::named("stage", LayoutAxis::Width)];
        let mut world = World::new();
        world.insert_resource(Probe::default());
        world.insert_resource(IdMap::new());
        let root = widget(&mut world, 320, 240);
        let first = widget(&mut world, 120, 20);
        let second = widget(&mut world, 220, 20);
        let target = widget(&mut world, 40, 20);
        world.insert(root, Children(vec![first, second, target]));
        for child in [first, second, target] {
            world.insert(child, Parent(root));
        }
        world
            .resource_mut::<IdMap>()
            .unwrap()
            .insert("stage", first);
        world.insert(
            target,
            LayoutBinding::new(DEPENDENCIES, |world, _, values| {
                world.resource_mut::<Probe>().unwrap().last = values.get(0);
                false
            }),
        );
        let viewport = Viewport::new(320, 240, Fixed::ONE);

        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(120)
        );

        world.resource_mut::<IdMap>().unwrap().remove("stage");
        world
            .resource_mut::<IdMap>()
            .unwrap()
            .insert("stage", second);
        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(220)
        );
    }

    #[test]
    fn nearest_container_source_follows_reparenting() {
        const DEPENDENCIES: &[LayoutDependency] = &[LayoutDependency::container(LayoutAxis::Width)];
        let mut world = World::new();
        world.insert_resource(Probe::default());
        let root = widget(&mut world, 320, 240);
        let first = widget(&mut world, 120, 100);
        let second = widget(&mut world, 220, 100);
        let target = widget(&mut world, 40, 20);
        world.insert(root, Children(vec![first, second]));
        world.insert(first, Parent(root));
        world.insert(second, Parent(root));
        world.insert(first, Children(vec![target]));
        world.insert(second, Children(Vec::new()));
        world.insert(first, LayoutContainer);
        world.insert(second, LayoutContainer);
        world.insert(target, Parent(first));
        world.insert(
            target,
            LayoutBinding::new(DEPENDENCIES, |world, _, values| {
                world.resource_mut::<Probe>().unwrap().last = values.get(0);
                false
            }),
        );
        let viewport = Viewport::new(320, 240, Fixed::ONE);

        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(120)
        );

        world.get_mut::<Children>(first).unwrap().0.clear();
        world.get_mut::<Children>(second).unwrap().0.push(target);
        world.insert(target, Parent(second));
        crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
        assert_eq!(
            world.resource::<Probe>().unwrap().last,
            Fixed::from_int(220)
        );
    }

    #[test]
    fn static_binding_keeps_the_common_component_compact() {
        assert!(core::mem::size_of::<LayoutBinding>() <= 96);
    }

    #[test]
    fn dynamic_binding_supports_captured_closure_and_owned_named_id_without_hot_allocs() {
        let mut world = World::new();
        let root = widget(&mut world, 240, 120);
        let child = widget(&mut world, 20, 20);
        world.insert(root, Children(alloc::vec![child]));
        world.insert(child, Parent(root));

        let mut ids = IdMap::new();
        let stage_id = alloc::string::String::from("dynamic_stage");
        ids.insert(stage_id.clone(), root);
        world.insert_resource(ids);

        let calls = alloc::rc::Rc::new(core::cell::Cell::new(0usize));
        let calls_ref = alloc::rc::Rc::clone(&calls);
        let threshold = Fixed::from_int(200);
        world.insert(
            child,
            LayoutBinding::dynamic(
                alloc::vec![LayoutDependency::named_dynamic(stage_id, LayoutAxis::Width)],
                move |world, entity, values| {
                    calls_ref.set(calls_ref.get() + 1);
                    let target_w = if values.get(0) < threshold {
                        Dimension::px(40)
                    } else {
                        Dimension::px(90)
                    };
                    if let Some(style) = world.get_mut::<Style>(entity)
                        && style.layout.width != target_w
                    {
                        style.layout.width = target_w;
                        return true;
                    }
                    false
                },
            ),
        );

        let wide = Viewport::new(240, 120, Fixed::ONE);
        crate::ui::render_system::try_update_layout(&mut world, root, &wide).unwrap();
        assert_eq!(
            world.get::<Style>(child).unwrap().layout.width,
            Dimension::px(90)
        );
        assert_eq!(calls.get(), 1);

        // Shrink root and verify dynamic closure runs with zero heap allocations.
        world.get_mut::<Style>(root).unwrap().layout.width = Dimension::px(150);
        let narrow = Viewport::new(150, 120, Fixed::ONE);
        let allocs = crate::test_support::tracked_allocations(|| {
            crate::ui::render_system::try_update_layout(&mut world, root, &narrow).unwrap();
        });
        assert_eq!(allocs, 0);
        assert_eq!(
            world.get::<Style>(child).unwrap().layout.width,
            Dimension::px(40)
        );
        assert_eq!(calls.get(), 2);
    }
}
