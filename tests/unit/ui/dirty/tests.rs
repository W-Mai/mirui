use super::*;
use crate::ecs::World;
use crate::ui::{Children, Hidden};

#[test]
fn visible_damage_queries_follow_live_ancestry_without_retaining_borrows() {
    use crate::ui::Parent;
    use crate::ui::branch::CachedBranchVisibility;

    let mut world = World::new();
    let root = world.spawn_empty();
    let branch = world.spawn_empty();
    let leaf = world.spawn_empty();
    world.insert(branch, Parent(root));
    world.insert(leaf, Parent(branch));
    assert!(!has_visible_dirty::<Dirty>(&world, root));
    world.insert(leaf, Dirty);
    world.insert(leaf, VisualDirty::Prepared);
    let visible = |world: &World| {
        (
            has_visible_dirty::<Dirty>(world, root),
            has_visible_dirty::<VisualDirty>(world, root),
        )
    };
    assert_eq!(visible(&world), (true, true));
    world.insert(branch, Hidden);
    assert_eq!(visible(&world), (false, false));
    world.remove::<Hidden>(branch);
    world.insert(branch, CachedBranchVisibility { selected: false });
    assert_eq!(visible(&world), (false, false));
    world
        .get_mut::<CachedBranchVisibility>(branch)
        .unwrap()
        .selected = true;
    assert_eq!(visible(&world), (true, true));

    world.insert(root, Hidden);
    assert_eq!(visible(&world), (false, false));
    world.remove::<Parent>(leaf);
    assert_eq!(visible(&world), (true, true));
    world.insert(leaf, Parent(branch));
    assert_eq!(visible(&world), (false, false));
    assert!(world.despawn(branch));
    let replacement = world.spawn_empty();
    assert_ne!(replacement, branch);
    world.insert(replacement, Hidden);
    world.insert(replacement, Parent(root));
    // The retired parent link remains conservative, independent of slot reuse.
    assert_eq!(visible(&world), (true, true));
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..32 {
                assert_eq!(visible(&world), (true, true));
            }
        }),
        0
    );
    world.remove::<Dirty>(leaf);
    world.remove::<VisualDirty>(leaf);
    assert_eq!(visible(&world), (false, false));
}

#[test]
fn preparing_damage_advances_state_without_replacing_its_identity() {
    use core::any::TypeId;
    for initial in [
        None,
        Some(VisualDirty::New),
        Some(VisualDirty::Prepared),
        Some(VisualDirty::Transform),
        Some(VisualDirty::NewTransform),
        Some(VisualDirty::PreparedTransform),
    ] {
        for layout in [false, true] {
            let mut world = World::new();
            let entity = world.spawn_empty();
            world.watch_component_lifetime(TypeId::of::<VisualDirty>());
            if let Some(initial) = initial {
                world.insert(entity, initial);
            }
            if layout {
                world.insert(entity, Dirty);
            }
            let generation = world.component_generation(entity, TypeId::of::<VisualDirty>());
            let expected = if layout {
                Some(initial.unwrap_or(VisualDirty::New).with_content())
            } else {
                initial
            };
            let result = VisualDirty::prepare(&mut world, entity);
            assert!(result == expected);
            assert!(!world.has::<Dirty>(entity));
            if generation.is_some() {
                assert_eq!(
                    world.component_generation(entity, TypeId::of::<VisualDirty>()),
                    generation,
                );
            }
            let prepared = expected.map(|state| {
                if state.transforms_subtree() {
                    VisualDirty::PreparedTransform
                } else {
                    VisualDirty::Prepared
                }
            });
            assert!(world.get::<VisualDirty>(entity).copied() == prepared);
            assert!(VisualDirty::prepare(&mut world, entity) == prepared);
            VisualDirty::acknowledge(&mut world, entity);
            assert!(!world.has::<VisualDirty>(entity));
        }
    }
}

#[test]
fn mark_subtree_walks_descendants() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let child_a = world.spawn_empty();
    let child_b = world.spawn_empty();
    let grandchild = world.spawn_empty();
    world.insert(root, Children(alloc::vec![child_a, child_b]));
    world.insert(child_a, Children(alloc::vec![grandchild]));
    let outsider = world.spawn_empty();

    world.mark_subtree_dirty(root);

    assert!(world.get::<Dirty>(root).is_some());
    assert!(world.get::<Dirty>(child_a).is_some());
    assert!(world.get::<Dirty>(child_b).is_some());
    assert!(world.get::<Dirty>(grandchild).is_some());
    // Entities outside the rooted subtree must stay untouched, otherwise
    // a global mark would over-invalidate detached scenes.
    assert!(world.get::<Dirty>(outsider).is_none());
}

#[test]
fn mark_subtree_handles_leaf() {
    let mut world = World::new();
    let only = world.spawn_empty();
    world.mark_subtree_dirty(only);
    assert!(world.get::<Dirty>(only).is_some());
}

#[test]
fn hidden_subtrees_are_skipped_on_mark_but_cleared() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(root, Children(alloc::vec![child]));
    world.insert(child, Hidden);
    world.insert(child, Dirty);
    world.insert(child, VisualDirty::New);

    world.mark_subtree_dirty(root);
    assert!(world.get::<Dirty>(root).is_some());
    assert!(world.get::<VisualDirty>(child).is_some());

    world.clear_subtree_dirty(root);
    assert!(world.get::<Dirty>(root).is_none());
    assert!(world.get::<Dirty>(child).is_none());
    assert!(world.get::<VisualDirty>(child).is_none());
}

#[test]
fn cached_branch_gate_skips_marks_until_selected() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let branch = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(root, Children(alloc::vec![branch]));
    world.insert(branch, Children(alloc::vec![child]));
    world.insert(
        branch,
        crate::ui::branch::CachedBranchVisibility { selected: false },
    );

    world.mark_subtree_dirty(root);
    assert!(world.has::<Dirty>(root));
    assert!(!world.has::<Dirty>(branch));
    assert!(!world.has::<Dirty>(child));

    world
        .get_mut::<crate::ui::branch::CachedBranchVisibility>(branch)
        .unwrap()
        .selected = true;
    world.mark_subtree_dirty(branch);
    assert!(world.has::<Dirty>(branch));
    assert!(world.has::<Dirty>(child));
}

#[test]
fn reserved_stack_covers_hidden_reveal_and_same_size_reparenting() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let shallow = world.spawn_empty();
    let hidden = world.spawn_empty();
    let children: Vec<_> = (0..8).map(|_| world.spawn_empty()).collect();
    world.insert(root, Children(alloc::vec![shallow, hidden]));
    world.insert(shallow, Children(children.clone()));
    world.insert(hidden, Hidden);

    world.reserve_dirty_traversal_stack();
    let prepared = world
        .resource::<DirtyTraversalStack>()
        .unwrap()
        .0
        .as_ref()
        .unwrap()
        .capacity();
    assert!(prepared >= world.live_entity_count());

    world.insert(shallow, Children(Vec::new()));
    world.insert(hidden, Children(children.clone()));
    world.remove::<Hidden>(hidden);
    world.mark_subtree_dirty(hidden);
    let after = world
        .resource::<DirtyTraversalStack>()
        .unwrap()
        .0
        .as_ref()
        .unwrap()
        .capacity();
    assert_eq!(after, prepared);
    assert!(children.iter().all(|&entity| world.has::<Dirty>(entity)));
}

#[test]
fn interrupted_traversal_returns_an_empty_stack() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let pending = world.spawn_empty();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut traversal = DirtyTraversal::new(&mut world, root);
        traversal.stack.push(pending);
        panic!("interrupt traversal");
    }));
    assert!(result.is_err());
    assert!(
        world
            .resource::<DirtyTraversalStack>()
            .is_some_and(|storage| storage.0.as_ref().is_some_and(Vec::is_empty))
    );

    world.mark_subtree_dirty(root);
    assert!(world.get::<Dirty>(root).is_some());
    assert!(world.get::<Dirty>(pending).is_none());
}

#[test]
fn coalescing_uses_physical_pixel_overlap_and_closes_transitively() {
    let mut plan = DirtyRegions {
        rects: alloc::vec![
            Rect::new(0, 0, 4, 4),
            Rect::new(7, 0, 4, 4),
            Rect::new(3, 0, 5, 4),
        ],
        shifts: Vec::new(),
        ..Default::default()
    };

    plan.coalesce_overlaps();

    assert_eq!(plan.rects, alloc::vec![Rect::new(0, 0, 11, 4)]);
}

#[test]
fn normalization_reuses_prepared_storage_and_rounds_fractional_damage_outward() {
    let mut plan = DirtyRegions::with_rect_capacity(8);
    let rects = [
        Rect::new(Fixed::from_f32(-0.5), Fixed::from_f32(0.25), 5, 2),
        Rect::new(1, 1, 2, 5),
        Rect::ZERO,
    ];
    let pointers = (plan.rects.as_ptr(), plan.scratch.as_ptr());
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..16 {
            plan.clear();
            plan.rects.extend_from_slice(&rects);
            plan.coalesce_overlaps();
            assert_eq!(plan.bounding_rect(), Some(Rect::new(-1, 0, 6, 6)));
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!((plan.rects.as_ptr(), plan.scratch.as_ptr()), pointers);
    assert!(plan.scratch.is_empty());
}

#[test]
fn sparse_regions_prefer_split_redraw_but_dense_regions_do_not() {
    let mut sparse = DirtyRegions {
        rects: alloc::vec![Rect::new(0, 0, 8, 8), Rect::new(96, 96, 8, 8)],
        shifts: Vec::new(),
        ..Default::default()
    };
    let mut dense = DirtyRegions {
        rects: alloc::vec![Rect::new(0, 0, 8, 8), Rect::new(9, 0, 8, 8)],
        shifts: Vec::new(),
        ..Default::default()
    };

    let viewport = crate::types::Viewport::new(128, 128, Fixed::ONE);
    assert_eq!(
        sparse
            .physical_redraw(viewport, false, crate::surface::RedrawStrategy::Adaptive)
            .as_slice()
            .len(),
        2
    );
    assert_eq!(
        dense
            .physical_redraw(viewport, false, crate::surface::RedrawStrategy::Adaptive)
            .as_slice()
            .len(),
        1
    );
}

#[test]
fn exact_regions_stay_inline_and_preserve_coverage_on_overflow() {
    let mut regions = ExactDirtyRegions::default();
    for x in (0..=8).map(|i| i * 10) {
        regions.mark(Rect::new(x, 0, 2, 2));
    }
    let mut rects = Vec::new();

    regions.prepare_into(&mut rects);

    assert_eq!(rects.len(), EXACT_DIRTY_REGION_CAPACITY);
    for x in (0..=8).map(|i| i * 10) {
        let original = Rect::new(x, 0, 2, 2);
        assert!(
            rects
                .iter()
                .any(|rect| rect.intersect(&original) == Some(original))
        );
    }
    assert!(!regions.is_empty());
    regions.acknowledge();
    assert!(regions.is_empty());
}

#[test]
fn acknowledgement_preserves_damage_received_after_preparation() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Dirty);
    assert!(matches!(
        VisualDirty::prepare(&mut world, entity),
        Some(VisualDirty::New)
    ));
    assert!(matches!(
        VisualDirty::prepare(&mut world, entity),
        Some(VisualDirty::Prepared)
    ));
    world.invalidate_visual(entity);
    VisualDirty::acknowledge(&mut world, entity);
    assert!(world.has::<VisualDirty>(entity));
    VisualDirty::prepare(&mut world, entity);
    VisualDirty::acknowledge(&mut world, entity);
    assert!(!world.has::<VisualDirty>(entity));

    let mut regions = ExactDirtyRegions::default();
    let mut rects = Vec::new();
    regions.mark(Rect::new(0, 0, 2, 2));
    regions.prepare_into(&mut rects);
    regions.mark(Rect::new(10, 0, 2, 2));
    regions.acknowledge();
    assert!(!regions.is_empty());
    rects.clear();
    regions.prepare_into(&mut rects);
    assert_eq!(rects.len(), 2);
    regions.acknowledge();
    assert!(regions.is_empty());
}

#[test]
fn affected_regions_share_summary_coverage_without_consuming_or_allocating() {
    let redraw = Rect::new(-4, 3, 8, 5);
    let shifted = Rect::new(20, 12, 30, 40);
    let plan = DirtyRegions {
        rects: alloc::vec![Rect::ZERO, redraw, Rect::new(1, 2, -1, 8)],
        shifts: alloc::vec![
            RegionShift {
                area: shifted,
                dx: Fixed::ZERO,
                dy: Fixed::from_int(3)
            },
            RegionShift {
                area: Rect::ZERO,
                dx: Fixed::ONE,
                dy: Fixed::ZERO
            },
        ],
        ..Default::default()
    };
    let before = (plan.rects.as_ptr(), plan.shifts.as_ptr());
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..3 {
                assert!(plan.affected_regions().eq([redraw, shifted]));
                assert_eq!(plan.bounding_rect(), Some(redraw.union(&shifted)));
            }
        }),
        0
    );
    assert_eq!((plan.rects.as_ptr(), plan.shifts.as_ptr()), before);
    assert_eq!((plan.rects.len(), plan.shifts.len()), (3, 2));

    let empty = DirtyRegions {
        rects: alloc::vec![Rect::ZERO],
        shifts: Vec::new(),
        ..Default::default()
    };
    assert_eq!(empty.affected_regions().next(), None);
    assert_eq!(empty.bounding_rect(), None);
}

#[crate::component]
struct DynamicFill;

struct DynamicFillColor(crate::types::Color);

#[crate::view(component = DynamicFill)]
fn render_dynamic_fill(_marker: component!(), color: res!(DynamicFillColor), paint: paint!()) {
    let area = paint.rect();
    let transform = paint.transform();
    let quad = paint.quad();
    paint.draw(&crate::render::DrawCommand::Fill {
        area,
        transform,
        quad,
        color: color.0,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

struct PendingLocalDamage {
    target: Entity,
    rect: Rect,
    armed: bool,
}

#[crate::system]
fn issue_local_damage(pending: res!(mut PendingLocalDamage), commands: commands!()) {
    if pending.armed {
        pending.armed = false;
        commands.invalidate_local_rect(pending.target, pending.rect);
    }
}

#[test]
fn invalidate_local_rect_maps_scroll_transform_clips_and_stays_zero_alloc() {
    use crate::app::{App, AppConfig};
    use crate::input::event::scroll::ScrollOffset;
    use crate::surface::framebuf::FramebufSurface;
    use crate::types::{Dimension, Transform};
    use crate::ui::layout::{LayoutStyle, Position};
    use crate::ui::widgets::WidgetTransform;
    use crate::ui::{Children, Parent};

    let mut app = App::builder(FramebufSurface::headless(200, 200))
        .config(AppConfig::default())
        .build();
    let root = app.spawn_root().id();

    let container = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(20)),
            top: Dimension::Px(Fixed::from_int(30)),
            width: Dimension::Px(Fixed::from_int(80)),
            height: Dimension::Px(Fixed::from_int(80)),
            ..LayoutStyle::default()
        })
        .clip_children(true)
        .id();
    app.world.insert(
        container,
        ScrollOffset {
            x: Fixed::from_int(5),
            y: Fixed::from_int(10),
        },
    );
    app.world.insert(container, Parent(root));

    let child = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(15)),
            top: Dimension::Px(Fixed::from_int(20)),
            width: Dimension::Px(Fixed::from_int(100)),
            height: Dimension::Px(Fixed::from_int(100)),
            ..LayoutStyle::default()
        })
        .id();
    app.world.insert(child, Parent(container));
    app.world.insert(container, Children(alloc::vec![child]));

    let scaled = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(120)),
            top: Dimension::Px(Fixed::from_int(20)),
            width: Dimension::Px(Fixed::from_int(40)),
            height: Dimension::Px(Fixed::from_int(40)),
            ..LayoutStyle::default()
        })
        .id();
    app.world.insert(
        scaled,
        WidgetTransform(Transform::scale(Fixed::from_int(2), Fixed::from_int(2))),
    );
    app.world.insert(scaled, Parent(root));
    app.world
        .insert(root, Children(alloc::vec![container, scaled]));

    app.render().unwrap();
    assert!(!app.world.has::<Dirty>(child));
    assert!(!app.world.has::<VisualDirty>(child));

    // Child screen origin is (20+15-5, 30+20-10) = (30, 40).
    // Local rect (50, 50, 60, 60) -> (80, 90, 60, 60), clipped by container (20, 30, 80, 80) -> (80, 90, 20, 20).
    let allocs = crate::test_support::tracked_allocations(|| {
        app.world
            .invalidate_local_rect(child, Rect::new(50, 50, 60, 60));
    });
    assert_eq!(allocs, 0, "invalidate_local_rect must allocate 0 bytes");
    assert!(!app.world.has::<Dirty>(child));
    assert!(!app.world.has::<VisualDirty>(child));
    assert!(!app.world.has::<Dirty>(container));

    let viewport = crate::types::Viewport::new(200, 200, Fixed::ONE);
    let plan =
        crate::ui::render_system::collect_dirty_regions(&mut app.world, root, &viewport).unwrap();
    assert_eq!(plan.rects, alloc::vec![Rect::new(80, 90, 20, 20)]);
    app.world
        .resource_mut::<ExactDirtyRegions>()
        .unwrap()
        .acknowledge();

    // Empty or completely clipped local rects are no-ops.
    app.world
        .invalidate_local_rect(child, Rect::new(0, 0, 0, 10));
    app.world
        .invalidate_local_rect(child, Rect::new(200, 200, 10, 10));
    assert!(
        app.world
            .resource::<ExactDirtyRegions>()
            .unwrap()
            .is_empty()
    );

    // 2x centered scale around (140, 40) maps local (20, 20, 10, 10) -> (140, 40, 20, 20).
    app.world
        .invalidate_local_rect(scaled, Rect::new(20, 20, 10, 10));
    let plan =
        crate::ui::render_system::collect_dirty_regions(&mut app.world, root, &viewport).unwrap();
    assert_eq!(plan.rects, alloc::vec![Rect::new(140, 40, 20, 20)]);
}

#[test]
fn commands_invalidate_local_rect_preserves_offscreen_render_coherence() {
    use crate::app::{App, AppConfig};
    use crate::surface::FramebufferAccess;
    use crate::surface::framebuf::FramebufSurface;
    use crate::types::{Color, Dimension};
    use crate::ui::layout::{LayoutStyle, Position};
    use crate::ui::{Children, OffscreenGeneration, OffscreenRender, Parent};

    let red = Color::rgb(255, 0, 0);
    let blue = Color::rgb(0, 0, 255);
    let green = Color::rgb(0, 255, 0);

    let mut app = App::builder(FramebufSurface::headless(64, 64))
        .config(AppConfig::default().offscreen_pool_budget(64 * 1024))
        .build();
    app.with_widget(render_dynamic_fill::view());
    app.world.insert_resource(DynamicFillColor(red));

    let root = app.spawn_root().id();
    let cached = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(8)),
            top: Dimension::Px(Fixed::from_int(8)),
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..LayoutStyle::default()
        })
        .id();
    app.world.insert(cached, OffscreenRender::new());
    app.world.insert(cached, Parent(root));

    let fill = crate::ui::builder::WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::ZERO),
            top: Dimension::Px(Fixed::ZERO),
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..LayoutStyle::default()
        })
        .id();
    app.world.insert(fill, DynamicFill);
    app.world.insert(fill, Parent(cached));
    app.world.insert(cached, Children(alloc::vec![fill]));
    app.world.insert(root, Children(alloc::vec![cached]));

    app.world.insert_resource(PendingLocalDamage {
        target: fill,
        rect: Rect::new(0, 0, 32, 32),
        armed: false,
    });
    app.add_system(issue_local_damage::system());

    app.render().unwrap();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(20, 20),
        red
    );
    let gen_after_first = app
        .world
        .get::<OffscreenGeneration>(cached)
        .map_or(0, |g| g.0);

    // Mutate fill color without Dirty/VisualDirty and damage via Commands::invalidate_local_rect.
    app.world.resource_mut::<DynamicFillColor>().unwrap().0 = blue;
    app.world
        .resource_mut::<PendingLocalDamage>()
        .unwrap()
        .armed = true;
    app.update_tick();
    assert!(!app.world.has::<Dirty>(fill));
    assert!(!app.world.has::<VisualDirty>(fill));
    assert!(!app.world.has::<Dirty>(cached));
    assert!(!app.world.has::<VisualDirty>(cached));
    assert_eq!(
        app.world.get::<OffscreenGeneration>(cached).map(|g| g.0),
        Some(gen_after_first + 1)
    );

    app.render().unwrap();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(20, 20),
        blue,
        "OffscreenRender ancestor must re-render on Commands::invalidate_local_rect"
    );

    // Steady-state subsequent invalidation allocates 0 bytes and updates pixels again.
    app.world.resource_mut::<DynamicFillColor>().unwrap().0 = green;
    let allocs = crate::test_support::tracked_allocations(|| {
        app.world
            .invalidate_local_rect(fill, Rect::new(0, 0, 32, 32));
    });
    assert_eq!(allocs, 0);
    assert_eq!(
        app.world.get::<OffscreenGeneration>(cached).map(|g| g.0),
        Some(gen_after_first + 2)
    );
    app.render().unwrap();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(20, 20),
        green
    );
}

#[test]
fn with_rects_only_reserves_rects_without_scratch_or_shifts() {
    let plan = DirtyRegions::with_rects_only(16);
    assert_eq!(plan.rects.capacity(), 16);
    assert!(plan.rects.is_empty());
    assert_eq!(plan.scratch.capacity(), 0);
    assert_eq!(plan.shifts.capacity(), 0);
}
