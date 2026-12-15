use core::marker::PhantomData;

use crate::ecs::{Component, Entity, World};
use crate::input::event::binding::EntityEventBindings;

use super::property::Property;

pub(crate) mod sealed {
    use core::any::TypeId;
    use mirui_schema::widget::DefaultStyle;
    pub trait Recipe {
        const BUILDERS: usize = 0;
        const RULES: usize = 0;
        fn rule() -> DefaultStyle {
            DefaultStyle::Plain
        }
        fn main_type() -> Option<TypeId> {
            None
        }
        fn provides(_ty: TypeId) -> usize {
            0
        }
        fn check(&self) {}

        fn complete(world: &mut super::World, entity: super::Entity);
    }
}

/// Static widget data and stack-held bindings consumed during construction.
#[doc(hidden)]
pub trait WidgetRecipe: sealed::Recipe {
    type Properties: PropertyBindings;
    type Events: EntityEventBindings;

    fn insert(self, world: &mut World, entity: Entity) -> (Self::Properties, Self::Events);
}

impl<T: Component> sealed::Recipe for T {
    const RULES: usize = T::DECLARATION.create.is_some() as usize;
    fn rule() -> mirui_schema::widget::DefaultStyle {
        super::defaults::initial::<T>()
    }
    fn provides(ty: core::any::TypeId) -> usize {
        (ty == core::any::TypeId::of::<T>()) as usize
    }
    fn complete(world: &mut World, entity: Entity) {
        super::construction::ComponentRequirements::resolve::<T>(world, entity);
    }
}

impl<T: Component> WidgetRecipe for T {
    type Properties = ();
    type Events = ();

    fn insert(self, world: &mut World, entity: Entity) -> ((), ()) {
        crate::ui::view::insert_component(world, entity, self);
        ((), ())
    }
}

/// Installation-order property bindings retained by typed builders.
#[doc(hidden)]
pub trait PropertyBindings {
    const HAS_DYNAMIC_STYLE: bool = false;
    const INLINE: usize = Self::HAS_DYNAMIC_STYLE as usize;
    fn prepare(&mut self, _world: &mut World, _entity: Entity, _explicit: u64) -> u64 {
        0
    }
    const HAS_CLASSES: bool = false;

    fn install(self, world: &mut World, entity: Entity);

    fn includes<Q: Property>() -> bool {
        false
    }

    fn style_fields(&self) -> u64 {
        0
    }

    fn set_explicit_style(&mut self, _fields: u64) {}
}

pub(crate) struct Inline<W, S>(Option<S>, PhantomData<fn() -> W>);
impl<W, S> Inline<W, S> {
    pub(crate) fn new(value: S) -> Self {
        Self(Some(value), PhantomData)
    }
}
impl<W: 'static, S: super::style::StyleInput<W>> PropertyBindings for Inline<W, S> {
    const INLINE: usize = 1;
    fn prepare(&mut self, world: &mut World, entity: Entity, explicit: u64) -> u64 {
        super::style::apply_preset::<W, _>(
            world,
            entity,
            self.0.take().expect("one construction per style"),
            explicit,
        ) & !explicit
    }
    fn install(self, _world: &mut World, _entity: Entity) {}
}

impl PropertyBindings for () {
    fn install(self, _world: &mut World, _entity: Entity) {}
}

pub(crate) struct PropertyBinding<P, F> {
    read: F,
    property: PhantomData<fn() -> P>,
}

impl<P, F> PropertyBinding<P, F> {
    pub(crate) fn new(read: F) -> Self {
        Self {
            read,
            property: PhantomData,
        }
    }
}

impl<P: Property, F: Fn() -> P::Value + 'static> PropertyBindings for PropertyBinding<P, F> {
    fn install(self, world: &mut World, entity: Entity) {
        bind_property::<P>(world, entity, self.read);
    }

    fn includes<Q: Property>() -> bool {
        core::any::TypeId::of::<P>() == core::any::TypeId::of::<Q>()
    }

    fn style_fields(&self) -> u64 {
        crate::ui::style::StyleField::property::<P>()
    }
}

pub(crate) fn bind_property<P: Property>(
    world: &mut World,
    entity: Entity,
    read: impl Fn() -> P::Value + 'static,
) {
    crate::core::reactive::with_world_scope(world, || {
        let mounted = core::cell::Cell::new(false);
        super::bindings::effect_with_role(
            entity,
            crate::core::reactive::BindingRole::Display,
            move || {
                super::property::apply_binding::<P>(entity, read(), &mounted, false);
            },
        );
    });
}

macro_rules! recipe_tuple {
    ($($item:ident),+) => {
        impl<$($item: WidgetRecipe),+> sealed::Recipe for ($($item,)+) {
            const RULES:usize=0 $(+ $item::RULES)+;
            const BUILDERS:usize=0 $(+ $item::BUILDERS)+;
            fn provides(ty:core::any::TypeId)->usize{0 $(+ $item::provides(ty))+}
            fn main_type()->Option<core::any::TypeId>{None $(.or_else($item::main_type))+}
            fn rule()->mirui_schema::widget::DefaultStyle{
                $(if $item::BUILDERS!=0 || (Self::BUILDERS==0 && $item::RULES!=0){return $item::rule();})+
                mirui_schema::widget::DefaultStyle::Plain
            }
            fn check(&self){#[allow(non_snake_case)] let ($($item,)+)=self; $($item.check();)+}
            fn complete(world: &mut World, entity: Entity) {
                $($item::complete(world, entity);)+
            }
        }

        impl<$($item: WidgetRecipe),+> WidgetRecipe for ($($item,)+) {
            type Properties = ($($item::Properties,)+);
            type Events = ($($item::Events,)+);

            fn insert(self, world: &mut World, entity: Entity) -> (Self::Properties, Self::Events) {
                #[allow(non_snake_case)]
                let ($($item,)+) = self;
                #[allow(non_snake_case)]
                let ($($item,)+) = ($($item.insert(world, entity),)+);
                (($($item.0,)+), ($($item.1,)+))
            }
        }

        impl<$($item: PropertyBindings),+> PropertyBindings for ($($item,)+) {
            const HAS_DYNAMIC_STYLE: bool = false $(|| $item::HAS_DYNAMIC_STYLE)+;
            const INLINE:usize=0 $(+ $item::INLINE)+;
            fn prepare(&mut self,world:&mut World,entity:Entity,explicit:u64)->u64{
                #[allow(non_snake_case)] let ($($item,)+)=self;
                0 $(| $item.prepare(world,entity,explicit))+
            }
            const HAS_CLASSES: bool = false $(|| $item::HAS_CLASSES)+;

            fn install(self, world: &mut World, entity: Entity) {
                #[allow(non_snake_case)]
                let ($($item,)+) = self;
                $($item.install(world, entity);)+
            }

            fn includes<Bound: Property>() -> bool {
                false $(|| $item::includes::<Bound>())+
            }

            fn style_fields(&self) -> u64 {
                #[allow(non_snake_case)]
                let ($($item,)+) = self;
                let mut fields=0;
                $(let next=$item.style_fields(); assert!(fields&next==0,"duplicate direct style binding");fields|=next;)+
                fields
            }

            fn set_explicit_style(&mut self, fields: u64) {
                #[allow(non_snake_case)]
                let ($($item,)+) = self;
                $($item.set_explicit_style(fields);)+
            }
        }

    };
}

recipe_tuple!(A);
recipe_tuple!(A, B);
recipe_tuple!(A, B, C);
recipe_tuple!(A, B, C, D);
recipe_tuple!(A, B, C, D, E);
recipe_tuple!(A, B, C, D, E, F);
recipe_tuple!(A, B, C, D, E, F, G);
recipe_tuple!(A, B, C, D, E, F, G, H);

macro_rules! widget_builder_bindings {
    (@direct $this:ident, explicit) => { $this.explicit };
    (@direct $this:ident, $other:ident) => { 0u64 };
    ($builder:ident, $widget:ty $(=> $events:ty)?, data($($field:ident),+))=>{
        impl<P,B> $builder<P,B,()> {
            /// Supply one complete style or a composition of style presets.
            pub fn style(self, style:impl $crate::ui::style::StyleInput<()>) -> $builder<P,B,impl $crate::__macro_support::PropertyBindings> {
                $builder {style:$crate::ui::recipe::Inline::<(),_>::new(style), $($field:self.$field,)+ properties:self.properties,bindings:self.bindings}
            }
        }
        $crate::ui::recipe::widget_builder_bindings!($builder,$widget $(=> $events)?,[S],$($field,)+style);
    };
    ($builder:ident, $widget:ty, $($field:ident),+) => {
        $crate::ui::recipe::widget_builder_bindings!(@impl $builder, $widget, $widget, [], $($field),+);
    };
    ($builder:ident, $widget:ty, [$($param:ident),+], $($field:ident),+) => {
        $crate::ui::recipe::widget_builder_bindings!(@impl $builder, $widget, $widget, [$($param),+], $($field),+);
    };
    ($builder:ident, $widget:ty => $events:ty, [$($param:ident),+], $($field:ident),+) => {
        $crate::ui::recipe::widget_builder_bindings!(@impl $builder, $widget, $events, [$($param),+], $($field),+);
    };
    // A component may delegate its events to a separate source on the same node.
    ($builder:ident, $widget:ty => $events:ty, $($field:ident),+) => {
        $crate::ui::recipe::widget_builder_bindings!(@impl $builder, $widget, $events, [], $($field),+);
    };
    (@methods $builder:ident, [$($kind:ident),*], $events:ty, [$($param:ident),*], $($field:ident),+) => {
        impl<$($kind,)* P, B $(, $param)*> $builder<$($kind,)* P, B $(, $param)*> {
            /// Bind a reactive property after static components and View attachment.
            pub fn bind_property<Q: $crate::ui::property::Property>(
                self,
                read: impl Fn() -> Q::Value + 'static,
            ) -> $builder<$($kind,)* impl $crate::__macro_support::PropertyBindings, B $(, $param)*>
            where
                P: $crate::__macro_support::PropertyBindings,
            {
                assert!(!P::includes::<Q>(), "duplicate property binding");
                $builder {
                    $($field: self.$field,)+
                    properties: (self.properties, $crate::ui::recipe::PropertyBinding::<Q, _>::new(read)),
                    bindings: self.bindings,
                }
            }

            /// Install a typed callback after the initial reactive properties are applied.
            pub fn on_event<E>(
                self,
                key: $crate::input::event::contract::EventKey<E>,
                callback: $crate::__macro_support::EventCallback<E, $crate::__macro_support::EntityContext<$events>>,
            ) -> $builder<$($kind,)* P, (B, $crate::__macro_support::EventBinding<E, $crate::__macro_support::EntityContext<$events>>) $(, $param)*>
            where
                E: $crate::input::event::contract::Event,
                E::Route: $crate::__macro_support::EntityInstallRoute<E>,
                E::Source: $crate::input::event::contract::EntitySourceFor<$events>,
            {
                $builder {
                    $($field: self.$field,)+
                    properties: self.properties,
                    bindings: (self.bindings, $crate::__macro_support::EventBinding::new(key, callback)),
                }
            }
        }
    };
    (@impl $builder:ident, $widget:ty, $events:ty, [$($param:ident),*], $($field:ident),+) => {
        $crate::ui::recipe::widget_builder_bindings!(@methods $builder, [], $events, [$($param),*], $($field),+);
        impl<P:$crate::__macro_support::PropertyBindings, B $(, $param)*> $crate::ui::recipe::sealed::Recipe for $builder<P, B $(, $param)*> {
            const BUILDERS:usize=1;
            fn main_type()->Option<core::any::TypeId>{Some(core::any::TypeId::of::<$widget>())}
            fn rule()->mirui_schema::widget::DefaultStyle{$crate::ui::defaults::initial::<$widget>()}
            fn check(&self) {
                let bound=self.properties.style_fields();
                let direct=0u64 $(| $crate::ui::recipe::widget_builder_bindings!(@direct self,$field))+;
                assert!(direct & bound == 0, "duplicate direct style binding");
            }
            fn complete(world: &mut $crate::ecs::World, entity: $crate::ecs::Entity) {
                $crate::ui::construction::ComponentRequirements::resolve::<$widget>(world, entity);
            }
        }
    };
}

pub(crate) use widget_builder_bindings;

macro_rules! widget_builder_classes {
    ($builder:ident, $([$kind:ident],)? $($field:ident),+) => {
        impl<$($kind,)? P, B, S, C> $builder<$($kind,)? P, B, S, C> {
            /// Set the widget's ordered stylesheet class names.
            pub fn class(
                self,
                names: impl Into<$crate::ui::ClassList>,
            ) -> $builder<$($kind,)? P, B, S, impl $crate::__macro_support::PropertyBindings> {
                $builder {
                    classes: $crate::ui::style::StaticClasses::new(names),
                    $($field: self.$field,)+
                }
            }

            /// Bind the class list to reactive values.
            pub fn bind_class<L: $crate::ui::style::ClassValue>(
                self,
                read: impl Fn() -> L + 'static,
            ) -> $builder<$($kind,)? P, B, S, impl $crate::__macro_support::PropertyBindings> {
                $builder {
                    classes: $crate::ui::style::ClassBinding::new(read),
                    $($field: self.$field,)+
                }
            }
        }
    };
}

pub(crate) use widget_builder_classes;
