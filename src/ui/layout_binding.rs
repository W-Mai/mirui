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
    Closure {
        dependencies: &'static [LayoutDependency],
        apply: DynamicLayoutApplyFn,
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

    pub fn from_closure(
        dependencies: &'static [LayoutDependency],
        apply: impl FnMut(&mut World, Entity, &LayoutValues) -> bool + 'static,
    ) -> Self {
        assert!(
            !dependencies.is_empty(),
            "layout binding requires at least one dependency"
        );
        assert!(
            dependencies.len() <= LAYOUT_DEPENDENCY_CAPACITY,
            "layout binding supports at most {LAYOUT_DEPENDENCY_CAPACITY} dependencies"
        );
        Self {
            kind: BindingKind::Closure {
                dependencies,
                apply: Box::new(apply),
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
            BindingKind::Static { dependencies, .. }
            | BindingKind::Closure { dependencies, .. } => dependencies,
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
    Closure {
        dependencies: &'static [LayoutDependency],
        apply: DynamicLayoutApplyFn,
    },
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
                    BindingKind::Closure { .. } => {
                        let BindingKind::Closure {
                            dependencies,
                            apply,
                        } = core::mem::replace(&mut binding.kind, BindingKind::Running)
                        else {
                            unreachable!();
                        };
                        Some(PendingApply::Closure {
                            dependencies,
                            apply,
                        })
                    }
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
            Some(PendingApply::Closure {
                dependencies,
                mut apply,
            }) => {
                any_changed |= apply(world, owner, &next);
                if let Some(binding) = world.get_mut::<LayoutBinding>(owner)
                    && matches!(binding.kind, BindingKind::Running)
                {
                    binding.kind = BindingKind::Closure {
                        dependencies,
                        apply,
                    };
                }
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
#[path = "../../tests/unit/ui/layout_binding.rs"]
mod tests;
