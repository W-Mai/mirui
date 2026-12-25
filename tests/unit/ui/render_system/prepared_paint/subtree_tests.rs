use super::*;
use crate::ecs::Entity;
use crate::ui::layout::{LayoutStyle, SnapshotNode, SnapshotTree};

fn entity(id: u32) -> Entity {
    Entity { id, generation: 0 }
}

#[test]
fn spans_follow_structure_and_survive_paint_cache_resets() {
    let style = LayoutStyle::default();
    let mut n0 = SnapshotNode::new(entity(0), &style);
    n0.first_child = 1;
    n0.child_count = 2;
    let mut n1 = SnapshotNode::new(entity(1), &style);
    n1.first_child = 3;
    n1.child_count = 2;
    let mut n2 = SnapshotNode::new(entity(2), &style);
    n2.first_child = 5;
    let mut n3 = SnapshotNode::new(entity(3), &style);
    n3.first_child = 5;
    let mut n4 = SnapshotNode::new(entity(4), &style);
    n4.first_child = 5;
    let mut tree = SnapshotTree::from_nodes(alloc::vec![n0, n1, n2, n3, n4]);

    let mut prepared = PreparedPaint::with_capacity(5);
    prepared.resize(5, 0, 0);
    prepared.prepare_subtrees(&tree, true);
    assert_eq!(
        (0..5).map(|i| prepared.subtree_end(i)).collect::<Vec<_>>(),
        [Some(5), Some(4), Some(3), Some(4), Some(5)]
    );
    prepared.clear();
    prepared.resize(5, 0, 0);
    assert_eq!(prepared.subtree_end(1), Some(4));

    // Swap root's two children so leaf comes first, branch (with 2 children) comes second.
    let mut s0 = SnapshotNode::new(entity(0), &style);
    s0.first_child = 1;
    s0.child_count = 2;
    let mut s1 = SnapshotNode::new(entity(2), &style);
    s1.first_child = 3;
    let mut s2 = SnapshotNode::new(entity(1), &style);
    s2.first_child = 3;
    s2.child_count = 2;
    tree = SnapshotTree::from_nodes(alloc::vec![s0, s1, s2, n3, n4]);
    prepared.prepare_subtrees(&tree, true);
    assert_eq!(prepared.subtree_end(1), Some(2));
    assert_eq!(prepared.subtree_end(2), Some(5));

    // Remove the branch, leaving root + 1 leaf.
    let mut r0 = SnapshotNode::new(entity(0), &style);
    r0.first_child = 1;
    r0.child_count = 1;
    let mut r1 = SnapshotNode::new(entity(2), &style);
    r1.first_child = 2;
    tree = SnapshotTree::from_nodes(alloc::vec![r0, r1]);
    prepared.resize(2, 0, 0);
    prepared.prepare_subtrees(&tree, true);
    assert_eq!(prepared.subtree_end(0), Some(2));
    assert_eq!(prepared.subtree_end(2), None);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            prepared.prepare_subtrees(&tree, false);
            prepared.clear_frame();
        }),
        0
    );
}

#[crate::component]
struct SubtreeProbeView(alloc::rc::Rc<core::cell::Cell<usize>>);

#[crate::view(component = SubtreeProbeView)]
fn paint_subtree_probe(probe: component!(), paint: paint!()) {
    probe.0.set(probe.0.get() + 1);
    paint.draw(&crate::render::DrawCommand::Fill {
        area: paint.rect(),
        transform: paint.transform(),
        quad: paint.quad(),
        color: crate::types::Color::rgb(40, 120, 200),
        radius: crate::types::Fixed::ZERO,
        opa: 255,
    });
}

#[test]
fn subtree_bounds_prune_untouched_non_clipping_containers_and_invalidate_on_growth() {
    use crate::app::App;
    use crate::types::{Color, Dimension, Fixed, Rect};
    use crate::ui::layout::{FlexDirection, LayoutStyle};
    use crate::ui::{Children, Parent, Style, Widget};
    use alloc::rc::Rc;
    use core::cell::Cell;

    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        160, 120,
    ))
    .without_default_systems()
    .without_clock()
    .build();
    app.with_widget(
        paint_subtree_probe::view().with_invalidation(crate::ui::ViewInvalidation::Visual),
    );

    let top_paints = Rc::new(Cell::new(0));
    let bot_paints = Rc::new(Cell::new(0));

    let root = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(120)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(12, 14, 18).into()),
            ..Style::default()
        },
    ));
    let top_box = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(40)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        Parent(root),
    ));
    let top_leaf = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(40)),
                height: Dimension::Px(Fixed::from_int(20)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        SubtreeProbeView(Rc::clone(&top_paints)),
        Parent(top_box),
    ));
    let bot_box = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(80)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        Parent(root),
    ));
    let bot_leaf = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(40)),
                height: Dimension::Px(Fixed::from_int(20)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        SubtreeProbeView(Rc::clone(&bot_paints)),
        Parent(bot_box),
    ));
    app.world.insert(top_box, Children(alloc::vec![top_leaf]));
    app.world.insert(bot_box, Children(alloc::vec![bot_leaf]));
    app.world
        .insert(root, Children(alloc::vec![top_box, bot_box]));
    app.set_root(root);

    // Frame 1 seeds subtree_bounds on the full snapshot.
    app.try_step().unwrap();
    assert_eq!((top_paints.get(), bot_paints.get()), (1, 1));
    let snapshot = app
        .world
        .resource::<crate::ui::render_system::LayoutSnapshot>()
        .unwrap();
    let top_pos = snapshot.position_of(top_box).unwrap();
    assert_eq!(
        snapshot.prepared_paint.subtree_bounds(top_pos),
        Some(Rect::new(0, 0, 40, 20))
    );

    // PaintOnly dirty on bot_leaf skips the non-clipping top_box subtree completely.
    app.world.invalidate_visual(bot_leaf);
    let allocs = crate::test_support::tracked_allocations(|| {
        app.try_step().unwrap();
    });
    assert_eq!(allocs, 0);
    assert_eq!((top_paints.get(), bot_paints.get()), (1, 2));

    // Growing bot_leaf's visual coverage invalidates cached subtree_bounds rather
    // than clipping the grown visual bounds.
    app.world.insert(
        bot_leaf,
        crate::ui::dirty::PaintInflate {
            left: Fixed::ZERO,
            right: Fixed::ZERO,
            top: Fixed::from_int(8),
            bottom: Fixed::from_int(8),
        },
    );
    app.world.invalidate_visual(bot_leaf);
    app.try_step().unwrap();
    assert_eq!(bot_paints.get(), 3);
}

#[test]
fn fixed_box_leaf_growth_expands_ancestor_subtree_bounds_and_keeps_sibling_pruning() {
    use crate::app::App;
    use crate::types::{Color, Dimension, Fixed, Rect};
    use crate::ui::layout::{FlexDirection, LayoutStyle};
    use crate::ui::{Children, Parent, Style, Widget};
    use alloc::rc::Rc;
    use core::cell::Cell;

    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        160, 120,
    ))
    .without_default_systems()
    .without_clock()
    .build();
    app.with_widget(
        paint_subtree_probe::view().with_invalidation(crate::ui::ViewInvalidation::Visual),
    );

    let top_paints = Rc::new(Cell::new(0));
    let root = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(120)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(12, 14, 18).into()),
            ..Style::default()
        },
    ));
    let top_box = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(160)),
                height: Dimension::Px(Fixed::from_int(40)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        Parent(root),
    ));
    let top_leaf = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(40)),
                height: Dimension::Px(Fixed::from_int(20)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
        SubtreeProbeView(Rc::clone(&top_paints)),
        Parent(top_box),
    ));
    let bar_track = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(120)),
                height: Dimension::Px(Fixed::from_int(20)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(30, 30, 40).into()),
            ..Style::default()
        },
        Parent(root),
    ));
    let bar_fill = app.world.spawn((
        Widget::default(),
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(30)),
                height: Dimension::Px(Fixed::from_int(20)),
                ..LayoutStyle::default()
            },
            bg_color: Some(Color::rgb(80, 180, 100).into()),
            ..Style::default()
        },
        Parent(bar_track),
    ));
    app.world.insert(top_box, Children(alloc::vec![top_leaf]));
    app.world.insert(bar_track, Children(alloc::vec![bar_fill]));
    app.world
        .insert(root, Children(alloc::vec![top_box, bar_track]));
    app.set_root(root);

    app.try_step().unwrap();
    assert_eq!(top_paints.get(), 1);

    // Growing a fixed-box leaf expands its own and ancestor subtree_bounds in place
    // instead of invalidating subtree_bounds for the whole tree.
    if let Some(style) = app.world.get_mut::<Style>(bar_fill) {
        style.layout.width = Dimension::Px(Fixed::from_int(90));
    }
    app.world.invalidate(bar_fill);
    let allocs = crate::test_support::tracked_allocations(|| {
        app.try_step().unwrap();
    });
    assert_eq!(allocs, 0);
    assert_eq!(top_paints.get(), 1);

    let snapshot = app
        .world
        .resource::<crate::ui::render_system::LayoutSnapshot>()
        .unwrap();
    let fill_pos = snapshot.position_of(bar_fill).unwrap();
    let track_pos = snapshot.position_of(bar_track).unwrap();
    let top_pos = snapshot.position_of(top_box).unwrap();
    assert_eq!(
        snapshot.prepared_paint.subtree_bounds(fill_pos),
        Some(Rect::new(0, 40, 90, 20))
    );
    assert_eq!(
        snapshot.prepared_paint.subtree_bounds(track_pos),
        Some(Rect::new(0, 40, 120, 20))
    );
    assert_eq!(
        snapshot.prepared_paint.subtree_bounds(top_pos),
        Some(Rect::new(0, 0, 40, 20))
    );

    // A second resize still prunes the untouched top subtree.
    if let Some(style) = app.world.get_mut::<Style>(bar_fill) {
        style.layout.width = Dimension::Px(Fixed::from_int(60));
    }
    app.world.invalidate(bar_fill);
    app.try_step().unwrap();
    assert_eq!(top_paints.get(), 1);
}
