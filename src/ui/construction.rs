pub mod widget;

use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollConfig, ScrollOffset};

use super::{Children, IdMap, NamedId, Parent, Style, Widget};

/// The runtime state `ui!` gives a scroll container. An authored `ScrollConfig`
/// attachment replaces the default one.
#[doc(hidden)]
#[mirui::native(
    path = "__macro_support",
    no_panic = "World::insert skips a dead entity"
)]
pub fn init_scroll_container(world: &mut World, entity: Entity) {
    world.insert(entity, ScrollOffset::default());
    world.insert(
        entity,
        ScrollConfig {
            elastic: false,
            ..Default::default()
        },
    );
}

#[doc(hidden)]
pub struct ForwardProp;

impl ForwardProp {
    pub fn __mirui_prepare_field<V: 'static, T: From<super::Prop<V>>, F: Fn() -> V + 'static>(
        self,
        field: &mut T,
        _once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<V, T, F> {
        *field = super::Prop::new(read).into();
        |_, _| {}
    }
}

#[doc(hidden)]
pub struct FieldProperty<P>(core::marker::PhantomData<fn() -> P>);

impl<P: super::property::Property> FieldProperty<P> {
    pub const MARKER: Self = Self(core::marker::PhantomData);

    pub fn __mirui_prepare_field<T, F: Fn() -> P::Value + 'static>(
        self,
        _field: &mut T,
        once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<P, T, F> {
        move |world, entity| {
            use crate::core::reactive::BindingRole;
            use crate::ui::bindings::widget_binding::prepare_widget_effect;
            let effect = prepare_widget_effect(entity, BindingRole::Display, move || {
                super::property::apply::<P>(entity, read());
            });
            if once {
                effect.install_once(world);
            } else {
                effect.install(world);
            }
        }
    }
}

#[doc(hidden)]
pub struct DirectFieldProperty<C, V> {
    slot_id: u16,
    read: fn(&C) -> &V,
    write: fn(&mut C) -> &mut V,
    change: super::property::PropertyChange,
}

impl<C, V> DirectFieldProperty<C, V> {
    pub const fn new(
        slot_id: u16,
        read: fn(&C) -> &V,
        write: fn(&mut C) -> &mut V,
        change: super::property::PropertyChange,
    ) -> Self {
        Self {
            slot_id,
            read,
            write,
            change,
        }
    }
}

impl<C: crate::ecs::Component, V: PartialEq + 'static> DirectFieldProperty<C, V> {
    pub fn __mirui_prepare_field<F: Fn() -> V + 'static>(
        self,
        _field: &mut V,
        once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<C, V, F> {
        prepare_direct_field(once, read, move |world, entity, value| {
            crate::anim::write_field(world, entity, (self.read, self.write), value, self.change);
        })
    }
}

impl<C: crate::ecs::Component, V: crate::anim::Animatable> DirectFieldProperty<C, V> {
    pub const fn with_transition(
        self,
        transition: crate::anim::Transition,
    ) -> AnimatedFieldProperty<C, V> {
        AnimatedFieldProperty {
            field: self,
            transition,
        }
    }
}

#[doc(hidden)]
pub struct AnimatedFieldProperty<C, V> {
    field: DirectFieldProperty<C, V>,
    transition: crate::anim::Transition,
}

impl<C: crate::ecs::Component, V: crate::anim::Animatable> AnimatedFieldProperty<C, V> {
    pub fn __mirui_prepare_field<F: Fn() -> V + 'static>(
        self,
        _field: &mut V,
        once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<C, V, F> {
        let mounted = core::cell::Cell::new(false);
        let field = self.field;
        let project = (field.read, field.write);
        prepare_direct_field(once, read, move |world, entity, value| {
            if mounted.replace(true) {
                crate::anim::PropertyAnimationPool::animate_field(
                    world,
                    entity,
                    field.slot_id,
                    project,
                    value,
                    self.transition,
                    field.change,
                );
            } else {
                crate::anim::write_field(world, entity, project, value, field.change);
            }
        })
    }
}

fn prepare_direct_field<V: 'static>(
    once: bool,
    read: impl Fn() -> V + 'static,
    apply: impl Fn(&mut World, Entity, V) + 'static,
) -> impl FnOnce(&mut World, Entity) {
    move |world, entity| {
        use crate::core::reactive::{BindingRole, with_world};
        use crate::ui::bindings::widget_binding::prepare_widget_effect;
        let effect = prepare_widget_effect(entity, BindingRole::Display, move || {
            let value = read();
            with_world(|world| apply(world, entity, value));
        });
        if once {
            effect.install_once(world);
        } else {
            effect.install(world);
        }
    }
}

#[doc(hidden)]
pub fn component_type<C: crate::ecs::Component>(_: &C) -> core::marker::PhantomData<fn() -> C> {
    core::marker::PhantomData
}

#[doc(hidden)]
pub fn component_event<C, E>(
    _: core::marker::PhantomData<fn() -> C>,
    key: crate::input::event::contract::EventKey<E>,
) -> crate::input::event::contract::EventKey<E>
where
    C: crate::ecs::Component,
    E: crate::input::event::contract::Event,
    E::Source: crate::input::event::contract::EntitySourceFor<C>,
{
    key
}

#[doc(hidden)]
pub fn apply_component_field<C: crate::ecs::Component, V>(
    _: core::marker::PhantomData<fn() -> C>,
    entity: Entity,
    value: V,
    apply: impl FnOnce(&mut C, V) -> bool,
) {
    crate::core::reactive::with_world(|world| {
        if let Some(component) = world.get_mut::<C>(entity)
            && apply(component, value)
        {
            world.invalidate(entity);
        }
    });
}

pub(crate) fn spawn_widget(world: &mut World) -> Entity {
    let entity = world.spawn_empty();
    initialize_widget(world, entity);
    entity
}

fn initialize_widget(world: &mut World, entity: Entity) {
    world.insert(entity, Widget);
    world.insert(entity, Style::default());
    world.insert(entity, Children(alloc::vec::Vec::new()));
}

#[doc(hidden)]
pub struct ReservedWidget(Entity);

impl ReservedWidget {
    pub fn new(world: &mut World, name: impl Into<alloc::borrow::Cow<'static, str>>) -> Self {
        let entity = world.spawn_empty();
        world
            .resource_mut::<IdMap>()
            .expect("widget construction requires an ID registry")
            .insert(name, entity);
        Self(entity)
    }

    pub(crate) fn from_entity(entity: Entity) -> Self {
        Self(entity)
    }

    pub(crate) fn entity(&self) -> Entity {
        self.0
    }

    pub fn build(self, world: &mut World) -> super::builder::WidgetBuilder<'_> {
        initialize_widget(world, self.0);
        super::builder::WidgetBuilder::from_entity(world, self.0)
    }
}

/// Attaches `entity` under `parent` and registers its `NamedId`. A dynamic
/// call traps `MissingResource` when that id is bound to another entity.
#[doc(hidden)]
#[mirui::native(
    path = "__macro_support",
    check = "id_is_free(world, entity)",
    trap = MissingResource,
    no_panic = "World::insert skips a dead entity, and the check rejects an id bound to another entity before IdMap::insert asserts it"
)]
pub fn finish_widget_static(world: &mut World, parent: Entity, entity: Entity) {
    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(alloc::vec![entity]));
    }
    super::sibling_order::rank_attached_child(world, parent, entity);
    if let Some(name) = world.get::<NamedId>(entity).map(|name| name.0.clone())
        && let Some(ids) = world.resource_mut::<IdMap>()
    {
        ids.insert(name, entity);
    }
    crate::ui::lifecycle::attach_handlers_for(world, entity);
}

/// Whether the widget's `NamedId`, if any, is free in the [`IdMap`] or
/// already bound to the widget itself.
pub(crate) fn id_is_free(world: &World, entity: Entity) -> bool {
    let Some(name) = world.get::<NamedId>(entity) else {
        return true;
    };
    world
        .resource::<IdMap>()
        .and_then(|ids| ids.get(name.as_str()))
        .is_none_or(|bound| bound == entity)
}
