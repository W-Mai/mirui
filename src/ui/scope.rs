use core::any::{Any, TypeId};

use crate::ecs::{Component, Entity, World};

use super::property::{Property, prop::Visible};
use super::{Hidden, IdMap, NamedId};

/// A construction scope supplied by `App::compose`.
///
/// Use `spawn` for components and typed widget builders, `children` for nested composition, and `on_event` for callbacks on completed nodes. `#[compose]` and `ui!` use the same construction lifecycle without an explicit scope parameter in author code.
pub struct UiScope<'w> {
    world: &'w mut World,
    parent: Entity,
    projections: Option<alloc::vec::Vec<crate::core::reactive::EffectId>>,
    _owner_scope: crate::core::reactive::OwnerGuard,
}

impl<'w> UiScope<'w> {
    /// Attach or replace a component on a live widget.
    ///
    /// Pass `OffscreenRender` in the recipe given to `spawn` when the widget's
    /// initial opacity binding needs to target the offscreen layer.
    pub fn attach<C: Component>(&mut self, entity: Entity, component: C) {
        if !self.can_edit_component::<C>(entity) {
            return;
        }
        if TypeId::of::<C>() == TypeId::of::<super::Style>() {
            let mut component = component;
            let value = core::mem::take(
                (&mut component as &mut dyn Any)
                    .downcast_mut::<super::Style>()
                    .unwrap(),
            );
            let node = self.world.get::<super::Widget>(entity).copied().unwrap();
            super::style::apply_style_binding::<(), _>(
                self.world,
                entity,
                value,
                node.direct(),
                node.inline(),
                false,
            );
            return;
        }
        if TypeId::of::<C>() == TypeId::of::<Hidden>() {
            Visible::apply(self.world, entity, false);
        } else {
            if let Some(name) = (&component as &dyn Any).downcast_ref::<NamedId>() {
                let previous = self.world.get::<NamedId>(entity).map(|id| id.0.clone());
                if self.world.resource::<IdMap>().is_none() {
                    self.world.insert_resource(IdMap::new());
                }
                let ids = self.world.resource_mut::<IdMap>().unwrap();
                // Validate the replacement before removing the current mapping.
                ids.insert(name.0.clone(), entity);
                if let Some(previous) = previous
                    && previous != name.0
                    && ids.get(&previous) == Some(entity)
                {
                    ids.remove(&previous);
                }
            }
            super::view::attach_component(self.world, entity, component);
        }
        self.finish_component_edit(entity);
    }

    /// Remove a component from a live widget and return its previous value.
    pub fn detach<C: Component>(&mut self, entity: Entity) -> Option<C> {
        if !self.can_edit_component::<C>(entity) {
            return None;
        }
        if TypeId::of::<C>() == TypeId::of::<super::Style>() {
            return None;
        }
        let mut removed = None;
        if let Some(hidden) = (&mut removed as &mut dyn Any).downcast_mut::<Option<Hidden>>() {
            *hidden = self.world.has::<Hidden>(entity).then_some(Hidden);
            Visible::apply(self.world, entity, true);
        } else {
            removed = self.world.remove::<C>(entity);
        }
        if let Some(name) = removed
            .as_ref()
            .and_then(|c| (c as &dyn Any).downcast_ref::<NamedId>())
            && let Some(ids) = self.world.resource_mut::<IdMap>()
            && ids.get(name.as_str()) == Some(entity)
        {
            ids.remove(name.as_str());
        }
        if removed.is_some() && TypeId::of::<C>() == TypeId::of::<super::widgets::Button>() {
            super::style::binding::refresh_button(self.world, entity, false);
        }
        if removed.is_some() && TypeId::of::<C>() == TypeId::of::<super::OffscreenRender>() {
            super::offscreen::reconcile_texture_outputs(self.world);
        }
        self.finish_component_edit(entity);
        removed
    }

    fn can_edit_component<C: Component>(&self, entity: Entity) -> bool {
        if !self.world.is_alive(entity) || !self.world.has::<super::Widget>(entity) {
            return false;
        }
        let internal = [
            TypeId::of::<super::Widget>(),
            TypeId::of::<super::Parent>(),
            TypeId::of::<super::Children>(),
            TypeId::of::<crate::core::timer::Timer>(),
            TypeId::of::<super::dirty::Dirty>(),
            TypeId::of::<super::dirty::VisualDirty>(),
            TypeId::of::<super::layout_binding::LayoutBinding>(),
        ];
        if internal.contains(&TypeId::of::<C>()) {
            crate::warn!(
                "cannot attach or detach internal component {}",
                core::any::type_name::<C>()
            );
            debug_assert!(
                false,
                "cannot attach or detach internal component {}",
                core::any::type_name::<C>()
            );
            return false;
        }
        true
    }

    fn finish_component_edit(&mut self, entity: Entity) {
        super::lifecycle::attach_handlers_for(self.world, entity);
        self.world.invalidate(entity);
    }

    /// Construct a child from static components and typed widget builders.
    ///
    /// Tuples insert their static components in order. Parent and ID registration precede View attachment, initial property bindings, and event installation. Every node receives default `Widget`, `Style`, and `Children` components.
    #[track_caller]
    pub fn spawn<R: super::recipe::WidgetRecipe>(&mut self, recipe: R) -> Entity {
        use super::recipe::PropertyBindings;
        use crate::input::event::binding::EntityEventBindings;

        assert!(R::BUILDERS <= 1, "one builder per node");
        assert!(
            R::BUILDERS != 0 || R::RULES <= 1,
            "multiple default styles require an explicit widget"
        );
        if let Some(main) = R::main_type() {
            assert!(
                R::provides(main) == 0,
                "the builder already supplies this component"
            );
        }
        let raw = R::provides(TypeId::of::<super::Style>());
        assert!(
            raw + R::Properties::INLINE <= 1,
            "one inline style per node"
        );
        recipe.check();
        let rule = R::rule();
        let entity = super::construction::spawn_widget(self.world);
        let (mut properties, events) = recipe.insert(self.world, entity);
        let direct = properties.style_fields()
            | self
                .world
                .get::<super::Widget>(entity)
                .map_or(0, super::Widget::direct);
        let inline = if raw == 1 {
            super::style::StyleField::PLAIN
        } else {
            properties.prepare(self.world, entity, direct)
        };
        super::defaults::initialize(self.world, entity, rule, direct, inline, false);
        R::complete(self.world, entity);
        super::construction::finish_widget_static(self.world, self.parent, entity);
        properties.install(self.world, entity);
        super::property::constraints::finish_properties(self.world, entity);
        events.install(self.world, entity);
        entity
    }

    /// Construct a child container and return its entity together with the child composition's result.
    pub fn children<R>(
        &mut self,
        recipe: impl super::recipe::WidgetRecipe,
        build: impl FnOnce(&mut UiScope<'_>) -> R,
    ) -> (Entity, R) {
        let entity = self.spawn(recipe);
        let output = build(&mut self.with_parent(entity));
        (entity, output)
    }

    /// Install a callback on a constructed node, validating its attached event source.
    pub fn on_event<E>(
        &mut self,
        entity: Entity,
        key: crate::input::event::contract::EventKey<E>,
        callback: crate::__macro_support::EventCallback<E, crate::__macro_support::NodeContext>,
    ) where
        E: crate::input::event::contract::Event,
        E::Route: crate::__macro_support::EntityInstallRoute<E>,
        E::Source: crate::input::event::contract::EntityEventSource,
    {
        crate::input::event::binding::install_entity_event(self.world, entity, key, callback);
    }

    /// Present a reactive value through a transition owned by this composition.
    ///
    /// The initial value is available synchronously. Read the handle from
    /// reactive bindings to subscribe to intermediate values.
    pub fn animated_value<T: crate::anim::Animatable>(
        &mut self,
        transition: crate::anim::Transition,
        getter: impl Fn() -> T + 'static,
    ) -> crate::anim::AnimatedValue<T> {
        let (value, effect) =
            crate::anim::mount_infallible_projection(self.world, self.parent, transition, getter);
        if let Some(projections) = &mut self.projections {
            projections.push(effect);
        }
        value
    }

    #[doc(hidden)]
    pub fn __begin_composed_root(&mut self) {
        self.projections.get_or_insert_with(alloc::vec::Vec::new);
    }

    #[doc(hidden)]
    pub fn __finish_composed_root(&mut self, root: Entity) {
        if let Some(projections) = &mut self.projections {
            for effect in projections.drain(..) {
                crate::core::reactive::move_projection_effect(self.world.id(), effect, root);
            }
        }
    }

    /// Bind a fresh `UiScope` to a specific world and parent entity.
    ///
    /// `App::compose` creates the scope for a prepared composition. Generated widget code uses the scope during that execution window.
    pub(crate) fn new(world: &'w mut World, parent: Entity) -> Self {
        let scope = crate::core::reactive::OwnerGuard::enter(world);
        Self {
            world,
            parent,
            projections: None,
            _owner_scope: scope,
        }
    }

    #[doc(hidden)]
    pub fn assert_binding<T: crate::core::model::SharedValue>(&mut self, value: &T) {
        let _owner = crate::core::reactive::OwnerGuard::enter(self.world);
        value.assert_registered_owner();
    }

    #[doc(hidden)]
    pub fn __res_read<T: 'static>(&mut self) -> super::resource_access::ResourceRead<'_, T> {
        super::resource_access::ResourceRead::new(self.world)
    }

    #[doc(hidden)]
    pub fn __res_optional<T: 'static>(
        &mut self,
    ) -> super::resource_access::OptionalResourceRead<'_, T> {
        super::resource_access::OptionalResourceRead::new(self.world)
    }

    #[doc(hidden)]
    pub fn __res_write<T: 'static>(&mut self) -> super::resource_access::ResourceWrite<'_, T> {
        super::resource_access::ResourceWrite::new(self.world)
    }

    #[doc(hidden)]
    pub fn __resources(&mut self) -> super::resource_access::Resources<'_> {
        super::resource_access::Resources::new(self.world)
    }

    /// Access synchronous persistence registration and saving during composition.
    #[cfg(feature = "persistence")]
    pub fn persistence(&mut self) -> crate::core::persistence::Persistence<'_> {
        crate::core::persistence::Persistence::new(self.world)
    }

    pub(crate) fn world_mut(&mut self) -> &mut World {
        self.world
    }

    #[doc(hidden)]
    pub fn parent(&self) -> Entity {
        self.parent
    }

    pub fn paths(&mut self) -> crate::text::PathAccess<'_> {
        crate::text::PathAccess::new(self.world)
    }

    /// Read a component during composition without subscribing to changes.
    ///
    /// The reference is limited to this scope borrow. Use a bound model or an
    /// explicit reactive binding when later changes must update the UI.
    pub fn component<T: crate::ecs::Component>(
        &self,
        entity: impl core::borrow::Borrow<Entity>,
    ) -> Option<&T> {
        self.world.get::<T>(*entity.borrow())
    }

    pub fn bind_property<P: crate::ui::property::Property>(
        &mut self,
        entity: Entity,
        read: impl Fn() -> P::Value + 'static,
    ) {
        super::recipe::bind_property::<P>(self.world, entity, read);
    }

    pub fn bind_path(
        &mut self,
        path: crate::render::path::PathId,
        bind: impl Fn(&mut crate::render::path::Path) + 'static,
    ) -> Result<(), crate::text::PathAccessError> {
        self.bind_path_visual(self.parent, path, bind)
    }

    /// Rebuilds a mutable path from reactive inputs and invalidates the widget
    /// that paints the path without forcing a layout pass.
    pub fn bind_path_visual(
        &mut self,
        target: Entity,
        path: crate::render::path::PathId,
        bind: impl Fn(&mut crate::render::path::Path) + 'static,
    ) -> Result<(), crate::text::PathAccessError> {
        let revision = self
            .world
            .resource::<crate::render::path::PathStore>()
            .ok_or(crate::text::PathAccessError::StoreUnavailable)?
            .revision(path)
            .map_err(crate::text::PathAccessError::from)?;
        if revision.is_none() {
            return Err(crate::text::PathAccessError::Store(
                crate::render::path::PathStoreError::Immutable(path),
            ));
        }

        crate::core::reactive::with_world_scope(self.world, || {
            crate::core::reactive::effect_with_widget(target, move || {
                crate::core::reactive::with_world(|world| {
                    if let Some(paths) = world.resource_mut::<crate::render::path::PathStore>() {
                        let _ = paths.edit(path, &bind);
                    }
                    world.invalidate_visual(target);
                });
            });
        });
        Ok(())
    }

    #[doc(hidden)]
    pub fn with_parent<'a>(&'a mut self, new_parent: Entity) -> UiScope<'a>
    where
        'w: 'a,
    {
        let scope = crate::core::reactive::OwnerGuard::enter(self.world);
        UiScope {
            world: self.world,
            parent: new_parent,
            projections: None,
            _owner_scope: scope,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_and_detach_edit_live_widgets_and_keep_ids_in_sync() {
        use crate::ui::{UserState, widgets::TransformOrigin};

        #[derive(Debug, PartialEq, Eq)]
        struct Custom(u8);
        impl Component for Custom {}

        let mut world = World::new();
        let root = world.spawn_empty();
        let node = super::super::construction::spawn_widget(&mut world);
        let mut scope = UiScope::new(&mut world, root);
        scope.attach(root, Custom(0));
        assert_eq!(scope.detach::<Custom>(root), None);
        scope.attach(node, Custom(7));
        scope.attach(node, UserState::Errored);
        scope.attach(node, TransformOrigin::TOP_LEFT);
        scope.attach(node, NamedId::new("first"));
        assert_eq!(scope.world.find_by_id("first"), Some(node));
        scope.attach(node, NamedId::new("second"));
        assert_eq!(scope.world.find_by_id("first"), None);
        assert_eq!(scope.world.find_by_id("second"), Some(node));
        assert_eq!(scope.detach::<NamedId>(node), Some(NamedId::new("second")));
        assert_eq!(scope.world.find_by_id("second"), None);
        assert_eq!(scope.detach::<Custom>(node), Some(Custom(7)));
        assert_eq!(scope.detach::<UserState>(node), Some(UserState::Errored));
        assert_eq!(
            scope.detach::<TransformOrigin>(node),
            Some(TransformOrigin::TOP_LEFT)
        );
        scope.world.despawn(node);
        scope.attach(node, Custom(9));
        assert_eq!(scope.detach::<Custom>(node), None);
    }

    #[test]
    fn attach_hidden_retires_focus_and_detach_restores_visibility() {
        use crate::input::event::focus::FocusState;
        use crate::ui::InteractionState;

        let mut world = World::new();
        let root = world.spawn_empty();
        let node = super::super::construction::spawn_widget(&mut world);
        world.insert_resource(FocusState {
            focused: Some(node),
        });
        world.insert(node, InteractionState::Pressed);
        let mut scope = UiScope::new(&mut world, root);
        scope.attach(node, Hidden);
        assert_eq!(scope.world.resource::<FocusState>().unwrap().focused, None);
        assert!(!scope.world.has::<InteractionState>(node));
        assert!(scope.world.has::<Hidden>(node));
        assert!(scope.detach::<Hidden>(node).is_some());
        assert!(!scope.world.has::<Hidden>(node));
        assert!(scope.detach::<Hidden>(node).is_none());
    }

    #[test]
    fn attach_and_detach_follow_bounds_activate_and_retire_its_view() {
        use crate::ui::widgets::follow_bounds::{self, FollowBounds};

        let mut app = crate::prelude::App::headless(20, 20);
        app.with_widget(follow_bounds::view());
        let root = app.spawn_root().id();
        let node = super::super::construction::spawn_widget(&mut app.world);
        let mut scope = UiScope::new(&mut app.world, root);
        scope.attach(node, FollowBounds::new(root));
        assert!(follow_bounds::active(scope.world));
        assert!(scope.detach::<FollowBounds>(node).is_some());
        assert!(!follow_bounds::active(scope.world));
    }

    #[test]
    fn detach_offscreen_reconciles_published_texture() {
        use crate::types::Dimension;
        use crate::ui::{OffscreenRender, Outputs, Style, WidgetTexture};

        let mut app = crate::prelude::App::builder(
            crate::surface::framebuf::FramebufSurface::headless(20, 20),
        )
        .with_config(crate::app::AppConfig::default().with_offscreen_pool_budget(32_000))
        .build();
        app.with_default_systems();
        let root = app.spawn_root().id();
        let node = super::super::construction::spawn_widget(&mut app.world);
        super::super::construction::finish_widget_static(&mut app.world, root, node);
        let style = app.world.get_mut::<Style>(node).unwrap();
        style.layout.width = Dimension::px(10);
        style.layout.height = Dimension::px(10);
        UiScope::new(&mut app.world, root).attach(node, OffscreenRender::new());
        app.step();
        assert!(
            app.world
                .resource::<Outputs<WidgetTexture>>()
                .unwrap()
                .get(node)
                .is_some()
        );

        assert!(
            UiScope::new(&mut app.world, root)
                .detach::<OffscreenRender>(node)
                .is_some()
        );
        assert!(
            app.world
                .resource::<Outputs<WidgetTexture>>()
                .unwrap()
                .get(node)
                .is_none()
        );
    }

    #[test]
    fn internal_components_cannot_be_detached() {
        fn rejects<C: Component>(scope: &mut UiScope<'_>, node: Entity) {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(scope.detach::<C>(node).is_none());
            }));
            assert_eq!(result.is_err(), cfg!(debug_assertions));
        }

        let mut world = World::new();
        let root = world.spawn_empty();
        let node = super::super::construction::spawn_widget(&mut world);
        world.insert(node, crate::ui::Parent(root));
        let mut scope = UiScope::new(&mut world, root);
        rejects::<crate::ui::Widget>(&mut scope, node);
        rejects::<crate::ui::Parent>(&mut scope, node);
        rejects::<crate::ui::Children>(&mut scope, node);
        rejects::<crate::core::timer::Timer>(&mut scope, node);
        assert!(scope.world.has::<crate::ui::Widget>(node));
        assert!(scope.world.has::<crate::ui::Parent>(node));
        assert!(scope.world.has::<crate::ui::Children>(node));
    }

    #[test]
    fn scope_holds_world_and_parent() {
        let mut world = World::new();
        let parent = world.spawn_empty();
        let world_id = world.id();
        let mut cx = UiScope::new(&mut world, parent);
        assert_eq!(crate::core::reactive::current_world_id(), Some(world_id));
        assert!(crate::core::reactive::with_world(|_| ()).is_none());
        assert_eq!(cx.parent(), parent);
        let child = cx.world_mut().spawn_empty();
        assert!(cx.world_mut().is_alive(child));
        drop(cx);
        assert_eq!(crate::core::reactive::current_world_id(), None);
    }

    #[test]
    fn owner_scope_restores_after_composition_unwinds() {
        let mut world = World::new();
        let parent = world.spawn_empty();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _scope = UiScope::new(&mut world, parent);
            panic!("composition unwind");
        }));
        assert!(failed.is_err());
        assert_eq!(crate::core::reactive::current_world_id(), None);
    }

    #[test]
    fn with_parent_shifts_target() {
        let mut world = World::new();
        let root = world.spawn_empty();
        let other = world.spawn_empty();
        let mut cx = UiScope::new(&mut world, root);
        assert_eq!(cx.parent(), root);
        {
            let inner = cx.with_parent(other);
            assert_eq!(inner.parent(), other);
        }
        assert_eq!(cx.parent(), root);
    }

    #[test]
    fn bind_path_rebuilds_from_signal_changes() {
        use crate::core::reactive::{Signal, flush_signal_dirty};
        use crate::render::path::{Path, PathCmd, PathStore};
        use crate::types::{Fixed, Point};

        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        let root = world.spawn_empty();
        let path = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::new())
            .unwrap();
        let x = Signal::new(Fixed::from_int(8));
        let bound_x = x.clone();

        let mut cx = UiScope::new(&mut world, root);
        cx.bind_path(path, move |path| {
            path.clear();
            path.move_to(Point::ZERO)
                .line_to(Point::new(bound_x.get(), Fixed::ZERO));
        })
        .unwrap();

        let endpoint = world
            .resource::<PathStore>()
            .unwrap()
            .get(path)
            .unwrap()
            .commands()[1]
            .clone();
        assert_eq!(endpoint, PathCmd::LineTo(Point::new(8, 0)));

        x.set(Fixed::from_int(24));
        flush_signal_dirty(&mut world);
        let endpoint = world
            .resource::<PathStore>()
            .unwrap()
            .get(path)
            .unwrap()
            .commands()[1]
            .clone();
        assert_eq!(endpoint, PathCmd::LineTo(Point::new(24, 0)));
        assert!(world.has::<crate::ui::dirty::VisualDirty>(root));
    }

    #[test]
    fn custom_property_binding_is_typed_and_reactive() {
        use crate::core::reactive::{Signal, flush_signal_dirty};
        use crate::ui::property::Property;
        use crate::ui::{Style, Widget};

        struct BorderWidth;

        impl Property for BorderWidth {
            type Value = crate::types::Fixed;

            fn apply(
                world: &mut World,
                entity: Entity,
                value: Self::Value,
            ) -> crate::ui::property::PropertyChange {
                world.get_mut::<Style>(entity).unwrap().border_width = value;
                crate::ui::property::PropertyChange::Visual
            }
        }

        let mut world = World::new();
        let root = world.spawn_empty();
        let widget = world.spawn_empty();
        world.insert(widget, Widget::default());
        world.insert(widget, Style::default());
        let width = Signal::new(crate::types::Fixed::from_int(2));
        let bound_width = width.clone();

        UiScope::new(&mut world, root)
            .bind_property::<BorderWidth>(widget, move || bound_width.get());
        assert_eq!(
            world.get::<Style>(widget).unwrap().border_width,
            crate::types::Fixed::from_int(2)
        );

        width.set(crate::types::Fixed::from_int(4));
        flush_signal_dirty(&mut world);
        assert_eq!(
            world.get::<Style>(widget).unwrap().border_width,
            crate::types::Fixed::from_int(4)
        );
    }
}
