use super::*;
use crate::input::event::scroll::{ScrollAxis, ScrollConfig};
use crate::types::{Dimension, Viewport};
use crate::ui::layout::LayoutStyle;
use crate::ui::widgets::transform::WidgetTransform;
use crate::ui::widgets::transform_3d::{TransformOrigin, WidgetTransform3D};
use crate::ui::{Children, Parent, Style, Widget};

fn fixed_style(width: i32, height: i32) -> Style {
    Style {
        layout: LayoutStyle {
            width: Dimension::px(width),
            height: Dimension::px(height),
            ..LayoutStyle::default()
        },
        ..Style::default()
    }
}

fn append(world: &mut World, parent: Entity, child: Entity) {
    world.insert(child, Parent(parent));
    world
        .get_mut::<Children>(parent)
        .expect("parent children")
        .0
        .push(child);
}

#[test]
fn empty_geometry_tracks_target_installation_and_retirement_without_allocating() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(32, 24));
    let mut node = crate::ui::layout::SnapshotNode::new(root, &LayoutStyle::default());
    node.first_child = 1;
    node.rect = Rect::new(0, 0, 32, 24);
    let tree = crate::ui::layout::SnapshotTree::from_nodes(alloc::vec![node]);
    let refresh = |world: &mut World| {
        update_hit_test_geometry(world, root, 128, 128, &tree, &[root], &|_| None);
    };
    refresh(&mut world);
    assert!(geometry_matches(&world, root, 128, 128));
    let empty_revision = geometry_revision(&world);
    refresh(&mut world);
    assert_eq!(geometry_revision(&world), empty_revision);
    // Raw ECS writes do not mount dependencies. A policy alone is inert.
    world.insert(root, ScrollConfig::default());
    refresh(&mut world);
    assert_eq!(geometry_revision(&world), empty_revision);
    assert_eq!(hit_test(&world, root, 4.into(), 4.into(), 128, 128), None);
    for scroll in [false, true] {
        if scroll {
            world.insert(root, ScrollOffset::default());
        } else {
            world.insert(root, HitTarget);
        }
        refresh(&mut world);
        assert_eq!(
            hit_test(&world, root, 4.into(), 4.into(), 128, 128),
            Some(root)
        );
        let populated_revision = geometry_revision(&world);
        world.remove::<HitTarget>(root);
        world.remove::<ScrollOffset>(root);
        assert_eq!(
            crate::test_support::tracked_allocations(|| refresh(&mut world)),
            0
        );
        assert!(
            world
                .resource::<HitTestGeometry>()
                .unwrap()
                .entries
                .is_empty()
        );
        assert_ne!(geometry_revision(&world), populated_revision);
        assert_eq!(hit_test(&world, root, 4.into(), 4.into(), 128, 128), None);
        assert_eq!(geometry_changes(&world), (false, false));
    }
}

#[test]
fn retained_geometry_tracks_layout_without_query_allocations() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    world.insert(root, Children(Vec::new()));
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(target, fixed_style(32, 24));
    world.insert(target, HitTarget);
    world.insert(target, Children(Vec::new()));
    append(&mut world, root, target);

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        hit_test(&world, root, 4.into(), 4.into(), 128, 128),
        Some(target)
    );
    let revision = geometry_revision(&world);
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(geometry_revision(&world), revision);
    let capacity = world
        .resource::<HitTestGeometry>()
        .unwrap()
        .entries
        .capacity();
    for _ in 0..8 {
        assert_eq!(
            hit_test(&world, root, 4.into(), 4.into(), 128, 128),
            Some(target)
        );
    }
    assert_eq!(
        world
            .resource::<HitTestGeometry>()
            .unwrap()
            .entries
            .capacity(),
        capacity
    );
}

#[test]
fn hidden_root_rejects_stale_children_only_hit_targets() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(target, fixed_style(32, 24));
    world.insert(target, HitTarget);
    world.insert(root, Children(vec![target]));
    assert!(world.get::<Parent>(target).is_none());

    let viewport = Viewport::new(128, 128, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        hit_test(&world, root, 4.into(), 4.into(), 128, 128),
        Some(target)
    );

    world.insert(root, crate::ui::Hidden);
    assert_eq!(hit_test(&world, root, 4.into(), 4.into(), 128, 128), None);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(hit_test(&world, root, 4.into(), 4.into(), 128, 128), None);
}

#[test]
fn hidden_targets_are_reserved_before_their_first_visible_layout() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    world.insert(root, Children(Vec::new()));

    let visible = world.spawn_empty();
    world.insert(visible, Widget::default());
    world.insert(visible, fixed_style(20, 20));
    world.insert(visible, HitTarget);
    append(&mut world, root, visible);

    let hidden = world.spawn_empty();
    world.insert(hidden, Widget::default());
    world.insert(hidden, fixed_style(64, 32));
    world.insert(hidden, Children(Vec::new()));
    world.insert(hidden, crate::ui::Hidden);
    append(&mut world, root, hidden);
    for _ in 0..2 {
        let target = world.spawn_empty();
        world.insert(target, Widget::default());
        world.insert(target, fixed_style(16, 16));
        world.insert(target, HitTarget);
        append(&mut world, hidden, target);
    }

    let viewport = Viewport::new(128, 128, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    let geometry = world.resource::<HitTestGeometry>().unwrap();
    let reserved = geometry.entries.capacity();
    assert_eq!(geometry.entries.len(), 1);
    assert!(reserved >= 3);

    world.remove::<crate::ui::Hidden>(hidden);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    let geometry = world.resource::<HitTestGeometry>().unwrap();
    assert_eq!(geometry.entries.len(), 3);
    assert_eq!(geometry.entries.capacity(), reserved);
}

#[test]
fn empty_scroll_viewport_can_start_a_drag() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    world.insert(root, Children(Vec::new()));
    let scroll = world.spawn_empty();
    world.insert(scroll, Widget::default());
    world.insert(scroll, fixed_style(96, 72));
    world.insert(scroll, Children(Vec::new()));
    world.insert(
        scroll,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
    );
    world.insert(
        scroll,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            content_height: Fixed::from_int(256),
            ..ScrollConfig::default()
        },
    );
    append(&mut world, root, scroll);

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        hit_test(&world, root, 40.into(), 40.into(), 128, 128),
        Some(scroll)
    );
}

#[test]
fn transformed_target_still_uses_the_viewport_clip_in_screen_space() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    world.insert(root, Children(Vec::new()));

    let scroll = world.spawn_empty();
    world.insert(scroll, Widget::default());
    world.insert(scroll, fixed_style(40, 40));
    world.insert(scroll, Children(Vec::new()));
    world.insert(scroll, ScrollOffset::default());
    append(&mut world, root, scroll);

    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(target, fixed_style(20, 20));
    world.insert(target, HitTarget);
    world.insert(target, Children(Vec::new()));
    world.insert(
        target,
        WidgetTransform(Transform::translate(Fixed::from_int(30), Fixed::ZERO)),
    );
    append(&mut world, scroll, target);

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        hit_test(&world, root, 35.into(), 10.into(), 128, 128),
        Some(target)
    );
    assert_eq!(hit_test(&world, root, 45.into(), 10.into(), 128, 128), None);
}

#[test]
fn hit_geometry_matches_paint_for_scrolled_and_mixed_transforms() {
    let rotation = Transform::rotate_deg(Fixed::from_int(30));
    let projective = Transform3D::rotate_y_perspective(Fixed::from_int(25), Fixed::from_int(300));
    for (name, parent_affine, parent_projective, local_affine, local_projective) in [
        (
            "scrolled rotation",
            Transform::IDENTITY,
            Transform3D::IDENTITY,
            rotation,
            Transform3D::IDENTITY,
        ),
        (
            "affine ancestor",
            rotation,
            Transform3D::IDENTITY,
            Transform::IDENTITY,
            projective,
        ),
        (
            "projective ancestor",
            Transform::IDENTITY,
            projective,
            rotation,
            Transform3D::IDENTITY,
        ),
        (
            "combined local transforms",
            rotation,
            projective,
            rotation,
            projective,
        ),
    ] {
        let mut world = World::new();
        let root = world.spawn_empty();
        world.insert(root, Widget::default());
        world.insert(root, fixed_style(128, 128));
        world.insert(root, Children(Vec::new()));
        let parent = world.spawn_empty();
        world.insert(parent, Widget::default());
        world.insert(parent, fixed_style(110, 100));
        world.insert(parent, Children(Vec::new()));
        world.insert(parent, WidgetTransform(parent_affine));
        world.insert(parent, WidgetTransform3D(parent_projective));
        world.insert(parent, TransformOrigin::TOP_LEFT);
        world.insert(
            parent,
            ScrollOffset {
                x: 7.into(),
                y: 11.into(),
            },
        );
        append(&mut world, root, parent);
        let target = world.spawn_empty();
        world.insert(target, Widget::default());
        let mut style = fixed_style(24, 20);
        style.layout.position = crate::ui::layout::Position::Absolute;
        style.layout.left = Dimension::px(32);
        style.layout.top = Dimension::px(40);
        world.insert(target, style);
        world.insert(target, HitTarget);
        world.insert(target, WidgetTransform(local_affine));
        world.insert(target, WidgetTransform3D(local_projective));
        world.insert(target, TransformOrigin::TOP_LEFT);
        append(&mut world, parent, target);
        crate::ui::render_system::try_update_layout(
            &mut world,
            root,
            &Viewport::new(128, 128, Fixed::ONE),
        )
        .unwrap();

        let (rect, affine, projective) =
            crate::ui::geometry::widget_render_geometry(&world, target).unwrap();
        let expected = if projective.is_identity() {
            HitShape::TransformedRect {
                rect,
                inverse: affine.inverse().unwrap(),
            }
        } else {
            HitShape::Quad(projective.apply_rect(rect).unwrap())
        };
        let geometry = world.resource::<HitTestGeometry>().unwrap();
        let actual = geometry
            .entries
            .iter()
            .find(|entry| entry.entity == target)
            .unwrap();
        assert!(actual.shape == expected, "{name}: input and paint disagree");
        let local_center = Point {
            x: rect.x + rect.w / 2,
            y: rect.y + rect.h / 2,
        };
        let center = if projective.is_identity() {
            affine.apply_point(local_center)
        } else {
            projective.apply_point(local_center).unwrap()
        };
        assert_eq!(
            hit_test(&world, root, center.x, center.y, 128, 128),
            Some(target),
            "{name}"
        );
    }
}

#[test]
fn visual_dirty_refreshes_transformed_geometry() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, fixed_style(128, 128));
    world.insert(root, Children(Vec::new()));
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(target, fixed_style(24, 24));
    world.insert(target, HitTarget);
    world.insert(target, Children(Vec::new()));
    append(&mut world, root, target);
    let viewport = Viewport::new(128, 128, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    let revision = geometry_revision(&world);

    world.insert(
        target,
        WidgetTransform(Transform::translate(Fixed::from_int(40), Fixed::ZERO)),
    );
    world.insert(target, crate::ui::dirty::VisualDirty::New);
    let mut dirty = crate::ui::dirty::DirtyRegions::default();
    crate::ui::render_system::try_collect_dirty_regions_into(
        &mut world, root, &viewport, &mut dirty,
    )
    .unwrap();
    assert_ne!(geometry_revision(&world), revision);

    assert_eq!(hit_test(&world, root, 4.into(), 4.into(), 128, 128), None);
    assert_eq!(
        hit_test(&world, root, 44.into(), 4.into(), 128, 128),
        Some(target)
    );
}

#[test]
fn fixed_box_non_interactive_leaf_resize_preserves_hit_test_geometry() {
    use crate::app::App;
    use crate::types::{Color, Dimension};
    use crate::ui::layout::FlexDirection;

    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        160, 120,
    ))
    .without_default_systems()
    .without_clock()
    .build();

    let root = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(120)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(10, 12, 16).into()),
            ..Style::default()
        },
    ));
    let button = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(60)),
                height: Dimension::Px(Fixed::from_int(30)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(40, 80, 140).into()),
            ..Style::default()
        },
        HitTarget,
        Parent(root),
    ));
    let track = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(120)),
                height: Dimension::Px(Fixed::from_int(16)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(30, 30, 36).into()),
            ..Style::default()
        },
        Parent(root),
    ));
    let fill = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(24)),
                height: Dimension::Px(Fixed::from_int(16)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(80, 200, 120).into()),
            ..Style::default()
        },
        Parent(track),
    ));
    app.world.insert(track, Children(alloc::vec![fill]));
    app.world.insert(root, Children(alloc::vec![button, track]));
    app.set_root(root);

    app.try_step().unwrap();
    let (geom_rev_before, rev_before) = {
        let geometry = app.world.resource_mut::<HitTestGeometry>().unwrap();
        // Clear `prepared_root` as a white-box sentinel: `rebuild_hit_test_geometry`
        // resets it to `Some(root)`, whereas the O(1) early return leaves it `None`.
        geometry.prepared_root = None;
        (geometry.geometry_group_revision, geometry.revision)
    };

    // Resizing a non-interactive fixed-box leaf advances HitTestGeometry's
    // revision guard in place without rebuilding the retained hit buffer.
    if let Some(style) = app.world.get_mut::<Style>(fill) {
        style.layout.width = Dimension::Px(Fixed::from_int(88));
    }
    app.world.invalidate(fill);
    app.try_step().unwrap();

    let geometry = app.world.resource::<HitTestGeometry>().unwrap();
    assert_eq!(geometry.prepared_root, None);
    assert_eq!(geometry.revision, rev_before);
    assert_ne!(geometry.geometry_group_revision, geom_rev_before);
    assert_eq!(
        hit_test(
            &app.world,
            root,
            Fixed::from_int(10),
            Fixed::from_int(10),
            160,
            120
        ),
        Some(button)
    );

    // Resizing the interactive HitTarget itself must still rebuild hit geometry.
    if let Some(style) = app.world.get_mut::<Style>(button) {
        style.layout.width = Dimension::Px(Fixed::from_int(110));
    }
    app.world.invalidate(button);
    app.try_step().unwrap();

    let geometry = app.world.resource::<HitTestGeometry>().unwrap();
    assert_eq!(geometry.prepared_root, Some(root));
    assert_ne!(geometry.revision, rev_before);
    assert_eq!(
        hit_test(
            &app.world,
            root,
            Fixed::from_int(90),
            Fixed::from_int(10),
            160,
            120
        ),
        Some(button)
    );
}
