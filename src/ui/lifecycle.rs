use crate::ecs::{Entity, World};
use crate::input::event::{view_attach, view_input};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

#[derive(Clone, Copy)]
struct AttachedInstance {
    entity: Entity,
    generation: u64,
    ready: bool,
}

#[crate::component]
struct AttachTarget;

#[derive(Default)]
struct ActiveAttachments(Rc<RefCell<Vec<Entity>>>);

struct AttachmentGuard {
    active: Rc<RefCell<Vec<Entity>>>,
    entity: Entity,
}

impl AttachmentGuard {
    fn enter(world: &mut World, entity: Entity) -> Option<Self> {
        if world.resource::<ActiveAttachments>().is_none() {
            world.insert_resource(ActiveAttachments::default());
        }
        let active = world.resource::<ActiveAttachments>().unwrap().0.clone();
        if active.borrow().contains(&entity) {
            return None;
        }
        active.borrow_mut().push(entity);
        Some(Self { active, entity })
    }
}

impl Drop for AttachmentGuard {
    fn drop(&mut self) {
        let mut active = self.active.borrow_mut();
        if let Some(index) = active.iter().position(|entity| *entity == self.entity) {
            active.remove(index);
        }
    }
}

#[derive(Default)]
struct AttachedInstances {
    values: RefCell<Vec<AttachedInstance>>,
    tracking_ready: Cell<bool>,
}

#[derive(Clone)]
pub(crate) struct InputAttach {
    registration: u64,
    component_filter: Option<core::any::TypeId>,
    attach: Option<view_attach::Attachment>,
    inputs: Option<view_input::SharedInputs>,
    reconcile: Option<fn(&mut World, Entity) -> bool>,
    retire: Option<fn(&mut World, Entity)>,
    auto_interaction_feedback: bool,
    instances: Rc<AttachedInstances>,
}

impl InputAttach {
    pub(crate) fn has_reconcile(&self) -> bool {
        self.reconcile.is_some()
    }

    pub(crate) fn inputs(&self) -> Option<(&Option<core::any::TypeId>, &view_input::SharedInputs)> {
        self.inputs
            .as_ref()
            .map(|inputs| (&self.component_filter, inputs))
    }

    pub(crate) fn for_view(view: &crate::ui::view::View) -> Option<Self> {
        // A view over a dynamic type has no attach, input, reconcile or
        // retire hook (`dynamic_view` takes none).
        let component_filter = match view.component_filter() {
            None => None,
            Some(crate::ecs::ComponentKey::Type(type_id)) => Some(type_id),
            Some(crate::ecs::ComponentKey::Dynamic(_)) => return None,
        };
        let attach = view.auto_attach().cloned();
        view.has_input_hooks().then(|| Self {
            registration: view.registration_id(),
            component_filter,
            attach,
            inputs: view.inputs().cloned(),
            reconcile: view.reconcile(),
            retire: view.retire(),
            auto_interaction_feedback: view.auto_interaction_feedback(),
            instances: Rc::new(AttachedInstances::default()),
        })
    }

    fn generation(&self, world: &World, entity: Entity) -> Option<u64> {
        if !world.is_alive(entity) {
            return None;
        }
        self.component_filter
            .map_or(Some(0), |kind| world.component_generation(entity, kind))
    }

    fn retire_replaced(&self, world: &mut World, entity: Entity) -> bool {
        let removed = {
            let mut instances = self.instances.values.borrow_mut();
            instances
                .iter()
                .position(|instance| {
                    if instance.entity.id != entity.id {
                        return false;
                    }
                    if instance.entity == entity {
                        Some(instance.generation) != self.generation(world, entity)
                    } else {
                        world.is_alive(entity)
                    }
                })
                .map(|index| instances.swap_remove(index).entity)
        };
        if let Some(removed) = removed
            && let Some(retire) = self.retire
        {
            retire(world, removed);
            return true;
        }
        false
    }

    fn begin(&self, entity: Entity, generation: u64) -> bool {
        let mut instances = self.instances.values.borrow_mut();
        if let Some(instance) = instances
            .iter_mut()
            .find(|instance| instance.entity == entity)
        {
            if instance.generation == generation {
                return false;
            }
            *instance = AttachedInstance {
                entity,
                generation,
                ready: false,
            };
        } else {
            let instance = AttachedInstance {
                entity,
                generation,
                ready: false,
            };
            instances.push(instance);
        }
        true
    }

    fn finish(&self, entity: Entity, generation: u64, ready: bool) {
        if let Some(instance) = self
            .instances
            .values
            .borrow_mut()
            .iter_mut()
            .find(|instance| instance.entity == entity && instance.generation == generation)
        {
            instance.ready = ready;
        }
    }

    fn ready(&self, world: &World, entity: Entity) -> bool {
        self.generation(world, entity).is_some_and(|generation| {
            self.instances.values.borrow().iter().any(|instance| {
                instance.entity == entity && instance.generation == generation && instance.ready
            })
        })
    }
}

fn input_attach_plan(world: &World) -> Option<alloc::rc::Rc<alloc::vec::Vec<InputAttach>>> {
    world
        .resource::<crate::ui::view::ViewRegistry>()?
        .input_attach_plan()
}

fn plan_is_ready(plan: &[InputAttach]) -> bool {
    // A newly demanded builtin can precede hooks already in the plan.
    plan.iter().all(|hook| hook.instances.tracking_ready.get())
}

fn prepare_plan(world: &mut World, plan: &[InputAttach]) {
    if plan_is_ready(plan) {
        return;
    }
    for hook in plan {
        if hook.instances.tracking_ready.replace(true) {
            continue;
        }
        if let Some(kind) = hook.component_filter {
            world.watch_component_lifetime(kind);
        }
        world.queue_existing_attachments(
            hook.component_filter
                .unwrap_or(core::any::TypeId::of::<AttachTarget>()),
        );
    }
}

fn apply_input_attach_plan(world: &mut World, entity: Entity, plan: &[InputAttach]) -> bool {
    prepare_plan(world, plan);
    let mut remaining = 1024_usize;
    let mut completed = true;
    loop {
        let mut progress = false;
        let mut ran_retire = false;
        for hook in plan {
            ran_retire |= hook.retire_replaced(world, entity);
            let Some(generation) = hook.generation(world, entity) else {
                continue;
            };
            if !hook.begin(entity, generation) {
                continue;
            }
            if remaining == 0 {
                crate::warn!("View initialization stopped after repeated component replacement");
                return false;
            }
            remaining -= 1;
            progress = true;
            let mut ready = hook
                .attach
                .as_ref()
                .is_none_or(|attach| attach.invoke(world, entity));
            if ready && hook.generation(world, entity) == Some(generation) {
                if let Some(inputs) = &hook.inputs {
                    view_input::prepare(inputs, world);
                    if let view_input::InputState::Ready(prepared) = &*inputs.borrow() {
                        if prepared.hooks.iter().any(|hook| hook.gesture) {
                            world.insert(entity, crate::ui::HitTarget);
                            if hook.auto_interaction_feedback {
                                world.insert(entity, crate::ui::InteractionFeedback);
                            }
                        } else if prepared.hooks.iter().any(|hook| hook.hit_target) {
                            world.insert(entity, crate::ui::HitTarget);
                        }
                    } else {
                        ready = false;
                    }
                }
                hook.finish(entity, generation, ready);
            }
            completed &= ready;
        }
        if !progress {
            // A retire callback can change a component whose hook was already visited.
            return completed && !ran_retire;
        }
    }
}

pub fn attach_handlers_for(world: &mut World, entity: Entity) {
    if !world.is_alive(entity) {
        return;
    }
    let Some(_guard) = AttachmentGuard::enter(world, entity) else {
        return;
    };
    if !world.has::<AttachTarget>(entity) {
        world.insert(entity, AttachTarget);
    }
    if let Some(plan) = input_attach_plan(world)
        && apply_input_attach_plan(world, entity, &plan)
        && world.is_alive(entity)
        && input_attach_plan(world).is_some_and(|current| Rc::ptr_eq(&plan, &current))
    {
        world.acknowledge_attachment_change(entity);
    }
}

#[cfg_attr(feature = "perf", crate::trace_fn("lifecycle.prepare"))]
pub(crate) fn prepare(world: &mut World) {
    for _ in 0..1024 {
        super::flush_bindings(world);
        let pending = world.pending_attachment_changes();
        if pending == 0
            && world
                .resource::<crate::ui::view::ViewRegistry>()
                .is_none_or(crate::ui::view::ViewRegistry::input_attach_fast_settled)
        {
            return;
        }
        let plan = input_attach_plan(world);
        if let Some(plan) = &plan {
            prepare_plan(world, plan);
            if let Some(registry) = world.resource::<crate::ui::view::ViewRegistry>() {
                registry.mark_input_attach_ready();
            }
        }
        let pending = world.pending_attachment_changes();
        let plan = if pending == 0 {
            plan
        } else {
            drop(plan);
            #[cfg(feature = "perf")]
            crate::trace_span!("lifecycle.attachments");
            for _ in 0..pending {
                let Some((entity, settled)) = world.next_attachment_change() else {
                    break;
                };
                if settled && input_attach_plan(world).is_none_or(|current| plan_is_ready(&current))
                {
                    continue;
                }
                if world.has::<AttachTarget>(entity) {
                    attach_handlers_for(world, entity);
                } else if let Some(plan) = input_attach_plan(world) {
                    for hook in plan.iter() {
                        hook.retire_replaced(world, entity);
                    }
                }
            }
            input_attach_plan(world)
        };
        let mut changed = false;
        if let Some(plan) = plan {
            #[cfg(feature = "perf")]
            crate::trace_span!("lifecycle.reconcile");
            for hook in plan.iter() {
                let Some(reconcile) = hook.reconcile else {
                    continue;
                };
                let mut index = 0;
                loop {
                    let instance = hook.instances.values.borrow().get(index).copied();
                    let Some(instance) = instance else {
                        break;
                    };
                    if hook.generation(world, instance.entity) != Some(instance.generation) {
                        hook.retire_replaced(world, instance.entity);
                        continue;
                    }
                    index += 1;
                    if !instance.ready {
                        continue;
                    }
                    let Some(_guard) = AttachmentGuard::enter(world, instance.entity) else {
                        continue;
                    };
                    changed |= reconcile(world, instance.entity);
                }
            }
        }
        if !changed && pending == 0 && world.pending_attachment_changes() == 0 {
            return;
        }
    }
    crate::warn!("View initialization stopped after repeated structural changes");
    while world.next_attachment_change().is_some() {}
}

pub(crate) struct ViewInputGuard {
    registration: u64,
    generation: u64,
    instances: Rc<AttachedInstances>,
}

impl ViewInputGuard {
    pub(crate) fn valid(&self, world: &World, entity: Entity) -> bool {
        input_attach_plan(world).is_some_and(|plan| {
            plan.iter()
                .find(|hook| hook.registration == self.registration)
                .is_some_and(|hook| {
                    Rc::ptr_eq(&hook.instances, &self.instances)
                        && hook.generation(world, entity) == Some(self.generation)
                        && hook.ready(world, entity)
                })
        })
    }
}

pub(crate) fn view_input_ready(world: &World, entity: Entity, registration: u64) -> bool {
    let Some(plan) = input_attach_plan(world) else {
        return false;
    };
    plan.iter()
        .find(|hook| hook.registration == registration)
        .is_some_and(|hook| hook.ready(world, entity))
}

pub(crate) fn view_input_guard(
    world: &World,
    entity: Entity,
    registration: u64,
) -> Option<ViewInputGuard> {
    let plan = input_attach_plan(world)?;
    let hook = plan.iter().find(|hook| hook.registration == registration)?;
    hook.ready(world, entity).then(|| ViewInputGuard {
        registration,
        generation: hook.generation(world, entity).unwrap(),
        instances: hook.instances.clone(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/ui/lifecycle/tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
#[path = "../../tests/unit/ui/lifecycle/inline_tests.rs"]
mod tests;
