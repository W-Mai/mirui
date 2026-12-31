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
                    &stable.safe_area,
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
            snapshot.inputs.logical_w,
            snapshot.inputs.logical_h,
            &mut snapshot.layout_tree,
            &mut snapshot.safe_area,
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
        .inputs
        .maintenance_revisions;

    app.world.get_mut::<Style>(input).unwrap();
    app.world.get_mut::<Children>(root).unwrap();
    app.world.insert(input, Placeholder::new("Too long"));
    app.world.invalidate(input);
    for _ in 0..2 {
        assert!(matches!(app.render_dirty(), Err(RenderError::TextLayout)));
        let snapshot = app.world.resource::<LayoutSnapshot>().unwrap();
        assert!(!snapshot.maintenance_current(&app.world));
        assert_eq!(snapshot.inputs.maintenance_revisions, revisions);
    }
    app.world.insert(input, Placeholder::new("A"));
    app.render_dirty().unwrap();
    let snapshot = app.world.resource::<LayoutSnapshot>().unwrap();
    assert!(snapshot.maintenance_current(&app.world));
    assert_ne!(snapshot.inputs.maintenance_revisions, revisions);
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
fn safe_area_is_minimum_root_padding_by_default() {
    let mut world = World::new();
    let root = widget(&mut world, 64);
    let child = widget(&mut world, 10);
    world.insert(root, Children(vec![child]));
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
    world.insert(root, super::super::SafeAreaPadding::all().additive());
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(15, 11, 10, 10)
    );

    // On default root (no IgnoreSafeArea), SafeAreaPadding::top().additive() upgrades top to
    // Additive (4+7=11) while left keeps built-in default Minimum (max(4,11)=11).
    *world
        .get_mut::<super::super::SafeAreaPadding>(root)
        .unwrap() = super::super::SafeAreaPadding::top().additive();
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(11, 11, 10, 10)
    );

    // With IgnoreSafeArea::all() on root, only edges enabled in SafeAreaPadding are padded:
    // left drops back to authored 4, top stays 4+7=11.
    world.insert(root, super::super::IgnoreSafeArea::all());
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(4, 11, 10, 10)
    );

    // Mutate to horizontal() Minimum mode: left = max(4, 11) = 11, top = authored 4.
    *world
        .get_mut::<super::super::SafeAreaPadding>(root)
        .unwrap() = super::super::SafeAreaPadding::horizontal().minimum();
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(11, 4, 10, 10)
    );

    // left / right / with_mode ergonomics.
    let left_add =
        super::super::SafeAreaPadding::left().with_mode(super::super::SafeAreaMode::Additive);
    assert_eq!(
        left_add,
        super::super::SafeAreaPadding {
            mode: super::super::SafeAreaMode::Additive,
            top: false,
            right: false,
            bottom: false,
            left: true,
        }
    );
    *world
        .get_mut::<super::super::SafeAreaPadding>(root)
        .unwrap() = left_add;
    try_update_layout(&mut world, root, &Viewport::new(80, 80, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(child).unwrap().0,
        Rect::new(15, 4, 10, 10)
    );

    let right_min =
        super::super::SafeAreaPadding::right().with_mode(super::super::SafeAreaMode::Minimum);
    assert_eq!(
        right_min,
        super::super::SafeAreaPadding {
            mode: super::super::SafeAreaMode::Minimum,
            top: false,
            right: true,
            bottom: false,
            left: false,
        }
    );
    *world
        .get_mut::<super::super::SafeAreaPadding>(root)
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
            DisplayInfo::new(64, 64, Fixed::ONE, ColorFormat::RGBA8888)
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
        .safe_area_padding(super::super::SafeAreaPadding::top().additive())
        .id();
    assert_eq!(
        *app.world
            .get::<super::super::SafeAreaPadding>(root)
            .unwrap(),
        super::super::SafeAreaPadding::top().additive()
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
fn safe_area_deduplicates_nested_padding_expands_abutting_ignore_and_reverts_on_removal() {
    let mut world = World::new();
    let full_box = |w: &mut World, dir: crate::ui::layout::FlexDirection| {
        let e = w.spawn_empty();
        w.insert(e, Widget::default());
        w.insert(
            e,
            Style {
                layout: crate::ui::layout::LayoutStyle {
                    direction: dir,
                    width: Dimension::FULL,
                    height: Dimension::FULL,
                    align: crate::ui::layout::AlignItems::Stretch,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        e
    };

    // root (240x240, built-in safe area) -> stack -> { bg [IgnoreSafeArea::all()], hud [SafeAreaPadding::all()] -> inner }
    let root = full_box(&mut world, crate::ui::layout::FlexDirection::Stack);
    let stack = full_box(&mut world, crate::ui::layout::FlexDirection::Stack);
    let bg = full_box(&mut world, crate::ui::layout::FlexDirection::Stack);
    let hud = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    let inner = widget(&mut world, 20);
    world.insert(root, Children(vec![stack]));
    world.insert(stack, Children(vec![bg, hud]));
    world.insert(hud, Children(vec![inner]));
    world.insert(bg, super::super::IgnoreSafeArea::all());
    world.insert(hud, super::super::SafeAreaPadding::all());
    world.insert_resource(crate::surface::SafeAreaSignal::new(
        crate::surface::SafeAreaInsets::uniform(Fixed::from_int(12)),
    ));

    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();

    // 1. Background breaks out to full physical viewport (0, 0, 240, 240).
    assert_eq!(
        world.get::<super::super::ComputedRect>(bg).unwrap().0,
        Rect::new(0, 0, 240, 240)
    );
    // 2. Sibling HUD stays inside safe area (12, 12, 216, 216).
    assert_eq!(
        world.get::<super::super::ComputedRect>(hud).unwrap().0,
        Rect::new(12, 12, 216, 216)
    );
    // 3. Redundant SafeAreaPadding on HUD does NOT double-pad inner (stays at x=12, y=12, NOT 24).
    assert_eq!(
        world.get::<super::super::ComputedRect>(inner).unwrap().0,
        Rect::new(12, 12, 20, 10)
    );

    // 4. Regression for P0-2: removing IgnoreSafeArea WITHOUT changing Children must collapse
    //    `bg` back into the safe area (12, 12, 216, 216), never sticking at (0, 0, 240, 240).
    world.remove::<super::super::IgnoreSafeArea>(bg);
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(bg).unwrap().0,
        Rect::new(12, 12, 216, 216)
    );
    world.insert(bg, super::super::IgnoreSafeArea::all());

    // 5. Full-bleed container with BOTH IgnoreSafeArea + SafeAreaPadding paints full 240x240
    //    while keeping its children safely padded at (12, 12).
    let leaf = widget(&mut world, 16);
    world.insert(bg, Children(vec![leaf]));
    world.insert(bg, super::super::SafeAreaPadding::all());
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(bg).unwrap().0,
        Rect::new(0, 0, 240, 240)
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(leaf).unwrap().0,
        Rect::new(12, 12, 16, 10)
    );

    // 6. Selective re-opt-in: container with IgnoreSafeArea::all() restores insets for descendants,
    //    so child with SafeAreaPadding::top() consumes only the top edge (y=12, x=0).
    world.remove::<super::super::SafeAreaPadding>(bg);
    let header = full_box(&mut world, crate::ui::layout::FlexDirection::Row);
    world.get_mut::<Style>(header).unwrap().layout.height = Dimension::px(30);
    let label = widget(&mut world, 10);
    world.insert(bg, Children(vec![header]));
    world.insert(header, Children(vec![label]));
    world.insert(header, super::super::SafeAreaPadding::top());
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(header).unwrap().0,
        Rect::new(0, 0, 240, 30)
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(label).unwrap().0,
        Rect::new(0, 12, 10, 10)
    );

    // 7. Regression for P1-1: non-abutting edges of IgnoreSafeArea NEVER receive phantom padding.
    //    A 36px top navbar inside safe `root` abuts top/left/right (expands to (0,0,240,48))
    //    but NOT bottom (48 < 228), so its child aligned to FlexEnd sits flush at bottom y=48 (NOT 36)!
    let navbar = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    world.get_mut::<Style>(navbar).unwrap().layout.height = Dimension::px(36);
    world.get_mut::<Style>(navbar).unwrap().layout.justify =
        crate::ui::layout::JustifyContent::FlexEnd;
    let nav_bottom = widget(&mut world, 20);
    world.insert(navbar, Children(vec![nav_bottom]));
    world.insert(navbar, super::super::IgnoreSafeArea::all());
    world.insert(navbar, super::super::SafeAreaPadding::all());
    world.insert(stack, Children(vec![navbar]));
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        world.get::<super::super::ComputedRect>(navbar).unwrap().0,
        Rect::new(0, 0, 240, 48)
    );
    // Child height=10 anchored at bottom of 48px navbar -> y=38 (0 bottom padding, NOT 26!).
    assert_eq!(
        world
            .get::<super::super::ComputedRect>(nav_bottom)
            .unwrap()
            .0,
        Rect::new(12, 38, 20, 10)
    );

    // 8. Regression for P1-NEW-1: Auto-sized container carrying BOTH [IgnoreSafeArea, SafeAreaPadding]
    //    must NEVER double-count its expanded top inset on re-measure and must NOT push following
    //    Column siblings down by a phantom 12px.
    let col = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    let auto_nav = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    world.get_mut::<Style>(auto_nav).unwrap().layout.height = Dimension::Auto;
    let nav_title = widget(&mut world, 80);
    world.get_mut::<Style>(nav_title).unwrap().layout.height = Dimension::px(20);
    let sibling = widget(&mut world, 80);
    world.get_mut::<Style>(sibling).unwrap().layout.height = Dimension::px(16);
    world.insert(auto_nav, Children(vec![nav_title]));
    world.insert(auto_nav, super::super::IgnoreSafeArea::all());
    world.insert(auto_nav, super::super::SafeAreaPadding::all());
    world.insert(col, Children(vec![auto_nav, sibling]));
    world.insert(root, Children(vec![col]));
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    // Auto navbar: content=20px at y=12..32 + 12px top bleed -> (0, 0, 240, 32), NOT h=44!
    assert_eq!(
        world.get::<super::super::ComputedRect>(auto_nav).unwrap().0,
        Rect::new(0, 0, 240, 32)
    );
    // Title sits at safe (12, 12, 80, 20) flush with bottom of auto_nav (y=32).
    assert_eq!(
        world
            .get::<super::super::ComputedRect>(nav_title)
            .unwrap()
            .0,
        Rect::new(12, 12, 80, 20)
    );
    // Following sibling sits flush at y=32 (NOT y=44!).
    assert_eq!(
        world.get::<super::super::ComputedRect>(sibling).unwrap().0,
        Rect::new(12, 32, 80, 16)
    );

    // 9. Nested Auto-height SafeAreaPadding child inside IgnoreSafeArea container DOES re-measure
    //    to include the ancestor-restored top inset (12 + 10 = 22) and pushes its own sibling to y=22.
    let full_col = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    world.insert(full_col, super::super::IgnoreSafeArea::all());
    let inner_hdr = full_box(&mut world, crate::ui::layout::FlexDirection::Column);
    world.get_mut::<Style>(inner_hdr).unwrap().layout.height = Dimension::Auto;
    world.insert(inner_hdr, super::super::SafeAreaPadding::top());
    let hdr_lbl = widget(&mut world, 40);
    let body = widget(&mut world, 40);
    world.insert(inner_hdr, Children(vec![hdr_lbl]));
    world.insert(full_col, Children(vec![inner_hdr, body]));
    world.insert(root, Children(vec![full_col]));
    try_update_layout(&mut world, root, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        world
            .get::<super::super::ComputedRect>(inner_hdr)
            .unwrap()
            .0,
        Rect::new(0, 0, 240, 22)
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(hdr_lbl).unwrap().0,
        Rect::new(0, 12, 40, 10)
    );
    assert_eq!(
        world.get::<super::super::ComputedRect>(body).unwrap().0,
        Rect::new(0, 22, 40, 10)
    );
}

#[derive(Default)]
struct SeenScreenRadius(Option<(Fixed, Fixed)>);

#[crate::event]
fn record_screen_radius(
    ev: event!(crate::input::event::lifecycle::ScreenRadiusChanged),
    seen: res!(mut SeenScreenRadius),
) {
    seen.0 = Some((ev.old, ev.new));
}

#[test]
fn concentric_radius_tracks_screen_radius_clamping_removal_parent_updates_and_3d() {
    use crate::app::App;
    use crate::input::event::lifecycle::ScreenRadiusChanged;
    use crate::prelude::Event;
    use crate::render::RenderError;
    use crate::render::factory::{DefaultRenderer, SwRendererFactory};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::surface::{
        DisplayInfo, FramebufferAccess, InputEvent, SafeAreaInsets, SafeAreaSignal,
        ScreenRadiusSignal, Surface,
    };
    use crate::types::{Color, PhysicalRect, Transform3D};
    use crate::ui::{ConcentricRadius, effective_border_radius};
    use alloc::rc::Rc;
    use core::cell::Cell;

    // Pure-Fixed corner-radius inset bound: 240x240 R=28 -> ~8.20px.
    let auto_safe = SafeAreaInsets::inscribed_in(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(28),
    );
    assert!(auto_safe.top >= Fixed::from_int(8) && auto_safe.top <= Fixed::from_int(9));
    assert_eq!(
        SafeAreaInsets::inscribed_in(Fixed::from_int(240), Fixed::from_int(240), Fixed::ZERO),
        SafeAreaInsets::ZERO
    );

    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(
        root,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                direction: crate::ui::layout::FlexDirection::Stack,
                width: Dimension::FULL,
                height: Dimension::FULL,
                align: crate::ui::layout::AlignItems::Stretch,
                ..Default::default()
            },
            ..Default::default()
        },
    );

    let card = world.spawn_empty();
    world.insert(card, Widget::default());
    world.insert(
        card,
        Style {
            border_radius: Fixed::from_int(3),
            layout: crate::ui::layout::LayoutStyle {
                direction: crate::ui::layout::FlexDirection::Column,
                width: Dimension::FULL,
                height: Dimension::FULL,
                padding: crate::ui::layout::Padding::all(4),
                justify: crate::ui::layout::JustifyContent::SpaceBetween,
                align: crate::ui::layout::AlignItems::Stretch,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(card, ConcentricRadius::minimum(Fixed::from_int(6)));

    let inner_btn = world.spawn_empty();
    world.insert(inner_btn, Widget::default());
    world.insert(
        inner_btn,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::FULL,
                height: Dimension::px(36),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(
        inner_btn,
        ConcentricRadius::clamped(Fixed::from_int(4), Fixed::from_int(10)),
    );

    let thin_pill = world.spawn_empty();
    world.insert(thin_pill, Widget::default());
    world.insert(
        thin_pill,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::FULL,
                height: Dimension::px(12),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(thin_pill, ConcentricRadius::new());

    let center_chip = world.spawn_empty();
    world.insert(center_chip, Widget::default());
    world.insert(
        center_chip,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                position: crate::ui::layout::Position::Absolute,
                left: Dimension::px(80),
                top: Dimension::px(80),
                width: Dimension::px(40),
                height: Dimension::px(24),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(center_chip, ConcentricRadius::minimum(Fixed::from_int(6)));

    world.insert(root, Children(vec![card]));
    world.insert(card, Children(vec![inner_btn, thin_pill, center_chip]));
    world.insert_resource(SafeAreaSignal::new(SafeAreaInsets::uniform(
        Fixed::from_int(12),
    )));
    world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(28)));

    let viewport = Viewport::new(240, 240, Fixed::ONE);
    try_update_layout(&mut world, root, &viewport).unwrap();

    // Card inset 12px from R28 display -> concentric radius = 28 - 12 = 16.
    assert_eq!(
        effective_border_radius(&world, card, world.get::<Style>(card).unwrap()),
        Fixed::from_int(16)
    );
    // Inner button inset 4px inside R16 card -> 16 - 4 = 12, clamped to max_radius = 10.
    assert_eq!(
        effective_border_radius(&world, inner_btn, world.get::<Style>(inner_btn).unwrap()),
        Fixed::from_int(10)
    );
    // Thin 12px-tall strip -> clamped to half_min_dim = 6.
    assert_eq!(
        effective_border_radius(&world, thin_pill, world.get::<Style>(thin_pill).unwrap()),
        Fixed::from_int(6)
    );
    // Small centered chip far from R16 corners -> falls back to min_radius = 6.
    assert_eq!(
        effective_border_radius(
            &world,
            center_chip,
            world.get::<Style>(center_chip).unwrap()
        ),
        Fixed::from_int(6)
    );

    // Regression for P1-4: ScreenRadiusSignal change automatically invalidates LayoutSnapshot
    // WITHOUT any manual `snapshot.invalidate()` call!
    world
        .resource::<ScreenRadiusSignal>()
        .unwrap()
        .publish(Fixed::ZERO);
    try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        effective_border_radius(&world, card, world.get::<Style>(card).unwrap()),
        Fixed::from_int(6)
    );

    // Regression for P0-3 & P1-4: removing ConcentricRadius on `card` clears ComputedBorderRadius
    // back to authored `style.border_radius = 3`, AND visual-only mutation of `card`'s authored
    // `Style.border_radius` to 18 propagates to `inner_btn` via `collect_dirty_regions`!
    world.remove::<ConcentricRadius>(card);
    super::collect_dirty_regions(&mut world, root, &viewport).unwrap();
    assert_eq!(
        effective_border_radius(&world, card, world.get::<Style>(card).unwrap()),
        Fixed::from_int(3)
    );
    // Visual-only mutation on parent card (`border_radius: 3 -> 18`, VisualDirty only, no Dirty).
    world.get_mut::<Style>(card).unwrap().border_radius = Fixed::from_int(18);
    world.invalidate_visual(card);
    super::collect_dirty_regions(&mut world, root, &viewport).unwrap();
    // `inner_btn` (inset 4px inside card's R18) updates from min=4 -> clamped(18-4=14, max=10) = 10!
    assert_eq!(
        effective_border_radius(&world, inner_btn, world.get::<Style>(inner_btn).unwrap()),
        Fixed::from_int(10)
    );

    // Regression for P0-1 & P1-4: App-driven `ScreenRadiusChanged` + 3D transform (`render_views_3d`)
    // uses `ComputedBorderRadius` (rounding corner pixel away from solid fill).
    struct DynamicRadiusSurface {
        buf: alloc::vec::Vec<u8>,
        radius: Rc<Cell<Fixed>>,
    }
    impl DefaultRenderer for DynamicRadiusSurface {
        type Factory = SwRendererFactory;
        fn default_renderer(&self) -> Self::Factory {
            SwRendererFactory::platform_default()
        }
    }
    impl Surface for DynamicRadiusSurface {
        fn display_info(&self) -> DisplayInfo {
            DisplayInfo::new(64, 64, Fixed::ONE, ColorFormat::RGBA8888)
        }
        fn screen_radius(&self) -> Fixed {
            self.radius.get()
        }
        fn flush(&mut self, _: PhysicalRect) -> Result<(), RenderError> {
            Ok(())
        }
        fn poll_event(&mut self) -> Option<InputEvent> {
            None
        }
    }
    impl FramebufferAccess for DynamicRadiusSurface {
        fn framebuffer(&mut self) -> Texture<'_> {
            Texture::new(&mut self.buf, 64, 64, ColorFormat::RGBA8888).unwrap()
        }
    }

    let radius_cell = Rc::new(Cell::new(Fixed::from_int(24)));
    let surface = DynamicRadiusSurface {
        buf: alloc::vec![0u8; 64 * 64 * 4],
        radius: radius_cell.clone(),
    };
    let mut app = App::builder(surface).manual_clock().build();
    app.add_resource(SeenScreenRadius::default());
    app.on_event(ScreenRadiusChanged::EVENT, record_screen_radius::callback());
    let app_root = app
        .spawn_root()
        .bg_color(Color::rgb(0, 0, 0))
        .ignore_safe_area()
        .id();
    let box3d = app.world.spawn_empty();
    app.world.insert(box3d, Widget::default());
    app.world.insert(
        box3d,
        Style {
            bg_color: Some(Color::rgb(255, 0, 0).into()),
            border_radius: Fixed::ZERO,
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::FULL,
                height: Dimension::FULL,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    app.world.insert(box3d, ConcentricRadius::new());
    // Non-identity perspective homography exercises `render_views_3d`; top-left corner projects
    // to ~(4.4, 4.4), so screen pixel (6, 6) lies inside the sharp quad (~1.9, ~1.9 local)
    // yet strictly outside the R=24 concentric corner arc.
    app.world.insert(
        box3d,
        crate::ui::widgets::WidgetTransform3D(Transform3D::perspective(Fixed::from_int(400))),
    );
    app.world.insert(app_root, Children(vec![box3d]));
    app.step();

    let probe = (6 * 64 + 6) * 4;
    let fb = app.backend.framebuffer();
    let pixels = fb.read_pixels().unwrap();
    let px = pixels.bytes();
    assert_eq!(
        &px[probe..probe + 4],
        &[0, 0, 0, 255],
        "render_views_3d must apply ComputedBorderRadius on concentric 3D widget"
    );
    // Center pixel (32, 32) is red!
    let center = (32 * 64 + 32) * 4;
    assert_eq!(&px[center..center + 3], &[255, 0, 0]);

    // Updating Surface::screen_radius emits ScreenRadiusChanged and updates ScreenRadiusSignal.
    radius_cell.set(Fixed::ZERO);
    app.step();
    assert_eq!(
        app.world.resource::<SeenScreenRadius>().unwrap().0,
        Some((Fixed::from_int(24), Fixed::ZERO))
    );
    let fb2 = app.backend.framebuffer();
    let pixels2 = fb2.read_pixels().unwrap();
    let px2 = pixels2.bytes();
    assert_eq!(
        &px2[probe..probe + 3],
        &[255, 0, 0],
        "pixel (6,6) turns solid red inside sharp 3D quad when screen_radius drops to 0"
    );
}

#[test]
fn follow_contour_fits_circle_runways_scroll_concentric_notch_and_flat_displays() {
    use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::surface::framebuf::FramebufSurface;
    use crate::surface::{
        DisplayContour, SafeAreaInsets, SafeAreaSignal, ScreenRadiusSignal, Surface,
    };
    use crate::ui::{ConcentricRadius, FollowContour, effective_border_radius};

    // 1. FramebufSurface auto-derives inscribed safe area from screen_radius when override is omitted.
    let auto_surf = FramebufSurface::builder(200, 360, |_, _| {})
        .screen_radius(Fixed::from_int(100))
        .build();
    let expected_vrun = DisplayContour::new(
        Fixed::from_int(200),
        Fixed::from_int(360),
        Fixed::from_int(100),
    )
    .inscribed_safe_area();
    assert_eq!(auto_surf.safe_area_insets(), expected_vrun);
    let override_surf = FramebufSurface::builder(200, 360, |_, _| {})
        .screen_radius(Fixed::from_int(100))
        .safe_area_insets(SafeAreaInsets::uniform(Fixed::from_int(20)))
        .build();
    assert_eq!(
        override_surf.safe_area_insets(),
        SafeAreaInsets::uniform(Fixed::from_int(20))
    );

    let spawn_box =
        |world: &mut World, dir: crate::ui::layout::FlexDirection, w: Dimension, h: Dimension| {
            let e = world.spawn_empty();
            world.insert(e, Widget::default());
            world.insert(
                e,
                Style {
                    layout: crate::ui::layout::LayoutStyle {
                        direction: dir,
                        width: w,
                        height: h,
                        align: crate::ui::layout::AlignItems::Center,
                        shrink: Fixed::ZERO,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            e
        };

    // 2. Pure circle (240x240, R=120): auto-releases corner safe area, places narrow header at
    //    cap_inset_y (< 14px vs 35px blind safe area), narrows sharp cards vs wider concentric pills.
    let mut world = World::new();
    let root = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    world.get_mut::<Style>(root).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let col = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    world.get_mut::<Style>(col).unwrap().layout.row_gap = Dimension::px(6);
    world.insert(col, FollowContour::with_margin(Fixed::from_int(6)));

    let clock = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::px(64),
        Dimension::px(18),
    );
    let sharp_top = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(36),
    );
    let equator = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    let pill_bot = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(36),
    );
    world.insert(pill_bot, ConcentricRadius::minimum(Fixed::from_int(8)));
    world.insert(col, Children(vec![clock, sharp_top, equator, pill_bot]));
    world.insert(root, Children(vec![col]));

    let circle = DisplayContour::new(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(120),
    );
    world.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));

    let vp240 = Viewport::new(240, 240, Fixed::ONE);
    try_update_layout(&mut world, root, &vp240).unwrap();

    let col_r = world.get::<super::super::ComputedRect>(col).unwrap().0;
    assert_eq!(col_r, Rect::new(0, 0, 240, 240));

    let clock_r = world.get::<super::super::ComputedRect>(clock).unwrap().0;
    assert!(
        clock_r.y > Fixed::from_int(9) && clock_r.y < Fixed::from_int(13),
        "narrow header should sit at cap clearance, got y={:?}",
        clock_r.y
    );
    assert_eq!(clock_r.w, Fixed::from_int(64));

    let sharp_r = world
        .get::<super::super::ComputedRect>(sharp_top)
        .unwrap()
        .0;
    let eq_r = world.get::<super::super::ComputedRect>(equator).unwrap().0;
    let pill_r = world.get::<super::super::ComputedRect>(pill_bot).unwrap().0;
    assert!(
        eq_r.w > Fixed::from_int(210),
        "equator card must widen past inscribed rect (170px), got {:?}",
        eq_r.w
    );
    assert!(
        sharp_r.w < eq_r.w,
        "top-arc sharp card ({:?}) must narrow relative to equator ({:?})",
        sharp_r.w,
        eq_r.w
    );
    assert!(
        effective_border_radius(&world, pill_bot, world.get::<Style>(pill_bot).unwrap())
            == Fixed::from_int(18),
        "36px-tall concentric pill resolves to half-height radius 18"
    );
    // Compare sharp vs concentric pill at the exact same vertical band: swap ConcentricRadius on sharp_top.
    world.insert(sharp_top, ConcentricRadius::minimum(Fixed::from_int(8)));
    try_update_layout(&mut world, root, &vp240).unwrap();
    let sharp_as_pill_r = world
        .get::<super::super::ComputedRect>(sharp_top)
        .unwrap()
        .0;
    assert!(
        sharp_as_pill_r.w > sharp_r.w + Fixed::from_int(10),
        "concentric pill ({:?}) must fit wider than sharp box ({:?}) at same top band",
        sharp_as_pill_r.w,
        sharp_r.w
    );
    assert!(pill_r.w > Fixed::ZERO);

    // 3. Scrollable FollowContour recomputes chord widths automatically when ScrollOffset mutates
    //    and disables framebuffer scroll-blit reuse.
    let mut scroll_world = World::new();
    let sroot = spawn_box(
        &mut scroll_world,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    scroll_world.get_mut::<Style>(sroot).unwrap().layout.align =
        crate::ui::layout::AlignItems::Stretch;
    let scroller = spawn_box(
        &mut scroll_world,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    scroll_world
        .get_mut::<Style>(scroller)
        .unwrap()
        .layout
        .row_gap = Dimension::px(6);
    scroll_world.insert(
        scroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            ..Default::default()
        },
    );
    scroll_world.insert(scroller, ScrollOffset::default());
    scroll_world.insert(scroller, FollowContour::with_margin(Fixed::from_int(6)));
    let mut cards = alloc::vec::Vec::new();
    for _ in 0..6 {
        cards.push(spawn_box(
            &mut scroll_world,
            crate::ui::layout::FlexDirection::Row,
            Dimension::FULL,
            Dimension::px(42),
        ));
    }
    scroll_world.insert(scroller, Children(cards.clone()));
    scroll_world.insert(sroot, Children(vec![scroller]));
    scroll_world.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    scroll_world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));

    super::collect_dirty_regions(&mut scroll_world, sroot, &vp240).unwrap();
    super::seed_prev_rects(&mut scroll_world, sroot, &vp240);
    assert!(
        !scroll_world
            .get::<super::scroll::PaintedScroll>(scroller)
            .unwrap()
            .reusable,
        "contour scroller must disable framebuffer blit reuse"
    );
    let c2_before = scroll_world
        .get::<super::super::ComputedRect>(cards[2])
        .unwrap()
        .0
        .w;
    let c4_before = scroll_world
        .get::<super::super::ComputedRect>(cards[4])
        .unwrap()
        .0
        .w;
    assert!(c2_before > c4_before);

    // Mutate ScrollOffset only (no Dirty marker) so card[2] moves to top arc and card[4] enters equator.
    scroll_world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(96);
    super::collect_dirty_regions(&mut scroll_world, sroot, &vp240).unwrap();
    let c2_after = scroll_world
        .get::<super::super::ComputedRect>(cards[2])
        .unwrap()
        .0
        .w;
    let c4_after = scroll_world
        .get::<super::super::ComputedRect>(cards[4])
        .unwrap()
        .0
        .w;
    assert!(
        c4_after > c2_after && c4_after > c4_before + Fixed::from_int(40),
        "scrolling into equator must widen card[4] ({c4_before:?} -> {c4_after:?}) past card[2] ({c2_after:?})"
    );

    // 4. Horizontal runway (360x180, R=90) Row fits vertical chords symmetrically.
    let mut hworld = World::new();
    let hroot = spawn_box(
        &mut hworld,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    hworld.get_mut::<Style>(hroot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let hrow = spawn_box(
        &mut hworld,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::FULL,
    );
    hworld.get_mut::<Style>(hrow).unwrap().layout.justify =
        crate::ui::layout::JustifyContent::SpaceBetween;
    hworld.insert(hrow, FollowContour::with_margin(Fixed::from_int(6)));
    let left_item = spawn_box(
        &mut hworld,
        crate::ui::layout::FlexDirection::Column,
        Dimension::px(40),
        Dimension::FULL,
    );
    let mid_item = spawn_box(
        &mut hworld,
        crate::ui::layout::FlexDirection::Column,
        Dimension::px(80),
        Dimension::FULL,
    );
    let right_item = spawn_box(
        &mut hworld,
        crate::ui::layout::FlexDirection::Column,
        Dimension::px(40),
        Dimension::FULL,
    );
    hworld.insert(hrow, Children(vec![left_item, mid_item, right_item]));
    hworld.insert(hroot, Children(vec![hrow]));
    let hrun = DisplayContour::new(
        Fixed::from_int(360),
        Fixed::from_int(180),
        Fixed::from_int(90),
    );
    hworld.insert_resource(SafeAreaSignal::new(hrun.inscribed_safe_area()));
    hworld.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(90)));
    try_update_layout(&mut hworld, hroot, &Viewport::new(360, 180, Fixed::ONE)).unwrap();
    let left_r = hworld
        .get::<super::super::ComputedRect>(left_item)
        .unwrap()
        .0;
    let mid_r = hworld
        .get::<super::super::ComputedRect>(mid_item)
        .unwrap()
        .0;
    let right_r = hworld
        .get::<super::super::ComputedRect>(right_item)
        .unwrap()
        .0;
    assert_eq!(mid_r.h, Fixed::from_int(168));
    assert!(left_r.h < mid_r.h && right_r.h < mid_r.h);
    assert_eq!(left_r.h, right_r.h);

    // 5. Deeper hardware notch (top=59, bottom=34 on 390x844 R=47) is strictly preserved.
    let mut nworld = World::new();
    let nroot = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    nworld.get_mut::<Style>(nroot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let ncol = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    nworld.insert(ncol, FollowContour::with_margin(Fixed::from_int(4)));
    let ncard = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    nworld.insert(ncol, Children(vec![ncard]));
    nworld.insert(nroot, Children(vec![ncol]));
    nworld.insert_resource(SafeAreaSignal::new(SafeAreaInsets {
        top: Fixed::from_int(59),
        right: Fixed::from_int(14),
        bottom: Fixed::from_int(34),
        left: Fixed::from_int(14),
    }));
    nworld.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(47)));
    try_update_layout(&mut nworld, nroot, &Viewport::new(390, 844, Fixed::ONE)).unwrap();
    let ncol_r = nworld.get::<super::super::ComputedRect>(ncol).unwrap().0;
    assert_eq!(ncol_r.y, Fixed::from_int(59));
    assert_eq!(ncol_r.y + ncol_r.h, Fixed::from_int(844 - 34));

    // 6. Flat rectangular screen (R = 0): FollowContour is a pure no-op.
    nworld.insert_resource(SafeAreaSignal::new(SafeAreaInsets::ZERO));
    nworld.insert_resource(ScreenRadiusSignal::new(Fixed::ZERO));
    try_update_layout(&mut nworld, nroot, &Viewport::new(240, 240, Fixed::ONE)).unwrap();
    assert_eq!(
        nworld.get::<super::super::ComputedRect>(ncard).unwrap().0,
        Rect::new(0, 0, 240, 40)
    );
}

#[test]
fn follow_contour_nested_scroll_offscreen_text_corner_bounds_stack_leaf_and_flat_blit() {
    use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::surface::{DisplayContour, SafeAreaInsets, SafeAreaSignal, ScreenRadiusSignal};
    use crate::ui::{ConcentricRadius, FollowContour, IgnoreSafeArea, effective_border_radius};

    let circle = DisplayContour::new(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(120),
    );
    let vp240 = Viewport::new(240, 240, Fixed::ONE);

    let spawn_box =
        |world: &mut World, dir: crate::ui::layout::FlexDirection, w: Dimension, h: Dimension| {
            let e = world.spawn_empty();
            world.insert(e, Widget::default());
            world.insert(
                e,
                Style {
                    layout: crate::ui::layout::LayoutStyle {
                        direction: dir,
                        width: w,
                        height: h,
                        align: crate::ui::layout::AlignItems::Center,
                        shrink: Fixed::ZERO,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            e
        };

    // A. Nested `Scroll { Column [FollowContour] }` must NOT cancel scroll or crush height.
    let mut w_nest_v = World::new();
    let root = spawn_box(
        &mut w_nest_v,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_nest_v.get_mut::<Style>(root).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let scroller = spawn_box(
        &mut w_nest_v,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_nest_v.insert(scroller, IgnoreSafeArea::all());
    w_nest_v.insert(
        scroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            ..Default::default()
        },
    );
    w_nest_v.insert(scroller, ScrollOffset::default());
    let inner_col = spawn_box(
        &mut w_nest_v,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::Auto,
    );
    w_nest_v.get_mut::<Style>(inner_col).unwrap().layout.row_gap = Dimension::px(6);
    w_nest_v.insert(inner_col, FollowContour::with_margin(Fixed::from_int(6)));
    let mut cards = alloc::vec::Vec::new();
    for _ in 0..6 {
        cards.push(spawn_box(
            &mut w_nest_v,
            crate::ui::layout::FlexDirection::Row,
            Dimension::FULL,
            Dimension::px(42),
        ));
    }
    w_nest_v.insert(inner_col, Children(cards.clone()));
    w_nest_v.insert(scroller, Children(vec![inner_col]));
    w_nest_v.insert(root, Children(vec![scroller]));
    w_nest_v.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    w_nest_v.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));

    super::collect_dirty_regions(&mut w_nest_v, root, &vp240).unwrap();
    super::seed_prev_rects(&mut w_nest_v, root, &vp240);
    assert!(
        !w_nest_v
            .get::<super::scroll::PaintedScroll>(scroller)
            .unwrap()
            .reusable,
        "ancestor Scroll wrapping FollowContour must disable blit reuse on rounded screen"
    );
    let c0_y0 = w_nest_v
        .get::<super::super::ComputedRect>(cards[0])
        .unwrap()
        .0
        .y;
    let c4_w0 = w_nest_v
        .get::<super::super::ComputedRect>(cards[4])
        .unwrap()
        .0
        .w;
    w_nest_v.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(96);
    super::collect_dirty_regions(&mut w_nest_v, root, &vp240).unwrap();
    let c0_y1 = w_nest_v
        .get::<super::super::ComputedRect>(cards[0])
        .unwrap()
        .0
        .y;
    let c0_w1 = w_nest_v
        .get::<super::super::ComputedRect>(cards[0])
        .unwrap()
        .0
        .w;
    let c4_w1 = w_nest_v
        .get::<super::super::ComputedRect>(cards[4])
        .unwrap()
        .0
        .w;
    assert_eq!(
        c0_y1, c0_y0,
        "scrolling ancestor must not shift layout y to cancel scroll"
    );
    assert!(
        c0_w1 >= Fixed::from_int(120),
        "off-screen scrolled card must keep floor width instead of collapsing to 0, got {c0_w1:?}"
    );
    assert!(
        c4_w1 > c4_w0 + Fixed::from_int(40),
        "card[4] scrolled into equator must widen ({c4_w0:?} -> {c4_w1:?})"
    );

    // B. Nested `Scroll { Row [FollowContour] }` on horizontal runway moves cleanly on scroll.
    let hrun = DisplayContour::new(
        Fixed::from_int(360),
        Fixed::from_int(180),
        Fixed::from_int(90),
    );
    let vp360 = Viewport::new(360, 180, Fixed::ONE);
    let mut w_nest_h = World::new();
    let hroot = spawn_box(
        &mut w_nest_h,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_nest_h.get_mut::<Style>(hroot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let hscroll = spawn_box(
        &mut w_nest_h,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_nest_h.insert(hscroll, IgnoreSafeArea::all());
    w_nest_h.insert(
        hscroll,
        ScrollConfig {
            direction: ScrollAxis::Horizontal,
            ..Default::default()
        },
    );
    w_nest_h.insert(hscroll, ScrollOffset::default());
    let hrow = spawn_box(
        &mut w_nest_h,
        crate::ui::layout::FlexDirection::Row,
        Dimension::Auto,
        Dimension::FULL,
    );
    w_nest_h.get_mut::<Style>(hrow).unwrap().layout.column_gap = Dimension::px(8);
    w_nest_h.insert(hrow, FollowContour::with_margin(Fixed::from_int(6)));
    let mut hcards = alloc::vec::Vec::new();
    for _ in 0..8 {
        hcards.push(spawn_box(
            &mut w_nest_h,
            crate::ui::layout::FlexDirection::Column,
            Dimension::px(60),
            Dimension::FULL,
        ));
    }
    w_nest_h.insert(hrow, Children(hcards.clone()));
    w_nest_h.insert(hscroll, Children(vec![hrow]));
    w_nest_h.insert(hroot, Children(vec![hscroll]));
    w_nest_h.insert_resource(SafeAreaSignal::new(hrun.inscribed_safe_area()));
    w_nest_h.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(90)));
    super::collect_dirty_regions(&mut w_nest_h, hroot, &vp360).unwrap();
    let h0_x0 = w_nest_h
        .get::<super::super::ComputedRect>(hcards[0])
        .unwrap()
        .0
        .x;
    w_nest_h.get_mut::<ScrollOffset>(hscroll).unwrap().x = Fixed::from_int(140);
    super::collect_dirty_regions(&mut w_nest_h, hroot, &vp360).unwrap();
    let h0_r1 = w_nest_h
        .get::<super::super::ComputedRect>(hcards[0])
        .unwrap()
        .0;
    let h4_r1 = w_nest_h
        .get::<super::super::ComputedRect>(hcards[4])
        .unwrap()
        .0;
    assert_eq!(h0_r1.x, h0_x0);
    assert!(h0_r1.h >= Fixed::from_int(90));
    assert_eq!(h4_r1.h, Fixed::from_int(168));

    // C. Circular ScrollView with wrapped auto-height Text cards: scrolling card 0 off-screen
    //    must NOT collapse its width to 0 or explode its wrapped height.
    let mut w_txt = World::new();
    let troot = spawn_box(
        &mut w_txt,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_txt.get_mut::<Style>(troot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let tscroller = spawn_box(
        &mut w_txt,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_txt.get_mut::<Style>(tscroller).unwrap().layout.row_gap = Dimension::px(6);
    w_txt.insert(
        tscroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            ..Default::default()
        },
    );
    w_txt.insert(tscroller, ScrollOffset::default());
    w_txt.insert(tscroller, FollowContour::with_margin(Fixed::from_int(6)));
    let mut tcards = alloc::vec::Vec::new();
    for _ in 0..5 {
        let lbl = w_txt.spawn_empty();
        w_txt.insert(lbl, Widget::default());
        w_txt.insert(lbl, crate::ui::widgets::Text::new("Daily workout summary"));
        w_txt.insert(
            lbl,
            Style {
                layout: crate::ui::layout::LayoutStyle {
                    width: Dimension::FULL,
                    height: Dimension::Auto,
                    shrink: Fixed::ZERO,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        tcards.push(lbl);
    }
    w_txt.insert(tscroller, Children(tcards.clone()));
    w_txt.insert(troot, Children(vec![tscroller]));
    w_txt.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    w_txt.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));
    super::collect_dirty_regions(&mut w_txt, troot, &vp240).unwrap();
    let t0_h_before = w_txt
        .get::<super::super::ComputedRect>(tcards[0])
        .unwrap()
        .0
        .h;
    w_txt.get_mut::<ScrollOffset>(tscroller).unwrap().y = Fixed::from_int(120);
    super::collect_dirty_regions(&mut w_txt, troot, &vp240).unwrap();
    let t0_after = w_txt
        .get::<super::super::ComputedRect>(tcards[0])
        .unwrap()
        .0;
    assert!(t0_after.w >= Fixed::from_int(120));
    assert!(
        t0_after.h <= t0_h_before + Fixed::from_int(20),
        "off-screen wrapped text must not explode vertically: before={t0_h_before:?}, after={:?}",
        t0_after.h
    );

    // D. Tall narrow rounded & nested ConcentricRadius children must NEVER escape the display arc.
    let assert_rounded_inside_circle = |r: Rect,
                                        corner_r: Fixed,
                                        screen_r: Fixed,
                                        margin: Fixed| {
        let rc = corner_r.max(Fixed::ZERO).min(r.w.min(r.h) / 2);
        let cx = screen_r;
        let cy = screen_r;
        let corners = [
            (r.x + rc, r.y + rc),
            (r.x + r.w - rc, r.y + rc),
            (r.x + rc, r.y + r.h - rc),
            (r.x + r.w - rc, r.y + r.h - rc),
        ];
        let limit = (screen_r - margin - rc).to_bits() as i64;
        for (px, py) in corners {
            let dx = (px - cx).to_bits() as i64;
            let dy = (py - cy).to_bits() as i64;
            assert!(
                dx * dx + dy * dy <= limit * limit,
                "corner ({px:?},{py:?}) with rc={rc:?} escaped R={screen_r:?} margin={margin:?} circle for rect={r:?}"
            );
        }
    };

    let mut w_geo = World::new();
    let groot = spawn_box(
        &mut w_geo,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_geo.get_mut::<Style>(groot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let gcol = spawn_box(
        &mut w_geo,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_geo.get_mut::<Style>(gcol).unwrap().layout.align = crate::ui::layout::AlignItems::FlexStart;
    w_geo.insert(gcol, FollowContour::new());
    let tall_narrow = spawn_box(
        &mut w_geo,
        crate::ui::layout::FlexDirection::Row,
        Dimension::px(40),
        Dimension::px(100),
    );
    w_geo.get_mut::<Style>(tall_narrow).unwrap().border_radius = Fixed::from_int(50);
    // Rounded parent panel (border_radius = 16) containing a ConcentricRadius::minimum(0) child.
    let rounded_panel = spawn_box(
        &mut w_geo,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::px(60),
    );
    w_geo.get_mut::<Style>(rounded_panel).unwrap().border_radius = Fixed::from_int(16);
    w_geo.insert(rounded_panel, FollowContour::new());
    let nested_conc = spawn_box(
        &mut w_geo,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(36),
    );
    w_geo.insert(nested_conc, ConcentricRadius::minimum(Fixed::ZERO));
    w_geo.insert(rounded_panel, Children(vec![nested_conc]));
    w_geo.insert(gcol, Children(vec![tall_narrow, rounded_panel]));
    w_geo.insert(groot, Children(vec![gcol]));
    w_geo.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    w_geo.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));
    try_update_layout(&mut w_geo, groot, &vp240).unwrap();

    let tn_rect = w_geo
        .get::<super::super::ComputedRect>(tall_narrow)
        .unwrap()
        .0;
    let tn_rc = effective_border_radius(
        &w_geo,
        tall_narrow,
        w_geo.get::<Style>(tall_narrow).unwrap(),
    );
    assert_rounded_inside_circle(tn_rect, tn_rc, Fixed::from_int(120), Fixed::ZERO);

    let nc_rect = w_geo
        .get::<super::super::ComputedRect>(nested_conc)
        .unwrap()
        .0;
    let nc_rc = effective_border_radius(
        &w_geo,
        nested_conc,
        w_geo.get::<Style>(nested_conc).unwrap(),
    );
    assert_rounded_inside_circle(nc_rect, nc_rc, Fixed::from_int(120), Fixed::ZERO);

    // E. Stack and standalone leaf FollowContour stay strictly inside circle.
    let mut w_stack = World::new();
    let s_root = spawn_box(
        &mut w_stack,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_stack.get_mut::<Style>(s_root).unwrap().layout.justify =
        crate::ui::layout::JustifyContent::Center;
    w_stack.get_mut::<Style>(s_root).unwrap().layout.align =
        crate::ui::layout::AlignItems::FlexStart;
    w_stack.insert(s_root, FollowContour::with_margin(Fixed::from_int(6)));
    let s_hdr = spawn_box(
        &mut w_stack,
        crate::ui::layout::FlexDirection::Row,
        Dimension::px(64),
        Dimension::px(18),
    );
    let s_leaf = w_stack.spawn_empty();
    w_stack.insert(s_leaf, Widget::default());
    w_stack.insert(
        s_leaf,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::FULL,
                height: Dimension::FULL,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    w_stack.insert(s_leaf, FollowContour::with_margin(Fixed::from_int(6)));
    w_stack.insert(s_root, Children(vec![s_hdr, s_leaf]));
    w_stack.insert_resource(SafeAreaSignal::new(circle.inscribed_safe_area()));
    w_stack.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));
    try_update_layout(&mut w_stack, s_root, &vp240).unwrap();
    let hdr_r = w_stack.get::<super::super::ComputedRect>(s_hdr).unwrap().0;
    let leaf_r = w_stack.get::<super::super::ComputedRect>(s_leaf).unwrap().0;
    assert_rounded_inside_circle(hdr_r, Fixed::ZERO, Fixed::from_int(120), Fixed::from_int(6));
    assert_rounded_inside_circle(
        leaf_r,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(6),
    );

    // F. Flat screen (screen_radius == 0) preserves framebuffer scroll-blit reuse even with FollowContour;
    //    and non-contour ScrollView keeps blit reuse on rounded screens.
    let mut w_blit = World::new();
    let broot = spawn_box(
        &mut w_blit,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_blit.get_mut::<Style>(broot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let bscroll = spawn_box(
        &mut w_blit,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_blit.insert(
        bscroll,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            ..Default::default()
        },
    );
    w_blit.insert(bscroll, ScrollOffset::default());
    w_blit.insert(bscroll, FollowContour::with_margin(Fixed::from_int(6)));
    let bchild = spawn_box(
        &mut w_blit,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    w_blit.insert(bscroll, Children(vec![bchild]));
    w_blit.insert(broot, Children(vec![bscroll]));
    w_blit.insert_resource(SafeAreaSignal::new(SafeAreaInsets::ZERO));
    w_blit.insert_resource(ScreenRadiusSignal::new(Fixed::ZERO));
    super::collect_dirty_regions(&mut w_blit, broot, &vp240).unwrap();
    super::seed_prev_rects(&mut w_blit, broot, &vp240);
    assert!(
        w_blit
            .get::<super::scroll::PaintedScroll>(bscroll)
            .unwrap()
            .reusable,
        "FollowContour scroller must keep framebuffer blit reuse on flat displays (screen_radius == 0)"
    );
    // Remove FollowContour on rounded screen: ordinary ScrollView keeps blit reuse.
    w_blit.remove::<FollowContour>(bscroll);
    w_blit.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));
    super::collect_dirty_regions(&mut w_blit, broot, &vp240).unwrap();
    super::seed_prev_rects(&mut w_blit, broot, &vp240);
    assert!(
        w_blit
            .get::<super::scroll::PaintedScroll>(bscroll)
            .unwrap()
            .reusable,
        "ordinary non-contour ScrollView must keep framebuffer blit reuse on rounded displays"
    );
}

#[test]
fn screen_insets_separate_bezel_overhang_from_corner_safe_area_and_preserve_notches() {
    use crate::surface::{
        DisplayContour, SafeAreaInsets, SafeAreaSignal, ScreenInsetsSignal, ScreenRadiusSignal,
    };
    use crate::ui::{ConcentricRadius, FollowContour, IgnoreSafeArea, effective_border_radius};

    let spawn_box = |world: &mut World,
                     direction: crate::ui::layout::FlexDirection,
                     width: Dimension,
                     height: Dimension| {
        let e = world.spawn_empty();
        world.insert(e, Widget::default());
        world.insert(
            e,
            Style {
                layout: LayoutStyle {
                    direction,
                    width,
                    height,
                    ..LayoutStyle::default()
                },
                ..Style::default()
            },
        );
        e
    };

    // 1. 240x240 rounded display with 1 lpx straight-edge bezel overhang and R = 34 glass corners.
    let vp240 = Viewport::new(240, 240, Fixed::ONE);
    let bezel = SafeAreaInsets::uniform(Fixed::from_int(1));
    let aperture = DisplayContour::new(
        Fixed::from_int(238),
        Fixed::from_int(238),
        Fixed::from_int(34),
    );
    let corner_safe = aperture.inscribed_safe_area();
    let total_safe = SafeAreaInsets::uniform(bezel.top + corner_safe.top);

    // 1a. Direct FollowContour child releases corner safe area but stops at the 1 lpx bezel edge.
    let mut world = World::new();
    let root = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    world.get_mut::<Style>(root).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let contour_col = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    world.get_mut::<Style>(contour_col).unwrap().layout.align =
        crate::ui::layout::AlignItems::Center;
    world.insert(contour_col, FollowContour::new());
    let top_row = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    let mid_row = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(100),
    );
    world.insert(contour_col, Children(vec![top_row, mid_row]));
    world.insert(root, Children(vec![contour_col]));
    world.insert_resource(SafeAreaSignal::new(total_safe));
    world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(34)));
    world.insert_resource(ScreenInsetsSignal::new(bezel));
    try_update_layout(&mut world, root, &vp240).unwrap();

    let col_r = world
        .get::<super::super::ComputedRect>(contour_col)
        .unwrap()
        .0;
    assert_eq!(
        col_r,
        Rect::new(1, 1, 238, 238),
        "FollowContour must release corner inset while stopping cleanly at the 1 lpx bezel"
    );
    let mid_r = world.get::<super::super::ComputedRect>(mid_row).unwrap().0;
    assert_eq!(mid_r.x, Fixed::from_int(1));
    assert_eq!(mid_r.w, Fixed::from_int(238));
    let top_r = world.get::<super::super::ComputedRect>(top_row).unwrap().0;
    assert!(
        top_r.x > Fixed::from_int(1) && top_r.w < Fixed::from_int(238),
        "top row inside R=34 curve must narrow inside the 238x238 visible glass aperture"
    );

    // 1b. Explicit IgnoreSafeArea::all() still bleeds to 0..240, while nested FollowContour
    // keeps its children inside [1..239] and ConcentricRadius measures distance from [1..239].
    let mut w_bleed = World::new();
    let broot = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_bleed.get_mut::<Style>(broot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let backdrop = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_bleed.insert(backdrop, IgnoreSafeArea::all());
    let inner_contour = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_bleed
        .get_mut::<Style>(inner_contour)
        .unwrap()
        .layout
        .align = crate::ui::layout::AlignItems::Center;
    w_bleed.insert(inner_contour, FollowContour::new());
    let spacer = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Row,
        Dimension::px(10),
        Dimension::px(60),
    );
    let mid_card = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    w_bleed.insert(inner_contour, Children(vec![spacer, mid_card]));
    let flush_concentric = spawn_box(
        &mut w_bleed,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    w_bleed.insert(flush_concentric, ConcentricRadius::new());
    w_bleed.get_mut::<Style>(backdrop).unwrap().layout.padding = crate::ui::layout::Padding::all(0);
    w_bleed.insert(backdrop, Children(vec![inner_contour]));
    w_bleed.insert(broot, Children(vec![backdrop, flush_concentric]));
    w_bleed.insert_resource(SafeAreaSignal::new(SafeAreaInsets::uniform(
        Fixed::from_int(11),
    )));
    w_bleed.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(34)));
    w_bleed.insert_resource(ScreenInsetsSignal::new(bezel));
    try_update_layout(&mut w_bleed, broot, &vp240).unwrap();

    assert_eq!(
        w_bleed
            .get::<super::super::ComputedRect>(backdrop)
            .unwrap()
            .0,
        Rect::new(0, 0, 240, 240),
        "explicit IgnoreSafeArea::all() must still fill the entire framebuffer under the bezel"
    );
    let mid_card_r = w_bleed
        .get::<super::super::ComputedRect>(mid_card)
        .unwrap()
        .0;
    assert_eq!(mid_card_r.x, Fixed::from_int(1));
    assert_eq!(mid_card_r.w, Fixed::from_int(238));
    // flush_concentric sits inside root's 11 lpx safe area (distance 10 lpx from the 1 lpx glass aperture).
    let flush_style = w_bleed.get::<Style>(flush_concentric).unwrap();
    assert_eq!(
        effective_border_radius(&w_bleed, flush_concentric, flush_style),
        Fixed::from_int(24),
        "ConcentricRadius at 11 lpx safe edge must measure d=10 from 1 lpx glass aperture (34 - 10 = 24)"
    );

    // 2. Bezel (1 lpx) + deeper top hardware notch (59 lpx) on 390x844 R=47:
    // top notch stays 59 lpx, while left/right release corner inset down to the 1 lpx bezel.
    let mut nworld = World::new();
    let nroot = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Stack,
        Dimension::FULL,
        Dimension::FULL,
    );
    nworld.get_mut::<Style>(nroot).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    let ncol = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    nworld.insert(ncol, FollowContour::new());
    let ncard = spawn_box(
        &mut nworld,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    nworld.insert(ncol, Children(vec![ncard]));
    nworld.insert(nroot, Children(vec![ncol]));
    nworld.insert_resource(SafeAreaSignal::new(SafeAreaInsets {
        top: Fixed::from_int(59),
        right: Fixed::from_int(6),
        bottom: Fixed::from_int(34),
        left: Fixed::from_int(6),
    }));
    nworld.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(47)));
    nworld.insert_resource(ScreenInsetsSignal::new(bezel));
    try_update_layout(&mut nworld, nroot, &Viewport::new(390, 844, Fixed::ONE)).unwrap();
    let ncol_r = nworld.get::<super::super::ComputedRect>(ncol).unwrap().0;
    assert_eq!(
        ncol_r.y,
        Fixed::from_int(59),
        "top hardware notch must remain strictly preserved"
    );
    assert_eq!(
        ncol_r.y + ncol_r.h,
        Fixed::from_int(844 - 34),
        "bottom home bar must remain strictly preserved"
    );
    assert_eq!(
        ncol_r.x,
        Fixed::from_int(1),
        "left edge releases corner safe area down to 1 lpx bezel"
    );
    assert_eq!(
        ncol_r.w,
        Fixed::from_int(388),
        "right edge releases corner safe area down to 1 lpx bezel"
    );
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

#[test]
fn contour_scroll_only_reuses_text_and_bypasses_when_style_mutates() {
    use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::FollowContour;
    use crate::ui::widgets::Text;

    let mut surface = FramebufSurface::new(240, 240, |_, _| {});
    surface.set_screen_radius(Fixed::from_int(34));
    let mut app = crate::app::App::builder(surface).build();
    let root = app.spawn_root().id();
    let scroller = app.world.spawn_empty();
    app.world.insert(scroller, Widget::default());
    app.world.insert(
        scroller,
        Style {
            layout: LayoutStyle {
                direction: crate::ui::layout::FlexDirection::Column,
                width: Dimension::FULL,
                height: Dimension::FULL,
                row_gap: Dimension::px(6),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    app.world.insert(
        scroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            ..Default::default()
        },
    );
    app.world.insert(scroller, ScrollOffset::default());
    app.world.insert(scroller, FollowContour::new());
    app.world.insert(scroller, Parent(root));

    let mut rows = alloc::vec::Vec::new();
    for label in [
        "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta",
    ] {
        let row = app.world.spawn_empty();
        app.world.insert(row, Widget::default());
        app.world.insert(
            row,
            Style {
                layout: LayoutStyle {
                    width: Dimension::FULL,
                    height: Dimension::px(36),
                    shrink: Fixed::ZERO,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        app.world.insert(row, Text::from(label));
        app.world.insert(row, Parent(scroller));
        rows.push(row);
    }
    app.world.insert(scroller, Children(rows.clone()));
    app.world.insert(root, Children(alloc::vec![scroller]));

    let vp = Viewport::new(240, 240, Fixed::ONE);
    app.render().unwrap();
    assert!(
        app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .safe_area
            .has_contour(),
        "test must exercise an active FollowContour surface"
    );
    assert_ne!(
        app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .inputs
            .contour_scroll_hash,
        0,
        "test must track scroller inside contour_scrollers"
    );
    // Seed incremental layout snapshot + warm text handles.
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(20);
    app.world.invalidate_visual(scroller);
    app.render_dirty().unwrap();

    // Middle row (index 3) stays strictly in the straight middle band -> its TextLayoutHandle is reused.
    let mid_handle_before = text_handle(&app.world, rows[3]);
    let scroll_allocs = crate::test_support::tracked_allocations(|| {
        app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(26);
        app.world.invalidate_visual(scroller);
        app.render_dirty().unwrap();
    });
    assert_eq!(scroll_allocs, 0, "contour_scroll_only must stay zero-alloc");
    assert_eq!(
        text_handle(&app.world, rows[3]),
        mid_handle_before,
        "straight-band text layout must be reused across contour scroll frames"
    );

    // Simultaneous raw Style mutation + ScrollOffset change (without Dirty) MUST bypass
    // contour_scroll_only via style_revision and reflect the new row height accurately.
    app.world.get_mut::<Style>(rows[2]).unwrap().layout.height = Dimension::px(54);
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(32);
    app.world.invalidate_visual(scroller);
    app.render_dirty().unwrap();
    assert_eq!(
        app.world
            .get::<super::super::ComputedRect>(rows[2])
            .unwrap()
            .0
            .h,
        Fixed::from_int(54),
        "raw Style mutation on a contour-scroll frame must not be masked by contour_scroll_only"
    );

    // Simultaneous raw I18n locale shrink + ScrollOffset change (without Dirty) MUST bypass
    // contour_scroll_only via i18n_fingerprint so localized Text shrinks cleanly.
    use crate::core::i18n::{I18n, Locale, Localized};
    static TRANSLATIONS: &[(Locale, &str, &str)] = &[
        (Locale::EnUs, "tag", "Very Long Localized Heading Text"),
        (Locale::ZhCn, "tag", "Hi"),
    ];
    app.world
        .insert_resource(I18n::new(Locale::EnUs).with_translations(TRANSLATIONS));
    let loc_row = app.world.spawn_empty();
    app.world.insert(loc_row, Widget::default());
    app.world.insert(
        loc_row,
        Style {
            layout: LayoutStyle {
                direction: crate::ui::layout::FlexDirection::Row,
                width: Dimension::FULL,
                height: Dimension::px(24),
                shrink: Fixed::ZERO,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let loc_label = app.world.spawn_empty();
    app.world.insert(loc_label, Widget::default());
    app.world.insert(
        loc_label,
        Style {
            layout: LayoutStyle {
                width: Dimension::Content,
                height: Dimension::px(24),
                shrink: Fixed::ZERO,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    app.world
        .insert(loc_label, Text::from(Localized::new("tag")));
    app.world.insert(loc_label, Parent(loc_row));
    app.world.insert(loc_row, Children(alloc::vec![loc_label]));
    app.world.insert(loc_row, Parent(scroller));
    app.world
        .get_mut::<Children>(scroller)
        .unwrap()
        .0
        .push(loc_row);
    app.render_dirty().unwrap();
    let wide_w = app
        .world
        .get::<super::super::ComputedRect>(loc_label)
        .unwrap()
        .0
        .w;
    // Warm one contour-scroll frame at EnUs so snapshot captures EnUs i18n_fingerprint.
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(36);
    app.world.invalidate_visual(scroller);
    app.render_dirty().unwrap();

    // Mutate locale directly (no Dirty) on the next contour-scroll frame.
    app.world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(40);
    app.world.invalidate_visual(scroller);
    app.render_dirty().unwrap();
    let short_w = app
        .world
        .get::<super::super::ComputedRect>(loc_label)
        .unwrap()
        .0
        .w;
    assert!(
        short_w < wide_w,
        "raw I18n locale change on a contour-scroll frame must shrink localized Text ({short_w} < {wide_w})"
    );
    let _ = vp;
}

#[test]
fn root_follow_contour_preserves_screen_insets_bezel_and_notches() {
    use crate::surface::{SafeAreaInsets, SafeAreaSignal, ScreenInsetsSignal, ScreenRadiusSignal};
    use crate::ui::{FollowContour, IgnoreSafeArea};

    let spawn_box = |world: &mut World,
                     direction: crate::ui::layout::FlexDirection,
                     width: Dimension,
                     height: Dimension| {
        let e = world.spawn_empty();
        world.insert(e, Widget::default());
        world.insert(
            e,
            Style {
                layout: LayoutStyle {
                    direction,
                    width,
                    height,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        e
    };

    let vp240 = Viewport::new(240, 240, Fixed::ONE);
    let bezel = SafeAreaInsets::uniform(Fixed::from_int(1));

    // 1. FollowContour directly on root (no IgnoreSafeArea):
    // Root releases rounded corner safe area (11 -> 1) while preserving 1 lpx physical bezel
    // on all four edges (including single-axis FollowContour's perpendicular edges).
    let mut world = World::new();
    let root = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Column,
        Dimension::FULL,
        Dimension::FULL,
    );
    world.get_mut::<Style>(root).unwrap().layout.align = crate::ui::layout::AlignItems::Stretch;
    world.insert(root, FollowContour::new());
    let top_row = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    let mid_row = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::px(40),
    );
    let filler = spawn_box(
        &mut world,
        crate::ui::layout::FlexDirection::Row,
        Dimension::FULL,
        Dimension::Auto,
    );
    world.get_mut::<Style>(filler).unwrap().layout.grow = Fixed::ONE;
    world.insert(root, Children(vec![top_row, mid_row, filler]));
    world.insert_resource(SafeAreaSignal::new(SafeAreaInsets::uniform(
        Fixed::from_int(11),
    )));
    world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(34)));
    world.insert_resource(ScreenInsetsSignal::new(bezel));
    try_update_layout(&mut world, root, &vp240).unwrap();

    let mid_r = world.get::<super::super::ComputedRect>(mid_row).unwrap().0;
    assert_eq!(
        mid_r.x,
        Fixed::from_int(1),
        "mid row stays inside 1 lpx bezel"
    );
    assert_eq!(
        mid_r.w,
        Fixed::from_int(238),
        "mid row fills visible glass width"
    );
    let top_r = world.get::<super::super::ComputedRect>(top_row).unwrap().0;
    assert_eq!(top_r.y, Fixed::from_int(1), "top row starts at 1 lpx bezel");
    assert!(
        top_r.x > Fixed::from_int(10) && top_r.w < Fixed::from_int(220),
        "top row curves inward for R=34 corner arc (got {top_r:?})"
    );
    let filler_r = world.get::<super::super::ComputedRect>(filler).unwrap().0;
    assert_eq!(
        filler_r.y + filler_r.h,
        Fixed::from_int(239),
        "bottom edge on FollowContour root must stop at 1 lpx physical bezel"
    );

    // 1b. Single-axis FollowContour::vertical() on root Column: perpendicular horizontal edges
    // must still stay inside the 1 lpx physical bezel (not bleed to 0..240).
    world.insert(root, FollowContour::new().vertical());
    try_update_layout(&mut world, root, &vp240).unwrap();
    let mid_v = world.get::<super::super::ComputedRect>(mid_row).unwrap().0;
    assert_eq!(mid_v.x, Fixed::from_int(1));
    assert_eq!(mid_v.w, Fixed::from_int(238));
    world.insert(root, FollowContour::new());

    // 2. FollowContour on root + deeper top hardware notch (59 lpx):
    // Top notch stays 59 lpx while left/right/bottom stop at 1 lpx bezel.
    world.insert_resource(SafeAreaSignal::new(SafeAreaInsets {
        top: Fixed::from_int(59),
        right: Fixed::from_int(11),
        bottom: Fixed::from_int(11),
        left: Fixed::from_int(11),
    }));
    try_update_layout(&mut world, root, &vp240).unwrap();
    let top_notch_r = world.get::<super::super::ComputedRect>(top_row).unwrap().0;
    assert_eq!(
        top_notch_r.y,
        Fixed::from_int(59),
        "top hardware notch must remain preserved on FollowContour root"
    );
    let filler_notch_r = world.get::<super::super::ComputedRect>(filler).unwrap().0;
    assert_eq!(filler_notch_r.y + filler_notch_r.h, Fixed::from_int(239));

    // 3. Explicit IgnoreSafeArea::all() + FollowContour on root:
    // Full FollowContour::new() still keeps flow children inside the 1 lpx glass aperture,
    // while FollowContour::new().vertical() (fit_x == false) bleeds perpendicular edges to
    // 0..240 under explicit IgnoreSafeArea::all(), contrasting with case 1b where root
    // preserved the 1 lpx physical bezel automatically.
    world.insert_resource(SafeAreaSignal::new(SafeAreaInsets::uniform(
        Fixed::from_int(11),
    )));
    world.insert(root, IgnoreSafeArea::all());
    try_update_layout(&mut world, root, &vp240).unwrap();
    let top_contour = world.get::<super::super::ComputedRect>(top_row).unwrap().0;
    assert_eq!(top_contour.y, Fixed::from_int(1));
    let mid_contour = world.get::<super::super::ComputedRect>(mid_row).unwrap().0;
    assert_eq!(mid_contour.x, Fixed::from_int(1));
    assert_eq!(mid_contour.w, Fixed::from_int(238));
    world.insert(root, FollowContour::new().vertical());
    try_update_layout(&mut world, root, &vp240).unwrap();
    let top_bleed = world.get::<super::super::ComputedRect>(top_row).unwrap().0;
    assert_eq!(top_bleed.x, Fixed::ZERO);
    assert_eq!(top_bleed.w, Fixed::from_int(240));
    let mid_bleed = world.get::<super::super::ComputedRect>(mid_row).unwrap().0;
    assert_eq!(mid_bleed.x, Fixed::ZERO);
    assert_eq!(mid_bleed.w, Fixed::from_int(240));
}
