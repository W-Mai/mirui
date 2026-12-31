//! Select View factories at the typed UI boundary, before type erasure.
use super::{View, ViewRegistry};
use crate::ecs::{Component, Entity, World};
use crate::input::event::scroll;
use crate::ui::recipe::{self, WidgetRecipe};
use crate::ui::{self, widgets::*};
use core::any::TypeId;

// Extra types select shared behavior (e.g. TabBar uses the page animation
// system). Component requirements are resolved separately on each entity.
// Keep factories behind a monomorphized type check, never in a runtime table.
macro_rules! catalog {
    ($visit:ident) => {
        $visit!(button::view_declaration().using(button::view));
        $visit!(checkbox::view_declaration().using(checkbox::view));
        $visit!(progress_bar::view_declaration().using(progress_bar::view));
        $visit!(tabbar::view_declaration().using(tabbar::view));
        $visit!(text_input::view_declaration().using(text_input::view));
        $visit!(text_editing::view_declaration().using(text_editing::view));
        $visit!(code_editor::view_declaration().using(code_editor::view));
        $visit!(image::view_declaration().using(image::view));
        $visit!(text::view_declaration().using(text::view));
        $visit!(text::static_glyph_run_view_declaration());
        $visit!(slider::view_declaration().using(slider::view));
        $visit!(switch::view_declaration().using(switch::view));
        $visit!(tab_pages::view_declaration(), TabBar);
        $visit!(lazy_list::view_declaration().using(lazy_list::view));
        $visit!(table::view_declaration().using(table::view));
        $visit!(tree_view::nav_view_declaration());
        $visit!(list_selection::view_declaration());
        $visit!(follow_bounds::view_declaration().using(follow_bounds::view));
        $visit!(popover::view_declaration().using(popover::view));
        $visit!(split_pane::view_declaration().using(split_pane::view));
        $visit!(scroll::view_declaration().using(scroll::view), CodeEditor);
        $visit!(mirror::view_declaration().using(mirror::view));
        $visit!(temporal_mix::view_declaration().using(temporal_mix::view));
        $visit!(background_blur::view_declaration());
        $visit!(drop_shadow::view_declaration().using(drop_shadow::view));
        $visit!(drop_shadow::glow_view_declaration().using(drop_shadow::glow_view));
        $visit!(icon::view_declaration().using(icon::view));
        $visit!(canvas::view_declaration());
        $visit!(scrollbar::view_declaration().using(scrollbar::view));
        $visit!(divider::view_declaration().using(divider::view));
        $visit!(spinner::view_declaration().using(spinner::view));
        $visit!(tree_view::guides_view_declaration().using(tree_view::view));
        $visit!(help_bar::view_declaration().using(help_bar::view));
        $visit!(disclosure::view_declaration().using(disclosure::view));
        $visit!(tooltip::view_declaration().using(tooltip::view));
        $visit!(tooltip::overlay_view_declaration().using(tooltip::overlay_view));
        $visit!(dialog::view_declaration().using(dialog::view));
        $visit!(dialog::floating_view_declaration().using(dialog::floating_view));
        $visit!(select::view_declaration().using(select::view));
        $visit!(select::popup_view_declaration().using(select::popup_view));
        $visit!(number_input::view_declaration().using(number_input::view));
        $visit!(color_picker::view_declaration().using(color_picker::view));
        $visit!(color_picker::popup_view_declaration().using(color_picker::popup_view));
        $visit!(context_menu::view_declaration().using(context_menu::view));
        $visit!(context_menu::popup_view_declaration().using(context_menu::popup_view));
    };
}

impl ViewRegistry {
    pub(crate) fn base() -> Self {
        let mut reg = Self::default();
        reg.insert(ui::children_view::view());
        let mut style = ui::style_view::view();
        style.definition.order = 0;
        reg.insert(style);
        reg
    }

    pub(crate) fn demand<T: 'static>(world: &mut World) {
        #[inline(always)]
        fn offer<T: 'static, C: 'static>(
            world: &mut World,
            order: usize,
            dependency: bool,
            source: impl FnOnce() -> Declaration<C>,
        ) {
            if TypeId::of::<T>() == TypeId::of::<C>() || dependency {
                source().at(order).ensure(world);
            }
        }
        let mut order = 0usize;
        macro_rules! select {
            ($decl:expr $(, $extra:ty)?) => {{
                order += 1;
                let dependency = false $(|| TypeId::of::<T>() == TypeId::of::<$extra>())?;
                offer::<T, _>(world, order, dependency, || $decl);
            }};
        }
        catalog!(select);
        if TypeId::of::<T>() == TypeId::of::<crate::input::event::drag_drop::Draggable>()
            || TypeId::of::<T>() == TypeId::of::<crate::input::event::drag_drop::DropTarget>()
        {
            crate::input::event::drag_drop::install(world);
        }
        if TypeId::of::<T>() == TypeId::of::<crate::ui::text_input::TextInputCaret>() {
            crate::ui::text_input::install_driver(world);
        }
    }

    /// Complete catalog for standalone ECS worlds that insert raw data.
    pub fn with_builtins() -> Self {
        let mut reg = Self::base();
        macro_rules! all {
            ($decl:expr $(, $extra:ty)?) => {
                reg.insert(($decl.make)());
            };
        }
        catalog!(all);
        reg
    }
}

// The same component can have several distinct declarations. An anonymous
// marker emitted by each #[view] distinguishes them, including generic C.
#[doc(hidden)]
pub struct Declaration<C> {
    id: fn() -> TypeId,
    make: fn() -> View,
    order: usize,
    component: core::marker::PhantomData<fn() -> C>,
}

impl<C: 'static> Declaration<C> {
    pub fn of<D: 'static>(make: fn() -> View) -> Self {
        Self {
            id: TypeId::of::<(D, C)>,
            make,
            order: usize::MAX,
            component: core::marker::PhantomData,
        }
    }
    fn at(mut self, order: usize) -> Self {
        self.order = order;
        self
    }
    pub(crate) fn using(mut self, make: fn() -> View) -> Self {
        self.make = make;
        self
    }
    pub(crate) fn ensure(self, world: &mut World) {
        ensure_decl(world, (self.id)(), self.make, self.order)
    }
}

// Keep the Component bound on insertion. Checking it again when constructing
// the recipe would repeat the diagnostic from the generated View factory.
#[doc(hidden)]
pub struct BoundView<C, F> {
    value: C,
    declaration: F,
}

impl<C, F: FnOnce() -> Declaration<C>> BoundView<C, F> {
    pub fn new(value: C, declaration: F) -> Self {
        Self { value, declaration }
    }
}

impl<C: Component, F> recipe::sealed::Recipe for BoundView<C, F> {
    const RULES: usize = <C as recipe::sealed::Recipe>::RULES;
    fn rule() -> mirui_schema::widget::DefaultStyle {
        ui::defaults::initial::<C>()
    }
    fn provides(ty: core::any::TypeId) -> usize {
        <C as recipe::sealed::Recipe>::provides(ty)
    }
    fn complete(world: &mut World, entity: Entity) {
        ui::construction::ComponentRequirements::resolve::<C>(world, entity);
    }
}

impl<C: Component, F: FnOnce() -> Declaration<C>> WidgetRecipe for BoundView<C, F> {
    type Properties = ();
    type Events = ();

    fn insert(self, world: &mut World, entity: Entity) -> ((), ()) {
        (self.declaration)().ensure(world);
        insert_component(world, entity, self.value);
        ((), ())
    }
}

impl View {
    #[doc(hidden)]
    pub fn declared<C>(mut self, declaration: Declaration<C>) -> Self {
        self.definition.source = Some(declaration.id);
        self
    }
}

fn ensure_decl(world: &mut World, key: TypeId, make: fn() -> View, order: usize) {
    let Some(registry) = world.resource::<ViewRegistry>() else {
        return;
    };
    if registry
        .iter()
        .any(|view| view.definition.source.is_some_and(|id| id() == key))
    {
        return;
    }
    let mut view = make();
    debug_assert_eq!(view.definition.source.map(|id| id()), Some(key));
    view.definition.order = order;
    view.setup(world);
    let registry = world
        .resource_mut::<ViewRegistry>()
        .expect("registry just checked");
    registry.pending_systems |= !view.systems.is_empty();
    registry.insert(view);
}

/// Record the component type for the second pass through a widget's
/// explicit data. The type witness takes no space and owns no component.
#[doc(hidden)]
pub fn insert_component<T: 'static>(
    world: &mut World,
    entity: Entity,
    component: T,
) -> core::marker::PhantomData<fn() -> T> {
    if world.is_alive(entity) {
        ViewRegistry::demand::<T>(world);
        if core::any::TypeId::of::<T>() == core::any::TypeId::of::<ui::Style>()
            && let Some(node) = world.get_mut::<ui::Widget>(entity)
        {
            node.set_inline(ui::style::StyleField::PLAIN);
            let direct = node.direct();
            if direct != 0 {
                let mut component = component;
                let value = core::mem::take(
                    (&mut component as &mut dyn core::any::Any)
                        .downcast_mut::<ui::Style>()
                        .unwrap(),
                );
                ui::style::apply_direct(world, entity, value, !direct);
                return core::marker::PhantomData;
            }
        }
        world.insert(entity, component);
    }
    core::marker::PhantomData
}

pub(crate) fn attach_component<C: Component>(world: &mut World, entity: Entity, value: C) {
    insert_component(world, entity, value);
    ui::construction::ComponentRequirements::resolve::<C>(world, entity);
    if core::any::TypeId::of::<C>() == core::any::TypeId::of::<ui::widgets::Button>() {
        ui::style::binding::refresh_button(world, entity, false);
    }
}

// Resolve the factory on commit. Aborted batches do not install Views.
impl<C: Component> crate::ecs::commands::EntityOperation for crate::ecs::commands::Insert<C> {
    fn apply(
        self,
        world: &mut World,
        entity: Entity,
        _event: Option<&dyn core::any::Any>,
    ) -> Result<(), crate::ecs::CommandError> {
        attach_component(world, entity, self.0);
        Ok(())
    }
}
