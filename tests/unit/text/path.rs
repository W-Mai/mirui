use super::*;

#[test]
fn path_id_short_form_uses_documented_defaults() {
    let mut store = PathStore::new(1).unwrap();
    let id = store.insert(Path::new()).unwrap();
    let path = TextPath::from(id);

    assert_eq!(path.path(), id);
    assert_eq!(path.subpath(), 0);
    assert_eq!(path.start(), Fixed::ZERO);
    assert_eq!(path.end(), None);
    assert_eq!(path.offset(), Fixed::ZERO);
    assert_eq!(path.direction(), PathDirection::Forward);
    assert_eq!(path.seam(), None);
}

#[test]
fn range_and_seam_can_be_set_and_replaced_independently() {
    let mut store = PathStore::new(1).unwrap();
    let id = store.insert(Path::new()).unwrap();
    let path = TextPath::new(id);
    let start = Fixed::from_int(1);
    let end = Fixed::from_int(8);
    let seam = Fixed::ZERO;
    let range_only = path.with_range(start..end);
    let seam_only = path.with_seam(seam);
    assert_eq!((range_only.end(), range_only.seam()), (Some(end), None));
    assert_eq!((seam_only.end(), seam_only.seam()), (None, Some(seam)));
    let both = range_only.with_seam(seam);
    assert_eq!(both, seam_only.with_range(start..end));
    assert_ne!(both, range_only);
    assert_ne!(both, seam_only);
    let changed = both.with_seam(start).with_window(start, end);
    assert_eq!(changed.seam(), Some(start));
    assert_eq!(changed.start(), Fixed::ZERO);
    assert_eq!(changed.offset(), start);
    assert_eq!(changed.end(), Some(start + end));
    assert_eq!(
        changed.with_range(start..Fixed::ZERO).end(),
        Some(Fixed::ZERO)
    );
}

#[test]
fn typed_attachment_scopes_path_subscriptions_to_the_current_app() {
    use crate::app::App;
    use crate::core::reactive::{current_world_id, flush_signal_dirty};
    use crate::ui::dirty::VisualDirty;
    use crate::ui::widgets::{Text, text};

    let mut first = App::headless(32, 32);
    let mut second = App::headless(32, 32);
    let mut nodes = alloc::vec::Vec::new();
    for app in [&mut first, &mut second] {
        let mut store = PathStore::new(1).unwrap();
        let path = store.insert(Path::new()).unwrap();
        app.add_resource(store);
        app.with_widget(text::view());
        let root = app.spawn_root().id();
        let node = app.compose(root, |tree| {
            tree.spawn((
                Text::label("path"),
                TextPath::new(path).with_range(Fixed::ZERO..Fixed::ONE),
            ))
        });
        assert!(app.world.has::<TextPathSubscription>(node));
        app.world.remove::<Dirty>(node);
        app.world.remove::<VisualDirty>(node);
        nodes.push((node, path));
    }
    assert_eq!(current_world_id(), None);
    first
        .world
        .resource_mut::<PathStore>()
        .unwrap()
        .edit(nodes[0].1, |_| {})
        .unwrap();
    flush_signal_dirty(&mut second.world);
    assert!(!second.world.has::<VisualDirty>(nodes[1].0));
    flush_signal_dirty(&mut first.world);
    assert!(first.world.has::<VisualDirty>(nodes[0].0));
    assert!(!first.world.has::<Dirty>(nodes[0].0));

    first.world.remove::<TextPathSubscription>(nodes[0].0);
    first.world.remove::<VisualDirty>(nodes[0].0);
    first
        .world
        .resource_mut::<PathStore>()
        .unwrap()
        .edit(nodes[0].1, |_| {})
        .unwrap();
    flush_signal_dirty(&mut first.world);
    assert!(!first.world.has::<VisualDirty>(nodes[0].0));
}

#[test]
fn replacing_text_path_releases_the_old_subscription() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(2).unwrap());
    let widget = world.spawn_empty();
    world.insert(widget, crate::ui::Widget::default());
    let first = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::new())
        .unwrap();
    let second = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::new())
        .unwrap();

    world.widget_mut(widget).unwrap().text_path(first);
    world.widget_mut(widget).unwrap().text_path(second);
    world.remove::<Dirty>(widget);

    world
        .resource_mut::<PathStore>()
        .unwrap()
        .edit(first, |_| {})
        .unwrap();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(world.get::<Dirty>(widget).is_none());

    world
        .resource_mut::<PathStore>()
        .unwrap()
        .edit(second, |_| {})
        .unwrap();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(world.get::<Dirty>(widget).is_some());
}

#[test]
fn layout_width_uses_the_selected_baseline_range() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    world.insert_resource(
        crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
            crate::text::TextLayoutLimits::default(),
        ),
    );
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::from_owned(alloc::vec![
            PathCmd::MoveTo(crate::types::Point::new(0, 0)),
            PathCmd::LineTo(crate::types::Point::new(100, 0)),
        ]))
        .unwrap();
    let path = TextPath::new(id)
        .with_range(Fixed::from_int(20)..Fixed::from_int(80))
        .with_offset(Fixed::from_int(12));

    assert_eq!(layout_width(&world, path), Ok(Fixed::from_int(48)));
}

#[test]
fn path_window_keeps_extent_constant_while_offset_advances() {
    let mut store = PathStore::new(1).unwrap();
    let id = store.insert(Path::new()).unwrap();
    let path = TextPath::new(id).with_window(Fixed::from_int(12), Fixed::from_int(80));

    assert_eq!(path.start(), Fixed::ZERO);
    assert_eq!(path.offset(), Fixed::from_int(12));
    assert_eq!(path.end(), Some(Fixed::from_int(92)));
}

#[test]
fn equal_width_offset_changes_preserve_layout() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    let widget = world.spawn_empty();
    world.insert(widget, crate::ui::Widget::default());
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::new())
        .unwrap();
    world
        .widget_mut(widget)
        .unwrap()
        .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
    world.remove::<Dirty>(widget);

    world.widget_mut(widget).unwrap().text_path(
        TextPath::new(id)
            .with_range(Fixed::ZERO..Fixed::from_int(92))
            .with_offset(Fixed::from_int(12)),
    );

    assert!(world.get::<Dirty>(widget).is_none());
    assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_some());
}

#[test]
fn width_changes_still_invalidate_layout() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    let widget = world.spawn_empty();
    world.insert(widget, crate::ui::Widget::default());
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::new())
        .unwrap();
    world
        .widget_mut(widget)
        .unwrap()
        .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
    world.remove::<Dirty>(widget);

    world.widget_mut(widget).unwrap().text_path(
        TextPath::new(id)
            .with_range(Fixed::ZERO..Fixed::from_int(80))
            .with_offset(Fixed::from_int(12)),
    );

    assert!(world.get::<Dirty>(widget).is_some());
    assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_none());
}

#[test]
fn fixed_range_path_edits_only_invalidate_visual_geometry() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    let widget = world.spawn_empty();
    world.insert(widget, crate::ui::Widget::default());
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::from_owned(alloc::vec![
            PathCmd::MoveTo(crate::types::Point::new(0, 0)),
            PathCmd::LineTo(crate::types::Point::new(100, 0)),
        ]))
        .unwrap();
    world
        .widget_mut(widget)
        .unwrap()
        .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
    world.remove::<Dirty>(widget);

    world
        .resource_mut::<PathStore>()
        .unwrap()
        .edit(id, |_| {})
        .unwrap();
    crate::core::reactive::flush_signal_dirty(&mut world);

    assert!(world.get::<Dirty>(widget).is_none());
    assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_some());
}

#[test]
fn layout_width_rejects_ranges_outside_the_path() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    world.insert_resource(
        crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
            crate::text::TextLayoutLimits::default(),
        ),
    );
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::from_owned(alloc::vec![
            PathCmd::MoveTo(crate::types::Point::new(0, 0)),
            PathCmd::LineTo(crate::types::Point::new(10, 0)),
        ]))
        .unwrap();
    let path = TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(11));

    assert_eq!(
        layout_width(&world, path),
        Err(crate::text::baseline::PathBaselineError::InvalidRange)
    );
}

#[test]
fn layout_width_rejects_invalid_offsets() {
    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    world.insert_resource(
        crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
            crate::text::TextLayoutLimits::default(),
        ),
    );
    let id = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::from_owned(alloc::vec![
            PathCmd::MoveTo(crate::types::Point::new(0, 0)),
            PathCmd::LineTo(crate::types::Point::new(10, 0)),
        ]))
        .unwrap();

    for offset in [Fixed::from_int(-1), Fixed::from_int(10)] {
        assert_eq!(
            layout_width(&world, TextPath::new(id).with_offset(offset)),
            Err(crate::text::baseline::PathBaselineError::InvalidRange)
        );
    }
}
