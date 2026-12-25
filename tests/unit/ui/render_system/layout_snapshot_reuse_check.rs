use super::*;
use crate::types::Dimension;
use crate::ui::dirty::Dirty;
use crate::ui::layout::{LayoutStyle, hash_layout_style};
use crate::ui::property::{apply_to_world, prop};
use crate::ui::widgets::Text;
use crate::ui::{Hidden, branch::CachedBranchVisibility};

fn widget(world: &mut World, width: i32) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(
        entity,
        Style {
            layout: LayoutStyle {
                width: Dimension::px(width),
                height: Dimension::px(10),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    entity
}

fn child(world: &mut World, parent: Entity, text: Option<&'static str>) -> Entity {
    let entity = widget(world, 20);
    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(vec![entity]));
    }
    if let Some(text) = text {
        world.insert(entity, Text::from(text));
    }
    entity
}

fn text_handle(world: &World, entity: Entity) -> crate::text::TextLayoutHandle {
    *world.get::<crate::text::TextLayoutHandle>(entity).unwrap()
}

#[test]
fn stable_value_refresh_matches_structural_refresh_without_allocating() {
    fn same_tree(left: &SnapshotTree, right: &SnapshotTree) {
        assert_eq!(left.len(), right.len());
        assert_eq!(left.dfs_to_node(), right.dfs_to_node());
        for idx in 0..left.len() as u32 {
            let l = left.node(idx);
            let r = right.node(idx);
            assert_eq!(l.entity, r.entity);
            assert_eq!(l.style_hash, r.style_hash);
            assert_eq!(l.rect, r.rect);
            assert_eq!(l.intrinsic_width(), r.intrinsic_width());
            assert_eq!(l.intrinsic_height(), r.intrinsic_height());
            assert_eq!(l.child_count(), r.child_count());
        }
    }

    let mut world = crate::app::App::headless(128, 128).world;
    let root = widget(&mut world, 128);
    let branch = child(&mut world, root, None);
    let label = child(&mut world, branch, Some("old"));
    let leaf = child(&mut world, root, None);
    let mut stable = compute_layout_snapshot(&mut world, root, 128, 128, false)
        .unwrap()
        .unwrap();
    let mut general = compute_layout_snapshot(&mut world, root, 128, 128, false)
        .unwrap()
        .unwrap();

    for width in [24, 28, 40, 16] {
        world.get_mut::<Style>(leaf).unwrap().layout.width = Dimension::px(width);
        world
            .get_mut::<Style>(label)
            .unwrap()
            .set_font_size(width as u16);
        world
            .get_mut::<Text>(label)
            .unwrap()
            .set_content("new text");
        assert!(stable.maintenance_current(&world));
        world.put_resource_box(stable);
        stable = compute_layout_snapshot(&mut world, root, 128, 128, false)
            .unwrap()
            .unwrap();
        general.valid = false;
        world.put_resource_box(general);
        general = compute_layout_snapshot(&mut world, root, 128, 128, false)
            .unwrap()
            .unwrap();
        same_tree(&stable.layout_tree, &general.layout_tree);
    }

    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..16 {
                refresh_stable_layout_tree(
                    &world,
                    &mut stable.layout_tree,
                    &mut LayoutTreeChanges::default(),
                )
                .unwrap();
            }
        }),
        0
    );
}

#[test]
fn hidden_branches_keep_nested_storage_and_children_only_order() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let deep = widget(&mut world, 20);
    let middle = widget(&mut world, 20);
    let leaf = widget(&mut world, 20);
    let shallow = widget(&mut world, 24);
    let shallow_leaf = widget(&mut world, 12);
    let tail = widget(&mut world, 8);
    world.insert(root, Children(vec![deep, shallow, tail]));
    world.insert(deep, Children(vec![middle]));
    world.insert(middle, Children(vec![leaf]));
    world.insert(shallow, Children(vec![shallow_leaf]));
    world.insert(shallow, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();

    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert!(snapshot.parked.capacity() >= 1);
    assert!(snapshot.entities.capacity() >= 7);
    assert!(snapshot.painted_damage.capacity() >= 7);
    let nodes_cap = snapshot.layout_tree.nodes.capacity();
    let staging_cap = snapshot.staging_nodes.capacity();
    assert_eq!(snapshot.entities, [root, deep, middle, leaf, tail]);
    assert_eq!(snapshot.layout_tree.children(SnapshotTree::ROOT).len(), 2);
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[0].entity,
        deep
    );
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[1].entity,
        tail
    );
    assert!(
        snapshot
            .parked
            .roots()
            .iter()
            .any(|node| node.entity == shallow)
    );

    world.insert(deep, Hidden);
    world.remove::<Hidden>(shallow);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            try_update_layout(&mut world, root, &viewport).unwrap();
        }),
        0
    );
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.entities, [root, shallow, shallow_leaf, tail]);
    assert_eq!(snapshot.layout_tree.nodes.capacity(), staging_cap);
    assert_eq!(snapshot.staging_nodes.capacity(), nodes_cap);
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[0].entity,
        shallow
    );
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[1].entity,
        tail
    );

    world.remove::<Hidden>(deep);
    world.insert(shallow, Hidden);
    world.get_mut::<Children>(root).unwrap().0 = vec![tail, deep, shallow];
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            try_update_layout(&mut world, root, &viewport).unwrap();
        }),
        0
    );
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.entities, [root, tail, deep, middle, leaf]);
    assert_eq!(snapshot.layout_tree.nodes.capacity(), nodes_cap);
    assert_eq!(snapshot.staging_nodes.capacity(), staging_cap);
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[0].entity,
        tail
    );
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[1].entity,
        deep
    );
    let deep_idx = snapshot
        .layout_tree
        .child_at(SnapshotTree::ROOT, 1)
        .unwrap();
    let middle_idx = snapshot.layout_tree.child_at(deep_idx, 0).unwrap();
    assert_eq!(snapshot.layout_tree.node(middle_idx).entity, middle);
    assert_eq!(snapshot.layout_tree.children(middle_idx)[0].entity, leaf);
}

#[test]
fn parked_layout_nodes_do_not_alias_recycled_entity_generations() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let old = widget(&mut world, 16);
    world.insert(root, Children(vec![old]));
    world.insert(old, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.despawn(old));

    let replacement = widget(&mut world, 40);
    assert_eq!(replacement.id, old.id);
    assert_ne!(replacement.generation, old.generation);
    world.get_mut::<Children>(root).unwrap().0[0] = replacement;
    try_update_layout(&mut world, root, &viewport).unwrap();

    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.entities, [root, replacement]);
    let child_node = snapshot.layout_tree.children(SnapshotTree::ROOT)[0];
    assert_eq!(child_node.entity, replacement);
    assert_eq!(child_node.rect.w, Fixed::from_int(40));
    assert_eq!(
        child_node.style_hash,
        hash_layout_style(&world.get::<Style>(replacement).unwrap().layout)
    );
    assert!(snapshot.parked.find_node(old).is_none());
}

#[test]
fn static_layout_does_not_reserve_parked_nodes() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let first = widget(&mut world, 16);
    let second = widget(&mut world, 16);
    world.insert(root, Children(vec![first, second]));
    try_update_layout(&mut world, root, &Viewport::new(64, 64, Fixed::ONE)).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.parked.capacity(), 0);
    assert_eq!(snapshot.layout_tree.children(SnapshotTree::ROOT).len(), 2);
}

#[test]
fn hidden_root_discards_its_previous_layout_snapshot() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.resource::<LayoutSnapshot>().is_some());

    world.insert(root, Hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.resource::<LayoutSnapshot>().is_none());

    world.remove::<Hidden>(root);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.resource::<LayoutSnapshot>().is_some());
}

#[test]
fn detached_alive_branch_does_not_remain_parked() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let hidden = widget(&mut world, 16);
    let child = widget(&mut world, 8);
    world.insert(root, Children(vec![hidden]));
    world.insert(hidden, Children(vec![child]));
    world.insert(hidden, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.resource::<LayoutSnapshot>().unwrap().parked.len() == 1);

    world.get_mut::<Children>(root).unwrap().0.clear();
    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert!(world.is_alive(hidden));
    assert!(snapshot.parked.is_empty());
    assert!(snapshot.layout_tree.children(SnapshotTree::ROOT).is_empty());
    assert_eq!(snapshot.entities, [root]);
}

#[test]
fn parked_maintenance_tracks_structure_without_warm_allocations() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let hidden = child(&mut world, root, None);
    child(&mut world, hidden, None);
    world.insert(hidden, Hidden);
    world.insert(hidden, CachedBranchVisibility { selected: false });
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();

    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..4 {
                assert!(
                    world
                        .resource::<LayoutSnapshot>()
                        .unwrap()
                        .maintenance_current(&world)
                );
                try_update_layout(&mut world, root, &viewport).unwrap();
            }
        }),
        0
    );
    for kind in 0..6 {
        match kind {
            0 => {
                world.get_mut::<Children>(root).unwrap();
            }
            1 => {
                world.get_mut::<Parent>(hidden).unwrap();
            }
            2 => {
                world.get_mut::<Hidden>(hidden).unwrap();
            }
            3 => {
                world.get_mut::<CachedBranchVisibility>(hidden).unwrap();
            }
            4 => {
                world.get_mut::<Widget>(hidden).unwrap();
            }
            _ => {
                world.get_mut::<Style>(hidden).unwrap();
            }
        }
        assert_eq!(
            world
                .resource::<LayoutSnapshot>()
                .unwrap()
                .maintenance_current(&world),
            kind >= 4
        );
        try_update_layout(&mut world, root, &viewport).unwrap();
        let snapshot = world.resource::<LayoutSnapshot>().unwrap();
        assert!(snapshot.maintenance_current(&world));
        assert_eq!(snapshot.parked.len(), 1);
    }
    world.remove::<Style>(hidden);
    assert!(
        !world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .maintenance_current(&world)
    );
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(
        world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .parked
            .is_empty()
    );
}

#[test]
fn parked_refresh_reports_swaps_without_a_pool_length_change() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let first = child(&mut world, root, None);
    let second = child(&mut world, root, None);
    world.insert(second, Hidden);
    try_update_layout(&mut world, root, &Viewport::new(64, 64, Fixed::ONE)).unwrap();
    world.insert(first, Hidden);
    world.remove::<Hidden>(second);
    let mut snapshot = world.take_resource_box::<LayoutSnapshot>().unwrap();
    let mut changes = LayoutTreeChanges::default();
    let count = snapshot.parked.len();
    assert!(
        refresh_layout_tree(
            &mut world,
            root,
            &mut snapshot.layout_tree,
            &mut snapshot.staging_nodes,
            &mut snapshot.parked,
            &mut changes,
        )
        .unwrap()
    );
    assert!(changes.parked);
    assert_eq!(snapshot.parked.len(), count);
    assert_eq!(snapshot.parked.roots()[0].entity, first);
    assert_eq!(
        snapshot.layout_tree.children(SnapshotTree::ROOT)[0].entity,
        second
    );
}

#[test]
fn parked_reachability_reuses_storage_and_releases_under_memory_pressure() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let hidden = child(&mut world, root, None);
    world.insert(hidden, Hidden);
    for _ in 0..16 {
        child(&mut world, hidden, None);
    }
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap().reachable.len(),
        18
    );
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..8 {
                world.get_mut::<Children>(root).unwrap();
                try_update_layout(&mut world, root, &viewport).unwrap();
            }
        }),
        0
    );
    world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .trim_memory();
    assert_eq!(
        world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .reachable
            .capacity(),
        0
    );
    world.get_mut::<Children>(root).unwrap().0.clear();
    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert!(snapshot.parked.is_empty());
    assert_eq!(snapshot.reachable.capacity(), 0);
}

#[test]
fn parked_nodes_release_removed_layout_components_and_restore_current_structure() {
    for remove_widget in [false, true] {
        for remove_root in [false, true] {
            let mut world = World::new();
            let root = widget(&mut world, 64);
            let hidden = child(&mut world, root, None);
            let removed = child(&mut world, hidden, None);
            let retained = child(&mut world, hidden, None);
            world.insert(hidden, Hidden);
            let viewport = Viewport::new(64, 64, Fixed::ONE);
            try_update_layout(&mut world, root, &viewport).unwrap();
            let target = if remove_root { hidden } else { removed };
            let style = if remove_widget {
                world.remove::<Widget>(target);
                None
            } else {
                world.remove::<Style>(target)
            };
            try_update_layout(&mut world, root, &viewport).unwrap();
            let snapshot = world.resource::<LayoutSnapshot>().unwrap();
            assert_eq!(snapshot.entities, [root]);
            if remove_root {
                assert!(snapshot.parked.is_empty());
            } else {
                assert_eq!(snapshot.parked.len(), 1);
                assert_eq!(snapshot.parked.root_children(0).len(), 1);
                assert_eq!(snapshot.parked.root_children(0)[0].entity, retained);
            }

            if let Some(style) = style {
                world.insert(target, style);
            } else {
                world.insert(target, Widget::default());
            }
            world.get_mut::<Children>(hidden).unwrap().0.swap(0, 1);
            world.remove::<Hidden>(hidden);
            try_update_layout(&mut world, root, &viewport).unwrap();
            let snapshot = world.resource::<LayoutSnapshot>().unwrap();
            assert!(snapshot.maintenance_current(&world));
            assert!(snapshot.parked.is_empty());
            assert_eq!(snapshot.entities, [root, hidden, retained, removed]);
        }
    }
}

#[test]
fn parked_children_follow_reparenting_without_duplicate_storage() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let hidden = child(&mut world, root, None);
    let visible = child(&mut world, root, None);
    let moved = child(&mut world, hidden, None);
    let leaf = child(&mut world, moved, None);
    world.insert(hidden, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();

    world.get_mut::<Children>(hidden).unwrap().0.clear();
    world.insert(visible, Children(vec![moved]));
    world.insert(moved, Parent(visible));
    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert!(snapshot.maintenance_current(&world));
    assert_eq!(snapshot.entities, [root, visible, moved, leaf]);
    assert_eq!(snapshot.parked.len(), 1);
    assert_eq!(snapshot.parked.roots()[0].entity, hidden);
    assert!(snapshot.parked.root_children(0).is_empty());

    world.remove::<Hidden>(hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.entities, [root, hidden, visible, moved, leaf]);
    assert!(snapshot.parked.is_empty());
}

#[test]
fn failed_text_preparation_does_not_confirm_parked_maintenance() {
    use crate::ui::widgets::{Placeholder, TextInput};

    let mut app =
        crate::app::App::builder(crate::surface::framebuf::FramebufSurface::headless(96, 48))
            .config(crate::app::AppConfig::default().text_layout_limits(
                crate::text::TextLayoutLimits {
                    text_bytes: 2,
                    ..crate::text::TextLayoutLimits::default()
                },
            ))
            .build();
    let root = app.spawn_root().id();
    let input = app.compose(root, |cx| cx.spawn(TextInput::build()));
    app.world.insert(input, Placeholder::new("A"));
    let hidden = child(&mut app.world, root, None);
    app.world.insert(hidden, Hidden);
    app.render().unwrap();
    let revisions = app
        .world
        .resource::<LayoutSnapshot>()
        .unwrap()
        .maintenance_revisions;

    app.world.get_mut::<Style>(input).unwrap();
    app.world.get_mut::<Children>(root).unwrap();
    app.world.insert(input, Placeholder::new("Too long"));
    app.world.invalidate(input);
    for _ in 0..2 {
        assert!(matches!(app.render_dirty(), Err(RenderError::TextLayout)));
        let snapshot = app.world.resource::<LayoutSnapshot>().unwrap();
        assert!(!snapshot.maintenance_current(&app.world));
        assert_eq!(snapshot.maintenance_revisions, revisions);
    }
    app.world.insert(input, Placeholder::new("A"));
    app.render_dirty().unwrap();
    let snapshot = app.world.resource::<LayoutSnapshot>().unwrap();
    assert!(snapshot.maintenance_current(&app.world));
    assert_ne!(snapshot.maintenance_revisions, revisions);
    assert_eq!(snapshot.parked.len(), 1);
}

#[test]
fn initially_hidden_text_keeps_only_layout_node_storage() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let hidden = child(&mut world, root, Some("deferred"));
    world.insert(hidden, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.get::<crate::text::TextLayoutHandle>(hidden).is_none());
    assert!(
        world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .parked
            .roots()
            .iter()
            .any(|node| node.entity == hidden)
    );

    world.remove::<Hidden>(hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.get::<crate::text::TextLayoutHandle>(hidden).is_some());
}

#[test]
fn children_only_hidden_branches_restore_painted_pixels() {
    use crate::surface::FramebufferAccess;
    use crate::types::Color;

    fn pixel<F: FnMut(&[u8], crate::types::PhysicalRect)>(
        app: &mut crate::app::App<crate::surface::framebuf::FramebufSurface<F>>,
    ) -> [u8; 3] {
        let framebuffer = app.backend.framebuffer();
        let offset = (2 * 64 + 2) * 4;
        let pixels = framebuffer.read_pixels().unwrap();
        let bytes = pixels.bytes();
        [bytes[offset], bytes[offset + 1], bytes[offset + 2]]
    }

    let mut app = crate::app::App::headless(64, 32);
    let root = app.spawn_root().id();
    let red = widget(&mut app.world, 64);
    let red_child = widget(&mut app.world, 16);
    let blue = widget(&mut app.world, 64);
    app.world
        .get_mut::<Style>(red)
        .unwrap()
        .set_bg_color(Color::rgb(240, 20, 30));
    app.world
        .get_mut::<Style>(blue)
        .unwrap()
        .set_bg_color(Color::rgb(20, 70, 240));
    app.world.insert(root, Children(vec![red, blue]));
    app.world.insert(red, Children(vec![red_child]));
    app.world.insert(blue, Hidden);

    app.render().unwrap();
    assert_eq!(pixel(&mut app), [240, 20, 30]);
    app.world.insert(red, Hidden);
    app.world.remove::<Hidden>(blue);
    app.world.mark_subtree_dirty(root);
    app.render_dirty().unwrap();
    assert_eq!(pixel(&mut app), [20, 70, 240]);

    app.world.remove::<Hidden>(red);
    app.world.insert(blue, Hidden);
    app.world.mark_subtree_dirty(root);
    app.render_dirty().unwrap();
    assert_eq!(pixel(&mut app), [240, 20, 30]);
}

#[test]
fn visible_property_keeps_snapshot_storage_and_never_renders_stale_text() {
    #[derive(Default)]
    struct GlyphRecorder(usize);

    impl Renderer for GlyphRecorder {
        type TargetState = ();

        fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
            Ok(RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            if matches!(request.command, DrawCommand::GlyphRun { .. }) {
                self.0 += 1;
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let mut app = crate::app::App::headless(64, 64);
    app.with_widget(crate::ui::widgets::text::view());
    let mut world = app.world;
    let root = widget(&mut world, 64);
    let label = child(&mut world, root, Some("VISIBLE"));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();

    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    let snapshot_ptr = snapshot as *const LayoutSnapshot;
    let entities_ptr = snapshot.entities.as_ptr();
    let entities_capacity = snapshot.entities.capacity();
    let mut drawn = GlyphRecorder::default();
    render(&world, root, &viewport, &mut drawn).unwrap();
    assert!(drawn.0 > 0);

    apply_to_world::<prop::Visible>(&mut world, label, false);
    assert!(world.resource::<LayoutSnapshot>().is_some());
    let mut drawn = GlyphRecorder::default();
    render(&world, root, &viewport, &mut drawn).unwrap();
    assert_eq!(drawn.0, 0);
    try_update_layout(&mut world, root, &viewport).unwrap();
    let hidden = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(hidden as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(hidden.entities.as_ptr(), entities_ptr);
    assert_eq!(hidden.entities.capacity(), entities_capacity);
    assert_eq!(hidden.entities, [root]);

    apply_to_world::<prop::Visible>(&mut world, label, true);
    assert!(
        !world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .matches(root, 64, 64)
    );
    try_update_layout(&mut world, root, &viewport).unwrap();
    let mut drawn = GlyphRecorder::default();
    render(&world, root, &viewport, &mut drawn).unwrap();
    assert!(drawn.0 > 0);
    let visible = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(visible as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(visible.entities.as_ptr(), entities_ptr);
    assert_eq!(visible.entities.capacity(), entities_capacity);
    assert_eq!(visible.entities, [root, label]);
}

#[test]
fn dirty_layout_reuses_snapshot_storage_when_viewport_changes() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    world.get_mut::<Style>(root).unwrap().layout.width = Dimension::Auto;
    let label = child(&mut world, root, None);
    let wide = Viewport::new(64, 64, Fixed::ONE);
    let narrow = Viewport::new(32, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &wide).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    let snapshot_ptr = snapshot as *const LayoutSnapshot;
    let entities_ptr = snapshot.entities.as_ptr();
    assert_eq!(snapshot.entities, [root, label]);

    let mut plan = DirtyRegions::default();
    try_collect_dirty_regions_into(&mut world, root, &narrow, &mut plan).unwrap();

    let resized = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(resized as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(resized.entities.as_ptr(), entities_ptr);
    assert!(resized.matches(root, 32, 64));
    assert_eq!(
        world.get::<super::super::ComputedRect>(root).unwrap().0.w,
        Fixed::from_int(32)
    );
    assert_eq!(resized.entities, [root, label]);
}

#[test]
fn dirty_layout_reuses_invalidated_snapshot_after_visible_changes() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let label = child(&mut world, root, None);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    let snapshot_ptr = snapshot as *const LayoutSnapshot;
    let entities_ptr = snapshot.entities.as_ptr();
    let mut plan = DirtyRegions::default();

    apply_to_world::<prop::Visible>(&mut world, label, false);
    assert!(
        !world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .matches(root, 64, 64)
    );
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    let hidden = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(hidden as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(hidden.entities.as_ptr(), entities_ptr);
    assert_eq!(hidden.entities, [root]);

    apply_to_world::<prop::Visible>(&mut world, label, true);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    let visible = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(visible as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(visible.entities.as_ptr(), entities_ptr);
    assert_eq!(visible.entities, [root, label]);
}

fn layout_is_live(world: &World, handle: crate::text::TextLayoutHandle) -> bool {
    world
        .resource::<Outputs<TextGeometry>>()
        .unwrap()
        .storage()
        .layouts
        .get(handle)
        .is_some()
}

#[test]
fn warm_layout_reuses_tree_and_entity_storage() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let first = widget(&mut world, 20);
    let second = widget(&mut world, 20);
    world.insert(root, Children(vec![first, second]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    let snapshot_ptr = snapshot as *const LayoutSnapshot;
    let tree_ptr = snapshot.layout_tree.nodes.as_ptr();
    let entities_ptr = snapshot.entities.as_ptr();

    try_update_layout(&mut world, root, &viewport).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot as *const LayoutSnapshot, snapshot_ptr);
    assert_eq!(snapshot.layout_tree.nodes.as_ptr(), tree_ptr);
    assert_eq!(snapshot.entities.as_ptr(), entities_ptr);
    assert_eq!(snapshot.entities, [root, first, second]);
}

#[test]
fn hidden_ancestor_retires_only_its_text_layouts_before_tree_build() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let visible = child(&mut world, root, Some("visible"));
    let panel = child(&mut world, root, None);
    let hidden = child(&mut world, panel, Some("hidden"));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let visible_handle = text_handle(&world, visible);
    let hidden_handle = text_handle(&world, hidden);
    world.insert(panel, Hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();

    assert_eq!(text_handle(&world, visible), visible_handle);
    assert!(layout_is_live(&world, visible_handle));
    assert!(!layout_is_live(&world, hidden_handle));

    world.remove::<Hidden>(panel);
    try_update_layout(&mut world, root, &viewport).unwrap();
    let returned = text_handle(&world, hidden);
    assert_ne!(returned, hidden_handle);
    assert!(layout_is_live(&world, returned));
}

#[test]
fn hidden_root_retires_children_only_text_layouts() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let label = widget(&mut world, 20);
    world.insert(label, Text::from("visible"));
    world.insert(root, Children(vec![label]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let handle = text_handle(&world, label);
    assert!(layout_is_live(&world, handle));

    world.insert(root, Hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(world.resource::<LayoutSnapshot>().is_none());
    assert!(!layout_is_live(&world, handle));
}

#[test]
fn children_only_tree_preserves_visible_text_layout() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let label = widget(&mut world, 20);
    world.insert(label, Text::from("visible"));
    world.insert(root, Children(vec![label]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let first = text_handle(&world, label);
    try_update_layout(&mut world, root, &viewport).unwrap();

    assert_eq!(text_handle(&world, label), first);
    assert!(layout_is_live(&world, first));
}

#[test]
fn visible_text_input_owner_is_retained() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let input = child(&mut world, root, None);
    world.insert(input, crate::ui::widgets::TextInput::new());
    let mut visible = Vec::new();
    collect_entities_preorder(&world, root, &mut visible);
    visible.sort_unstable_by_key(|entity| (entity.id, entity.generation));

    assert!(visible_text_owner(
        &world,
        &visible,
        text_layout_owner(input)
    ));
}

#[test]
fn cached_branch_text_layout_rebuilds_when_selected_again() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let branch = child(&mut world, root, None);
    let label = child(&mut world, branch, Some("branch"));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let first = text_handle(&world, label);
    world.insert(branch, CachedBranchVisibility { selected: false });
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert!(!layout_is_live(&world, first));

    world.insert(branch, CachedBranchVisibility { selected: true });
    try_update_layout(&mut world, root, &viewport).unwrap();
    let rebuilt = text_handle(&world, label);
    assert_ne!(rebuilt, first);
    assert!(layout_is_live(&world, rebuilt));
}

#[test]
fn despawned_text_owner_cannot_reuse_a_layout_handle() {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = widget(&mut world, 64);
    let old = child(&mut world, root, Some("before"));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let stale = text_handle(&world, old);
    assert!(world.despawn(old));
    world.get_mut::<Children>(root).unwrap().0.clear();
    let replacement = child(&mut world, root, Some("after"));
    assert_eq!(replacement.id, old.id);
    assert_ne!(replacement.generation, old.generation);

    try_update_layout(&mut world, root, &viewport).unwrap();
    let current = text_handle(&world, replacement);
    assert!(!layout_is_live(&world, stale));
    assert!(layout_is_live(&world, current));
    assert_ne!(current, stale);
}

#[test]
fn switching_roots_retires_text_from_the_previous_tree() {
    let mut world = crate::app::App::headless(64, 64).world;
    let first_root = widget(&mut world, 64);
    let first_label = child(&mut world, first_root, Some("first"));
    let second_root = widget(&mut world, 64);
    let second_label = child(&mut world, second_root, Some("second"));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, first_root, &viewport).unwrap();
    let previous = text_handle(&world, first_label);
    try_update_layout(&mut world, second_root, &viewport).unwrap();
    assert!(!layout_is_live(&world, previous));
    assert!(layout_is_live(&world, text_handle(&world, second_label)));
}

#[test]
fn detached_text_owners_are_not_visible() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let first = child(&mut world, root, Some("detached"));
    world.get_mut::<Children>(root).unwrap().0.clear();
    let mut visible = Vec::new();
    collect_entities_preorder(&world, root, &mut visible);
    visible.sort_unstable_by_key(|entity| (entity.id, entity.generation));
    assert!(!visible_text_owner(
        &world,
        &visible,
        text_layout_owner(first)
    ));
}

#[test]
fn hidden_descendant_dirty_stays_idle_until_revealed() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let panel = widget(&mut world, 20);
    let leaf = widget(&mut world, 10);
    world.insert(root, Children(vec![panel]));
    world.insert(panel, Parent(root));
    world.insert(panel, Children(vec![leaf]));
    world.insert(leaf, Parent(panel));
    world.insert(panel, Hidden);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    seed_prev_rects(&mut world, root, &viewport);
    world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .layout_tree
        .node_mut(SnapshotTree::ROOT)
        .rect
        .x = Fixed::from_int(123);
    world.insert(leaf, Dirty);
    world.insert(leaf, super::super::dirty::VisualDirty::New);

    for _ in 0..2 {
        try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
        assert!(plan.is_empty());
        assert_eq!(
            world
                .resource::<LayoutSnapshot>()
                .unwrap()
                .layout_tree
                .node(SnapshotTree::ROOT)
                .rect
                .x,
            Fixed::from_int(123),
        );
    }

    world.remove::<Hidden>(panel);
    world.mark_subtree_dirty(panel);
    assert!(world.has::<Dirty>(panel));
    assert!(world.has::<Dirty>(leaf));
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(
        world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .layout_tree
            .node(SnapshotTree::ROOT)
            .rect
            .x,
        Fixed::ZERO,
    );
    assert!(!world.has::<Dirty>(panel));
    assert!(!world.has::<Dirty>(leaf));
    assert!(world.has::<super::super::dirty::VisualDirty>(leaf));
    seed_prev_rects(&mut world, root, &viewport);
    assert!(!world.has::<super::super::dirty::VisualDirty>(leaf));
}

#[test]
fn safe_area_is_minimum_root_padding() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
    world.insert(root, super::super::RespectSafeArea::default());
    world.insert_resource(crate::surface::SafeAreaSignal::new(
        crate::surface::SafeAreaInsets {
            top: Fixed::from_int(7),
            right: Fixed::from_int(3),
            bottom: Fixed::from_int(5),
            left: Fixed::from_int(11),
        },
    ));

    try_update_layout(&mut world, root, &Viewport::new(64, 64, Fixed::ONE)).unwrap();

    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(11, 7, 10, 10)
    );
    assert_eq!(
        world.get::<Style>(root).unwrap().layout.padding,
        crate::ui::layout::Padding::default(),
        "safe-area layout must not mutate authored style",
    );
}

#[test]
fn authored_padding_larger_than_safe_area_is_preserved() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
    world.insert(root, super::super::RespectSafeArea::default());
    world.get_mut::<Style>(root).unwrap().layout.padding = crate::ui::layout::Padding::all(13);
    world.insert_resource(crate::surface::SafeAreaSignal::new(
        crate::surface::SafeAreaInsets {
            top: Fixed::from_int(7),
            right: Fixed::from_int(3),
            bottom: Fixed::from_int(5),
            left: Fixed::from_int(11),
        },
    ));

    try_update_layout(&mut world, root, &Viewport::new(64, 64, Fixed::ONE)).unwrap();

    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(13, 13, 10, 10)
    );
}

#[test]
fn safe_area_additive_mode_and_per_edge_masks_update_incrementally() {
    let mut world = World::new();
    let root = widget(&mut world, 80);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
    world.get_mut::<Style>(root).unwrap().layout.padding = crate::ui::layout::Padding::all(4);
    world.insert_resource(crate::surface::SafeAreaSignal::new(
        crate::surface::SafeAreaInsets {
            top: Fixed::from_int(7),
            right: Fixed::from_int(3),
            bottom: Fixed::from_int(5),
            left: Fixed::from_int(11),
        },
    ));

    // Additive mode on all four edges: child placed at (4+11, 4+7) = (15, 11).
    world.insert(root, super::super::RespectSafeArea::additive());
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(15, 11, 10, 10)
    );

    // Mutate RespectSafeArea in-place to top_only(): left drops back to authored 4, top stays 4+7=11.
    *world
        .get_mut::<super::super::RespectSafeArea>(root)
        .unwrap() = super::super::RespectSafeArea::additive().top_only();
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(4, 11, 10, 10)
    );

    // Mutate to horizontal() Minimum mode: left = max(4, 11) = 11, top = authored 4.
    *world
        .get_mut::<super::super::RespectSafeArea>(root)
        .unwrap() = super::super::RespectSafeArea::minimum().horizontal();
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(11, 4, 10, 10)
    );

    // left_only / right_only / with_mode ergonomics.
    let left_add = super::super::RespectSafeArea::default()
        .left_only()
        .with_mode(super::super::SafeAreaMode::Additive);
    assert_eq!(
        left_add,
        super::super::RespectSafeArea {
            mode: super::super::SafeAreaMode::Additive,
            top: false,
            right: false,
            bottom: false,
            left: true,
        }
    );
    *world
        .get_mut::<super::super::RespectSafeArea>(root)
        .unwrap() = left_add;
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(15, 4, 10, 10)
    );

    let right_min = super::super::RespectSafeArea::additive()
        .right_only()
        .with_mode(super::super::SafeAreaMode::Minimum);
    assert_eq!(
        right_min,
        super::super::RespectSafeArea {
            mode: super::super::SafeAreaMode::Minimum,
            top: false,
            right: true,
            bottom: false,
            left: false,
        }
    );
    *world
        .get_mut::<super::super::RespectSafeArea>(root)
        .unwrap() = right_min;
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(4, 4, 10, 10)
    );
}

#[test]
fn safe_area_signal_and_root_builder_safe_area_propagate_surface_inset_changes() {
    use crate::app::App;
    use crate::render::RenderError;
    use crate::render::factory::{DefaultRenderer, SwRendererFactory};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::surface::{
        DisplayInfo, FramebufferAccess, InputEvent, SafeAreaInsets, SafeAreaSignal, Surface,
    };
    use crate::types::PhysicalRect;
    use alloc::rc::Rc;
    use core::cell::Cell;

    struct DynamicInsetSurface {
        buf: alloc::vec::Vec<u8>,
        insets: Rc<Cell<SafeAreaInsets>>,
    }
    impl DefaultRenderer for DynamicInsetSurface {
        type Factory = SwRendererFactory;
        fn default_renderer(&self) -> Self::Factory {
            SwRendererFactory::platform_default()
        }
    }
    impl Surface for DynamicInsetSurface {
        fn display_info(&self) -> DisplayInfo {
            DisplayInfo {
                width: 64,
                height: 64,
                scale: Fixed::ONE,
                format: ColorFormat::RGBA8888,
            }
        }
        fn safe_area_insets(&self) -> SafeAreaInsets {
            self.insets.get()
        }
        fn flush(&mut self, _: PhysicalRect) -> Result<(), RenderError> {
            Ok(())
        }
        fn poll_event(&mut self) -> Option<InputEvent> {
            None
        }
    }
    impl FramebufferAccess for DynamicInsetSurface {
        fn framebuffer(&mut self) -> Texture<'_> {
            Texture::new(&mut self.buf, 64, 64, ColorFormat::RGBA8888).unwrap()
        }
    }

    let insets = Rc::new(Cell::new(SafeAreaInsets {
        top: Fixed::from_int(6),
        right: Fixed::ZERO,
        bottom: Fixed::ZERO,
        left: Fixed::from_int(4),
    }));
    let surface = DynamicInsetSurface {
        buf: alloc::vec![0u8; 64 * 64 * 4],
        insets: insets.clone(),
    };
    let mut app = App::builder(surface).manual_clock().build();
    let root = app
        .spawn_root()
        .safe_area(super::super::RespectSafeArea::additive().top_only())
        .id();
    assert_eq!(
        *app.world
            .get::<super::super::RespectSafeArea>(root)
            .unwrap(),
        super::super::RespectSafeArea::additive().top_only()
    );
    let signal = app.world.resource::<SafeAreaSignal>().unwrap().clone();
    assert_eq!(signal.get_untracked().top, Fixed::from_int(6));

    let next = SafeAreaInsets {
        top: Fixed::from_int(14),
        right: Fixed::from_int(2),
        bottom: Fixed::from_int(8),
        left: Fixed::from_int(10),
    };
    insets.set(next);
    app.step();
    assert_eq!(signal.get_untracked(), next);
}

#[test]
fn refreshed_tree_tracks_reorder_visibility_and_style() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let first = widget(&mut world, 20);
    let second = widget(&mut world, 20);
    world.insert(root, Children(vec![first, second]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    try_update_layout(&mut world, root, &viewport).unwrap();
    world.get_mut::<Children>(root).unwrap().0.swap(0, 1);
    world.get_mut::<Style>(second).unwrap().layout.width = Dimension::px(30);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap().entities,
        [root, second, first]
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(second).unwrap().0.x,
        Fixed::ZERO
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(first).unwrap().0.x,
        Fixed::from_int(30)
    );

    world.insert(second, Hidden);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap().entities,
        [root, first]
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(first).unwrap().0.x,
        Fixed::ZERO
    );

    world.remove::<Hidden>(second);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap().entities,
        [root, second, first]
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(first).unwrap().0.x,
        Fixed::from_int(30)
    );
}

#[test]
fn dirty_plan_reuses_capacity_across_active_and_idle_frames() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects.len(), 1);
    let rects_ptr = plan.rects.as_ptr();

    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects.len(), 1);
    assert_eq!(plan.rects.as_ptr(), rects_ptr);
    seed_prev_rects(&mut world, root, &viewport);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert!(plan.is_empty());
    assert_eq!(plan.rects.as_ptr(), rects_ptr);

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects.len(), 1);
    assert_eq!(plan.rects.as_ptr(), rects_ptr);
}

#[test]
fn paint_acknowledgement_updates_existing_coverage_without_replacing_its_identity() {
    use super::super::dirty::PaintedCoverage;
    use core::any::TypeId;

    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();
    let kind = TypeId::of::<PaintedCoverage>();
    world.watch_component_lifetime(kind);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    seed_prev_rects(&mut world, root, &viewport);
    let generation = world.component_generation(child, kind).unwrap();
    let previous = world.get::<PaintedCoverage>(child).unwrap().0;

    crate::ui::property::apply_to_world::<crate::ui::property::prop::Transform>(
        &mut world,
        child,
        Transform::translate(Fixed::from_int(20), Fixed::ZERO),
    );
    for _ in 0..2 {
        try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
        assert_eq!(world.get::<PaintedCoverage>(child).unwrap().0, previous);
    }
    seed_prev_rects(&mut world, root, &viewport);
    assert_eq!(
        world.get::<PaintedCoverage>(child).unwrap().0.outer,
        Rect::new(20, 0, 10, 10)
    );
    assert_eq!(world.component_generation(child, kind), Some(generation));

    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..4 {
            seed_prev_rects(&mut world, root, &viewport);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(world.component_generation(child, kind), Some(generation));
}

#[test]
fn unshifted_damage_preserves_coverage_until_acknowledged() {
    for count in [0, 1, 8, 17] {
        let mut world = World::new();
        for index in 0..count {
            world.invalidate_rect(Rect::new(
                Fixed::from_ratio(index * 27 - 9, 2),
                Fixed::from_ratio(index * 13 - 7, 2),
                Fixed::from_ratio(11, 2),
                Fixed::from_ratio(9, 2),
            ));
        }
        let mut expected = DirtyRegions::default();
        if let Some(regions) = world.resource_mut::<super::super::dirty::ExactDirtyRegions>() {
            regions.prepare_into(&mut expected.rects);
        }
        expected.coalesce_overlaps();
        let mut plan = DirtyRegions::default();
        prepare_dirty_rects(&mut world, &mut plan);
        assert_eq!(plan.rects, expected.rects);
        let allocations = crate::test_support::tracked_allocations(|| {
            plan.clear();
            prepare_dirty_rects(&mut world, &mut plan);
        });
        assert_eq!(allocations, 0);
        assert_eq!(plan.rects, expected.rects);
        if let Some(regions) = world.resource_mut::<super::super::dirty::ExactDirtyRegions>() {
            regions.acknowledge();
        }
        plan.clear();
        prepare_dirty_rects(&mut world, &mut plan);
        assert!(plan.is_empty());
    }
}

#[test]
fn exact_dirty_rect_bypasses_layout_walk_with_a_valid_snapshot() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot;
    let exact = Rect::new(7, 9, 11, 13);
    seed_prev_rects(&mut world, root, &viewport);
    world.invalidate_rect(exact);

    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();

    assert_eq!(plan.rects, [exact]);
    assert!(
        world
            .resource::<super::super::dirty::ExactDirtyRegions>()
            .is_some_and(|regions| !regions.is_empty())
    );
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot,
        snapshot
    );
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects, [exact]);
    seed_prev_rects(&mut world, root, &viewport);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert!(plan.is_empty());
}

#[test]
fn input_layout_tracks_repeated_invalidation_without_consuming_paint_damage() {
    use crate::input::event::hit_test::{geometry_changes, hit_test};
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(child, crate::ui::HitTarget);
    world.insert(root, Children(vec![child]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();
    world.invalidate(child);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    seed_prev_rects(&mut world, root, &viewport);
    let snapshot = world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot;
    let allocations = crate::test_support::tracked_allocations(|| {
        for width in [20, 5, 20, 5] {
            world.get_mut::<Style>(child).unwrap().layout.width = Dimension::px(width);
            world.invalidate(child);
            prepare_input_geometry(&mut world, root, &viewport).unwrap();
            assert!(world.has::<Dirty>(child));
            assert_eq!(
                world
                    .get::<super::super::dirty::PaintedCoverage>(child)
                    .unwrap()
                    .0
                    .outer,
                Rect::new(0, 0, 10, 10)
            );
            assert_eq!(
                hit_test(&world, root, 15.into(), 5.into(), 64, 64),
                (width == 20).then_some(child)
            );
            assert_eq!(geometry_changes(&world), (false, false));
            prepare_input_geometry(&mut world, root, &viewport).unwrap();
            assert_eq!(
                world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot,
                snapshot
            );
        }
        for width in [20, 5] {
            try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
            let revision = world.component_revision::<Dirty>();
            world.get_mut::<Style>(child).unwrap().layout.width = Dimension::px(width);
            world.invalidate(child);
            assert_ne!(world.component_revision::<Dirty>(), revision);
            assert!(geometry_changes(&world).0);
            prepare_input_geometry(&mut world, root, &viewport).unwrap();
            assert!(world.has::<Dirty>(child));
            assert_eq!(
                world.get::<super::super::ComputedRect>(child).unwrap().0.w,
                Fixed::from_int(width)
            );
            try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
            assert_eq!(geometry_changes(&world), (false, false));
            assert_eq!(
                hit_test(&world, root, 15.into(), 5.into(), 64, 64),
                (width == 20).then_some(child)
            );
            assert_eq!(
                world
                    .get::<super::super::dirty::PaintedCoverage>(child)
                    .unwrap()
                    .0
                    .outer,
                Rect::new(0, 0, 10, 10)
            );
        }
    });
    assert_eq!(allocations, 0);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects, [Rect::new(0, 0, 10, 10)]);
}

#[test]
fn visual_transform_reuses_layout_snapshot_and_tracks_old_and_new_bounds() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(child, crate::ui::HitTarget);
    world.insert(root, Children(vec![child]));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();

    world.insert(child, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    seed_prev_rects(&mut world, root, &viewport);
    let snapshot = world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot;

    crate::ui::property::apply_to_world::<crate::ui::property::prop::Transform>(
        &mut world,
        child,
        Transform::translate(Fixed::from_int(20), Fixed::ZERO),
    );
    prepare_input_geometry(&mut world, root, &viewport).unwrap();
    assert!(world.has::<super::super::dirty::VisualDirty>(child));
    assert_eq!(
        world
            .get::<super::super::dirty::PaintedCoverage>(child)
            .unwrap()
            .0
            .outer,
        Rect::new(0, 0, 10, 10)
    );
    assert_eq!(
        crate::input::event::hit_test::hit_test(&world, root, 25.into(), 5.into(), 64, 64),
        Some(child)
    );
    assert_eq!(
        crate::input::event::hit_test::hit_test(&world, root, 5.into(), 5.into(), 64, 64),
        None
    );
    assert_eq!(
        crate::input::event::hit_test::geometry_changes(&world),
        (false, false)
    );
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..16 {
            prepare_input_geometry(&mut world, root, &viewport).unwrap();
        }
    });
    assert_eq!(allocations, 0);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();

    assert_eq!(
        plan.rects,
        [Rect::new(0, 0, 10, 10), Rect::new(20, 0, 10, 10)]
    );
    assert_eq!(plan.bounding_rect(), Some(Rect::new(0, 0, 30, 10)));
    assert_eq!(
        world.resource::<LayoutSnapshot>().unwrap() as *const LayoutSnapshot,
        snapshot
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(0, 0, 10, 10)
    );
}

#[test]
fn sparse_dirty_regions_keep_bounded_flush_rects() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let children: Vec<_> = (0..5).map(|_| widget(&mut world, 10)).collect();
    world.insert(root, Children(children.clone()));
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    seed_prev_rects(&mut world, root, &viewport);

    world.insert(children[0], Dirty);
    world.insert(children[2], Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(
        plan.rects,
        [Rect::new(0, 0, 10, 10), Rect::new(20, 0, 10, 10)]
    );
    assert_eq!(plan.bounding_rect(), Some(Rect::new(0, 0, 30, 10)));

    for child in children {
        world.insert(child, Dirty);
    }
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    assert_eq!(plan.rects, [Rect::new(0, 0, 50, 10)]);
}

#[test]
fn previous_scroll_rect_scratch_reuses_capacity() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();
    world.insert(
        root,
        super::super::dirty::PaintedCoverage(crate::ui::dirty::PaintCoverage::solid(Rect::new(
            0, 0, 64, 10,
        ))),
    );

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.painted_damage.len(), 1);
    let scratch_ptr = snapshot.painted_damage.as_ptr();

    world.insert(root, Dirty);
    try_collect_dirty_regions_into(&mut world, root, &viewport, &mut plan).unwrap();
    let snapshot = world.resource::<LayoutSnapshot>().unwrap();
    assert_eq!(snapshot.painted_damage.len(), 1);
    assert_eq!(snapshot.painted_damage.as_ptr(), scratch_ptr);
}

#[test]
fn paint_only_visual_dirty_reuses_prepared_paint_and_skips_geometry_rebuild() {
    let mut app = crate::app::App::headless(64, 64);
    let root = app.spawn_root().id();
    let leaf = child(&mut app.world, root, None);
    app.world.get_mut::<Style>(leaf).unwrap().bg_color =
        Some(crate::types::Color::rgb(255, 0, 0).into());
    app.world.insert(leaf, crate::ui::HitTarget);
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let mut plan = DirtyRegions::default();

    try_collect_dirty_regions_into(&mut app.world, root, &viewport, &mut plan).unwrap();
    acknowledge_painted_frame(&mut app.world, root, &viewport);
    assert!(
        app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .seeded_geometry_revision
            .is_some()
    );

    let geom_rev_before = app
        .world
        .revision_group(crate::ecs::world::RevisionGroup::Geometry);
    // Warm the visual-dirty scratch vector once before checking steady-state zero allocation.
    app.world.invalidate_visual(leaf);
    try_collect_dirty_regions_into(&mut app.world, root, &viewport, &mut plan).unwrap();
    assert!(
        app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .paint_only_frame
    );
    assert_eq!(plan.rects, [Rect::new(0, 0, 20, 10)]);
    acknowledge_painted_frame(&mut app.world, root, &viewport);
    assert_eq!(
        app.world
            .revision_group(crate::ecs::world::RevisionGroup::Geometry),
        geom_rev_before
    );

    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            app.world.invalidate_visual(leaf);
            try_collect_dirty_regions_into(&mut app.world, root, &viewport, &mut plan).unwrap();
            assert!(
                app.world
                    .resource::<LayoutSnapshot>()
                    .unwrap()
                    .paint_only_frame
            );
            acknowledge_painted_frame(&mut app.world, root, &viewport);
        }),
        0
    );

    app.world.insert(
        leaf,
        crate::ui::widgets::transform::WidgetTransform(Transform::translate(
            Fixed::from_int(4),
            Fixed::ZERO,
        )),
    );
    app.world.invalidate_visual(leaf);
    assert_ne!(
        app.world
            .revision_group(crate::ecs::world::RevisionGroup::Geometry),
        geom_rev_before
    );
    try_collect_dirty_regions_into(&mut app.world, root, &viewport, &mut plan).unwrap();
    assert!(
        !app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .paint_only_frame
    );
}

#[test]
fn same_size_and_fixed_box_text_updates_stay_paint_only_and_match_full_render() {
    use crate::input::event::hit_test::geometry_revision;
    use crate::prelude::*;
    use crate::surface::FramebufferAccess;
    use crate::ui::ComputedRect;
    use crate::ui::property::{apply_to_world, prop};
    use crate::ui::widgets::Text;

    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (width: 160, height: 120, gap: 4) {
                Text ("46", id: "auto_fps", capacity: 16, font_size: 16)
                Text ("AB", id: "fixed_label", width: 80, height: 20, capacity: 32, font_size: 8)
                Text ("12", id: "fixed_w_auto_h", width: 40, capacity: 64, font_size: 8)
                View (id: "accent", width: 20, height: 10, bg_color: Color::rgb(10, 20, 30))
                Column (id: "hidden_page", width: 100, height: 20) {
                    View (id: "hidden_bar", width: 30, height: 6, bg_color: Color::rgb(0, 200, 0))
                }
            }
        };
    });
    let auto_fps = app.world.find_by_id("auto_fps").unwrap();
    let fixed_label = app.world.find_by_id("fixed_label").unwrap();
    let fixed_w_auto_h = app.world.find_by_id("fixed_w_auto_h").unwrap();
    let accent = app.world.find_by_id("accent").unwrap();
    let hidden_page = app.world.find_by_id("hidden_page").unwrap();
    let hidden_bar = app.world.find_by_id("hidden_bar").unwrap();
    apply_to_world::<prop::Visible>(&mut app.world, hidden_page, false);
    app.render().unwrap();

    let viewport = Viewport::new(160, 120, Fixed::ONE);
    let mut plan = DirtyRegions::default();
    let step_and_check_paint_only = |app: &mut App<_, _>, plan: &mut DirtyRegions| -> bool {
        try_collect_dirty_regions_into(&mut app.world, root, &viewport, plan).unwrap();
        let paint_only = app
            .world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .paint_only_frame;
        app.render_dirty().unwrap();
        paint_only
    };

    // Seed geometry tracking + hit-test geometry on the first dirty pass.
    app.world.invalidate_visual(accent);
    app.render_dirty().unwrap();

    // Warm one in-place paint-only text update before checking steady-state zero alloc & flat memory.
    apply_to_world::<prop::TextContent>(&mut app.world, auto_fps, "47".into());
    assert!(step_and_check_paint_only(&mut app, &mut plan));

    let hit_rev_before = geometry_revision(&app.world);
    let resident_before = app
        .world
        .resource::<Outputs<crate::text::TextGeometry>>()
        .unwrap()
        .storage()
        .layouts
        .resident_bytes();

    // 1. 50 consecutive same-width Auto text updates + hidden-branch Style.width + visual bg_color:
    //    stays PaintOnly, zero warm heap allocations, flat TextLayoutCache memory, no HitTest rebuild.
    let samples = ["44", "45", "46", "47", "48"];
    let owned: alloc::vec::Vec<alloc::string::String> = (0..50)
        .map(|i| alloc::string::String::from(samples[i % samples.len()]))
        .collect();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for (i, text) in owned.into_iter().enumerate() {
                apply_to_world::<prop::TextContent>(&mut app.world, auto_fps, text);
                apply_to_world::<prop::Width>(
                    &mut app.world,
                    hidden_bar,
                    Dimension::px(20 + (i as i32 % 40)),
                );
                apply_to_world::<prop::BackgroundColor>(
                    &mut app.world,
                    accent,
                    Color::rgb(10 + (i as u8 % 50), 20, 30).into(),
                );
                assert!(
                    step_and_check_paint_only(&mut app, &mut plan),
                    "iter {i} unexpectedly fell out of PaintOnly"
                );
            }
        }),
        0
    );
    assert_eq!(
        geometry_revision(&app.world),
        hit_rev_before,
        "HitTestGeometry should not rebuild on geometry-preserving text/visual/hidden-style updates"
    );
    assert_eq!(
        app.world
            .resource::<Outputs<crate::text::TextGeometry>>()
            .unwrap()
            .storage()
            .layouts
            .resident_bytes(),
        resident_before,
        "TextLayoutCache memory should stay flat across repeated in-place updates"
    );

    // Pixel-exact verification against a full invalidated render.
    fn assert_matches_full<
        S: crate::surface::Surface + FramebufferAccess,
        R: crate::render::RendererFactory<S>,
    >(
        app: &mut App<S, R>,
        accent: Entity,
        label: &str,
    ) {
        let dirty_pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        let full_pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        assert_eq!(dirty_pixels, full_pixels, "pixel mismatch after {label}");
        // Re-seed after invalidated full render.
        app.world.invalidate_visual(accent);
        app.render_dirty().unwrap();
    }
    assert_matches_full(&mut app, accent, "same-width auto text");

    // 2. Fixed-box (Px x Px) text changing to a much wider string still stays PaintOnly.
    apply_to_world::<prop::TextContent>(&mut app.world, fixed_label, "WIDER TEXT".into());
    assert!(step_and_check_paint_only(&mut app, &mut plan));
    assert_matches_full(&mut app, accent, "fixed-box text");

    // Switching fixed_label from Px to Auto must cleanly re-measure "WIDER TEXT" (no stale width).
    apply_to_world::<prop::Width>(&mut app.world, fixed_label, Dimension::Auto);
    assert!(!step_and_check_paint_only(&mut app, &mut plan));
    assert_eq!(
        app.world.get::<ComputedRect>(fixed_label).unwrap().0.w,
        Fixed::from_int(80)
    );
    assert_matches_full(&mut app, accent, "fixed-to-auto width");

    // 3. Fixed-width Auto-height text: same line count stays PaintOnly; wrapping falls back cleanly.
    apply_to_world::<prop::TextContent>(&mut app.world, fixed_w_auto_h, "99".into());
    assert!(step_and_check_paint_only(&mut app, &mut plan));
    let h_before = app.world.get::<ComputedRect>(fixed_w_auto_h).unwrap().0.h;
    apply_to_world::<prop::TextContent>(
        &mut app.world,
        fixed_w_auto_h,
        "one two three four five six".into(),
    );
    assert!(!step_and_check_paint_only(&mut app, &mut plan));
    assert!(app.world.get::<ComputedRect>(fixed_w_auto_h).unwrap().0.h > h_before);
    assert_matches_full(&mut app, accent, "wrapped fixed-w auto-h text");

    // 4. Auto text growing wider falls back to full layout and updates ComputedRect.
    let w_before = app.world.get::<ComputedRect>(auto_fps).unwrap().0.w;
    apply_to_world::<prop::TextContent>(&mut app.world, auto_fps, "1234".into());
    assert!(!step_and_check_paint_only(&mut app, &mut plan));
    assert!(app.world.get::<ComputedRect>(auto_fps).unwrap().0.w > w_before);
    assert_matches_full(&mut app, accent, "wider auto text");

    // 5. Revealing the hidden branch picks up its updated Style.width cleanly.
    apply_to_world::<prop::Visible>(&mut app.world, hidden_page, true);
    app.render_dirty().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(hidden_bar).unwrap().0.w,
        Fixed::from_int(20 + (49 % 40))
    );
    assert!(app.world.get::<Text>(auto_fps).is_some());
}

#[test]
fn fixed_box_leaf_resize_and_mixed_text_stay_paint_only_with_zero_allocs_and_no_shrink_ghosts() {
    use crate::surface::FramebufferAccess;
    use crate::ui::ComputedRect;
    use crate::ui::layout::FlexDirection;
    use crate::ui::property::{apply_to_world, prop};
    use crate::ui::widgets::Text;

    let mut app = crate::app::App::headless(160, 80);
    let root = app.spawn_root().id();
    let track_color = crate::types::Color::rgb(30, 34, 42);
    let fill_color = crate::types::Color::rgb(64, 180, 240);
    let sibling_color = crate::types::Color::rgb(200, 120, 40);

    let panel = child(&mut app.world, root, None);
    {
        let s = app.world.get_mut::<Style>(panel).unwrap();
        s.layout.direction = FlexDirection::Column;
        s.layout.width = Dimension::px(140);
        s.layout.height = Dimension::px(70);
    }

    let track = child(&mut app.world, panel, None);
    {
        let s = app.world.get_mut::<Style>(track).unwrap();
        s.layout.width = Dimension::px(120);
        s.layout.height = Dimension::px(10);
        s.bg_color = Some(track_color.into());
    }
    let fill = child(&mut app.world, track, None);
    {
        let s = app.world.get_mut::<Style>(fill).unwrap();
        s.layout.width = Dimension::px(40);
        s.layout.height = Dimension::px(10);
        s.bg_color = Some(fill_color.into());
    }

    let label = child(&mut app.world, panel, None);
    app.world
        .insert(label, Text::new("10").with_capacity(8).unwrap());
    app.world.get_mut::<Style>(label).unwrap().font_size = crate::ui::FontSize::pixels(8);

    let row = child(&mut app.world, panel, None);
    {
        let s = app.world.get_mut::<Style>(row).unwrap();
        s.layout.direction = FlexDirection::Row;
        s.layout.width = Dimension::px(120);
        s.layout.height = Dimension::px(12);
    }
    let first_sib = child(&mut app.world, row, None);
    {
        let s = app.world.get_mut::<Style>(first_sib).unwrap();
        s.layout.width = Dimension::px(30);
        s.layout.height = Dimension::px(12);
        s.bg_color = Some(sibling_color.into());
    }
    let second_sib = child(&mut app.world, row, None);
    {
        let s = app.world.get_mut::<Style>(second_sib).unwrap();
        s.layout.width = Dimension::px(30);
        s.layout.height = Dimension::px(12);
        s.bg_color = Some(fill_color.into());
    }

    app.render().unwrap();
    // Warm PaintOnly scratch once before checking zero steady-state allocations.
    apply_to_world::<prop::Width>(&mut app.world, fill, Dimension::px(60));
    app.render_dirty().unwrap();

    // 1. Mixed frame: grow progress fill AND update same-width text in one PaintOnly pass.
    apply_to_world::<prop::Width>(&mut app.world, fill, Dimension::px(108));
    app.world
        .get_mut::<Text>(label)
        .unwrap()
        .try_set_str("20")
        .unwrap();
    app.world.invalidate(label);
    let grow_allocs = crate::test_support::tracked_allocations(|| app.render_dirty().unwrap());
    assert_eq!(grow_allocs, 0);
    assert_eq!(
        app.world.get::<ComputedRect>(fill).unwrap().0.w,
        Fixed::from_int(108)
    );
    let grown_pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(
        app.backend.framebuffer().read_pixels().unwrap().bytes(),
        grown_pixels.as_slice(),
        "growing fixed-box leaf + same-width text must match full render"
    );

    // 2. Shrink progress fill (108 -> 24): zero allocations, no ghost pixels in [24..108).
    apply_to_world::<prop::Width>(&mut app.world, fill, Dimension::px(24));
    let shrink_allocs = crate::test_support::tracked_allocations(|| app.render_dirty().unwrap());
    assert_eq!(shrink_allocs, 0);
    assert_eq!(
        app.world.get::<ComputedRect>(fill).unwrap().0.w,
        Fixed::from_int(24)
    );
    let shrunk_pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(
        app.backend.framebuffer().read_pixels().unwrap().bytes(),
        shrunk_pixels.as_slice(),
        "shrinking fixed-box leaf must clear vacated track pixels with zero ghosts"
    );

    // 3. Resizing an earlier sibling in a Row falls back safely and shifts the later sibling.
    apply_to_world::<prop::Width>(&mut app.world, first_sib, Dimension::px(50));
    app.render_dirty().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(second_sib).unwrap().0.x,
        app.world.get::<ComputedRect>(first_sib).unwrap().0.x + Fixed::from_int(50)
    );
}
