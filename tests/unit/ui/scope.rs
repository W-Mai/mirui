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

    let mut app =
        crate::prelude::App::builder(crate::surface::framebuf::FramebufSurface::headless(20, 20))
            .config(crate::app::AppConfig::default().offscreen_pool_budget(32_000))
            .build();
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

    UiScope::new(&mut world, root).bind_property::<BorderWidth>(widget, move || bound_width.get());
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
