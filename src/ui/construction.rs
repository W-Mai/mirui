pub mod widget;

use crate::ecs::{Component, Entity, World};
use crate::input::event::scroll::ScrollConfig;

use super::{Children, IdMap, NamedId, Parent, Style, Widget};

/// Typed access to missing defaults during a single widget mount.
#[doc(hidden)]
pub struct ComponentRequirements<'w> {
    world: &'w mut World,
    entity: Entity,
}

impl ComponentRequirements<'_> {
    pub(crate) fn resolve<C: Component>(world: &mut World, entity: Entity) {
        if let Some(require) = super::defaults::requirements::<C>()
            && world.is_alive(entity)
        {
            require(&mut ComponentRequirements { world, entity });
        }
    }

    pub fn constrain<C: super::property::constraints::Constrained>(&mut self) {
        super::property::constraints::initialize::<C>(self.world, self.entity);
    }

    pub fn ensure<C: Component + Default>(&mut self) {
        // Existing data may have been supplied through a raw ECS insert.
        // Select its behavior too, but never replay its dependencies.
        super::view::ViewRegistry::demand::<C>(self.world);
        if !self.world.has::<C>(self.entity) {
            // Publish first so a shared dependency or a back edge stops here.
            self.world.insert(self.entity, C::default());
            Self::resolve::<C>(self.world, self.entity);
        }
    }
}

// The bracket syntax also accepts plain Rust data. Method resolution on
// the type witness selects the borrowed fallback only for those values.
#[doc(hidden)]
pub trait CompleteComponent {
    fn __mirui_complete(self, world: &mut World, entity: Entity);
    fn __mirui_defer(self, world: &mut World, entity: Entity);
}

impl<C: Component> CompleteComponent for core::marker::PhantomData<fn() -> C> {
    fn __mirui_complete(self, world: &mut World, entity: Entity) {
        ComponentRequirements::resolve::<C>(world, entity);
    }

    fn __mirui_defer(self, world: &mut World, entity: Entity) {
        if super::defaults::requirements::<C>().is_some() && world.is_alive(entity) {
            super::widget_steps::defer(world, entity, ComponentRequirements::resolve::<C>);
        }
    }
}

impl<T> CompleteComponent for &core::marker::PhantomData<fn() -> T> {
    fn __mirui_complete(self, _: &mut World, _: Entity) {}
    fn __mirui_defer(self, _: &mut World, _: Entity) {}
}

/// Supply the non-elastic policy of `Scroll` after authored attachments.
#[doc(hidden)]
#[mirui::native(
    path = "__macro_support",
    no_panic = "World::insert skips a dead entity"
)]
pub fn init_scroll_container(world: &mut World, entity: Entity) {
    if !world.has::<ScrollConfig>(entity) {
        super::view::attach_component(
            world,
            entity,
            ScrollConfig {
                elastic: false,
                ..Default::default()
            },
        );
    }
}

/// Supply the sparse [`GridConfig`](super::layout::GridConfig) and demand-install
/// the grid layout driver for a `Grid` container.
#[doc(hidden)]
#[mirui::native(
    path = "__macro_support",
    no_panic = "World::insert skips a dead entity"
)]
pub fn init_grid_container(world: &mut World, entity: Entity) {
    super::layout::init_grid_config(world, entity);
}

#[doc(hidden)]
pub struct ForwardProp;

/// The signals behind the `Prop` fields a dynamic module binds with `$`,
/// by field slot: each `Prop` reads its signal, which the binding sets.
#[derive(Default)]
struct ForwardedFields(alloc::vec::Vec<(u16, alloc::boxed::Box<dyn core::any::Any>)>);

impl crate::ecs::Component for ForwardedFields {}

impl ForwardProp {
    /// A dynamic module's write of `value` to the `Prop<V>` field `slot` of
    /// component `C`: a plain write (`set`) stores it as a static `Prop`, as
    /// `field: value` does; a `$` binding's first write gives the field a
    /// `Prop` reading a signal that its later writes set, as the native
    /// `Prop::new(read)` follows the binding. `false` without the component.
    #[doc(hidden)]
    pub fn __mirui_apply<C: crate::ecs::Component, V: Clone + 'static>(
        world: &mut World,
        entity: Entity,
        slot: u16,
        field: fn(&mut C) -> &mut super::Prop<V>,
        value: V,
        set: bool,
    ) -> bool {
        use crate::core::reactive::Signal;
        if world.get::<C>(entity).is_none() {
            return false;
        }
        let bound = world.get::<ForwardedFields>(entity).and_then(|fields| {
            fields
                .0
                .iter()
                .find(|(s, _)| *s == slot)
                .and_then(|(_, signal)| signal.downcast_ref::<Signal<V>>())
                .cloned()
        });
        match (set, bound) {
            (false, Some(signal)) => signal.set(value),
            (true, _) => {
                *field(world.get_mut::<C>(entity).expect("checked component")) = value.into();
                world.mark_subtree_dirty(entity);
            }
            (false, None) => {
                let signal = Signal::new(value);
                let read = signal.clone();
                *field(world.get_mut::<C>(entity).expect("checked component")) =
                    super::Prop::new(move || read.get());
                if world.get::<ForwardedFields>(entity).is_none() {
                    world.insert(entity, ForwardedFields::default());
                }
                if let Some(fields) = world.get_mut::<ForwardedFields>(entity) {
                    fields.0.push((slot, alloc::boxed::Box::new(signal)));
                }
                world.mark_subtree_dirty(entity);
            }
        }
        true
    }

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

/// A value of type `V` to store in a field of type `F`, converted with
/// `From` as native `field: value` converts it; [`KeepField`] gives `None`
/// where `F` has no `From<V>`.
#[doc(hidden)]
pub struct FieldValue<F, V>(
    core::cell::Cell<Option<V>>,
    core::marker::PhantomData<fn() -> F>,
);

impl<F, V> FieldValue<F, V> {
    pub fn new(value: V) -> Self {
        Self(
            core::cell::Cell::new(Some(value)),
            core::marker::PhantomData,
        )
    }
}

#[doc(hidden)]
pub trait ConvertField<F> {
    fn __mirui_convert(&self) -> Option<F>;
}

impl<F: From<V>, V> ConvertField<F> for FieldValue<F, V> {
    fn __mirui_convert(&self) -> Option<F> {
        self.0.take().map(F::from)
    }
}

#[doc(hidden)]
pub trait KeepField<F> {
    fn __mirui_convert(&self) -> Option<F>;
}

impl<F, V> KeepField<F> for &FieldValue<F, V> {
    fn __mirui_convert(&self) -> Option<F> {
        None
    }
}

#[doc(hidden)]
pub struct FieldProperty<P>(core::marker::PhantomData<fn() -> P>);

impl<P: super::property::Property> FieldProperty<P> {
    pub const MARKER: Self = Self(core::marker::PhantomData);

    /// A dynamic module's write of `value` through `P`, as the native
    /// binding's effect applies it.
    #[doc(hidden)]
    pub fn __mirui_apply(
        self,
        world: &mut World,
        entity: Entity,
        value: P::Value,
        mode: crate::api::PropMode,
    ) {
        use crate::api::PropMode;
        if world.is_alive(entity) && world.has::<Widget>(entity) {
            match mode {
                PropMode::Set => {
                    super::property::apply_to_world::<P>(world, entity, value);
                }
                PropMode::Initialize => P::apply_once(world, entity, value),
                PropMode::BindInitial | PropMode::BindUpdate => {
                    P::apply_binding(world, entity, value, mode == PropMode::BindInitial)
                }
            }
        }
    }

    pub fn __mirui_prepare_field<T, F: Fn() -> P::Value + 'static>(
        self,
        _field: &mut T,
        once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<P, T, F> {
        move |world, entity| {
            use crate::ui::bindings::widget_binding::prepare_widget_effect;
            let mounted = core::cell::Cell::new(false);
            let effect = prepare_widget_effect(entity, P::EFFECT_ROLE, move || {
                super::property::apply_binding::<P>(entity, read(), &mounted, once);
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
    /// A dynamic module's write of `value` to the field, as the native
    /// binding's effect writes it.
    #[doc(hidden)]
    pub fn __mirui_apply(self, world: &mut World, entity: Entity, value: V) {
        crate::anim::write_field(world, entity, (self.read, self.write), value, self.change);
    }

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

/// Apply a described `#[property]` field update with a component-field
/// `animate:` transition when `V: Animatable` (preferred over
/// [`ApplyPlainField`] via autoref specialization on `(&property)`).
#[doc(hidden)]
pub trait ApplyAnimatedField<V> {
    fn __mirui_apply_with_transition(
        &self,
        world: &mut World,
        entity: Entity,
        field: &str,
        value: V,
        mode: crate::api::PropMode,
    );
}

impl<C: crate::ecs::Component, V: crate::anim::Animatable> ApplyAnimatedField<V>
    for DirectFieldProperty<C, V>
{
    fn __mirui_apply_with_transition(
        &self,
        world: &mut World,
        entity: Entity,
        field: &str,
        value: V,
        mode: crate::api::PropMode,
    ) {
        if mode == crate::api::PropMode::BindUpdate
            && let Some(transition) = crate::ui::style::field_transition(world, entity, field)
        {
            crate::anim::PropertyAnimationPool::animate_field(
                world,
                entity,
                self.slot_id,
                (self.read, self.write),
                value,
                transition,
                self.change,
            );
        } else {
            crate::anim::write_field(world, entity, (self.read, self.write), value, self.change);
        }
    }
}

/// Fallback for non-`Animatable` `#[property]` fields.
#[doc(hidden)]
pub trait ApplyPlainField<V> {
    fn __mirui_apply_with_transition(
        &self,
        world: &mut World,
        entity: Entity,
        field: &str,
        value: V,
        mode: crate::api::PropMode,
    );
}

impl<C: crate::ecs::Component, V: PartialEq + 'static> ApplyPlainField<V>
    for &DirectFieldProperty<C, V>
{
    fn __mirui_apply_with_transition(
        &self,
        world: &mut World,
        entity: Entity,
        _field: &str,
        value: V,
        _mode: crate::api::PropMode,
    ) {
        crate::anim::write_field(world, entity, (self.read, self.write), value, self.change);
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
                crate::anim::PropertyAnimationPool::install_field_driver(world);
                crate::anim::write_field(world, entity, project, value, field.change);
            }
        })
    }
}

pub(super) fn prepare_direct_field<V: 'static>(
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

/// Reserve the base columns before a dynamic widget takes an id or starts
/// construction. The large style column needs the most contiguous space.
pub(super) fn try_reserve_widget(
    world: &mut World,
    id: u32,
) -> Result<(), alloc::collections::TryReserveError> {
    world.try_reserve_component::<Style>(id)?;
    world.try_reserve_component::<Widget>(id)?;
    world.try_reserve_component::<Children>(id)
}

fn initialize_widget(world: &mut World, entity: Entity) {
    if let Some(ids) = world.resource_mut::<IdMap>() {
        ids.begin(entity);
    }
    world.insert(entity, Widget::default());
    world.insert(entity, Style::default());
    world.insert(entity, Children(alloc::vec::Vec::new()));
}

#[doc(hidden)]
pub struct ReservedWidget(Entity);

impl ReservedWidget {
    pub fn new(world: &mut World, name: impl Into<alloc::borrow::Cow<'static, str>>) -> Self {
        let name = name.into();
        let ids = world
            .resource::<IdMap>()
            .expect("widget construction requires an ID registry");
        assert!(
            ids.resolve(&name).is_none(),
            "widget id `{name}` is already bound to another entity"
        );
        let entity = world.spawn_empty();
        world.resource_mut::<IdMap>().unwrap().reserve(name, entity);
        Self(entity)
    }

    pub fn resolve(world: &World, key: &str) -> Option<Entity> {
        world.resource::<IdMap>()?.resolve(key)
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

/// Attach the completed widget and register its name before input setup.
#[doc(hidden)]
pub fn finish_widget_static(world: &mut World, parent: Entity, entity: Entity) {
    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(alloc::vec![entity]));
    }
    super::sibling_order::rank_attached_child(world, parent, entity);
    let name = world.get::<NamedId>(entity).map(|name| name.0.clone());
    if let Some(ids) = world.resource_mut::<IdMap>() {
        if let Some(name) = name {
            ids.insert(name, entity);
        }
        ids.finish(entity);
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
        .and_then(|ids| ids.resolve(name.as_str()))
        .is_none_or(|bound| bound == entity)
}
