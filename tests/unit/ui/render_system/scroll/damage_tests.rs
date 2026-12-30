use super::*;

#[test]
fn visual_border_radius_changes_scroll_transfer_eligibility() {
    use crate::ui::property::{PropertyChange, apply_to_world, prop};

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(
        entity,
        Style {
            clip_children: true,
            ..Style::default()
        },
    );

    assert!(children_are_transferable(&world, entity));
    for (radius, transferable) in [(Fixed::from_int(8), false), (Fixed::ZERO, true)] {
        assert_eq!(
            apply_to_world::<prop::BorderRadius>(&mut world, entity, radius),
            PropertyChange::Visual,
        );
        assert_eq!(children_are_transferable(&world, entity), transferable);
    }
}

#[test]
fn later_fixed_siblings_restore_pixels_displaced_by_scroll_transfers() {
    use crate::prelude::*;
    use crate::surface::FramebufferAccess;
    let mut app = App::headless(100, 80);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: 1) {
                Column (id: "scroller", width: 100, height: 80, clip_children: true) [
                    ScrollOffset::default(),
                ] {
                    Row (width: 300, height: 160, shrink: 0) {
                        View (
                            width: 100,
                            height: 160,
                            shrink: 0,
                            bg_color: Color::rgb(180, 20, 40)
                        )
                        View (
                            width: 100,
                            height: 160,
                            shrink: 0,
                            bg_color: Color::rgb(20, 160, 50)
                        )
                        View (
                            width: 100,
                            height: 160,
                            shrink: 0,
                            bg_color: Color::rgb(40, 60, 200)
                        )
                    }
                }
                View (
                    position: Position::Absolute,
                    left: 48,
                    top: 0,
                    width: 4,
                    height: 80,
                    bg_color: Color::rgba(200, 220, 240, 100)
                )
            }
        }
    });
    app.render().unwrap();
    let scroller = app.world.find_by_id("scroller").unwrap();
    for (x, y) in [(20, 0), (40, 12), (80, 40), (120, 0), (60, 16), (0, 0)] {
        app.world.insert(
            scroller,
            ScrollOffset {
                x: x.into(),
                y: y.into(),
            },
        );
        app.world.invalidate_visual(scroller);
        app.render_dirty().unwrap();
        let actual = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert!(
            actual == app.backend.framebuffer().read_pixels().unwrap().bytes(),
            "fixed sibling differs at ({x}, {y})"
        );
    }
}

#[test]
fn scroll_tracking_reopens_for_new_offsets_and_retires_painted_baselines() {
    use crate::prelude::*;
    use crate::surface::FramebufferAccess;

    let mut app = App::headless(40, 30);
    let root = app.spawn_root().id();
    let scroller = app.compose(root, |cx| {
        ui! {
            Column (width: 40, height: 30, clip_children: true) {
                View (height: 20, shrink: 0, bg_color: Color::rgb(180, 20, 40))
                View (height: 40, shrink: 0, bg_color: Color::rgb(20, 160, 50))
            }
        }
    });
    app.render().unwrap();
    assert!(!needs_tracking(&app.world));

    for offset in [Fixed::from_int(17), Fixed::from_ratio(7, 2)] {
        app.world.insert(
            scroller,
            ScrollOffset {
                x: Fixed::ZERO,
                y: offset,
            },
        );
        app.world.invalidate_visual(scroller);
        assert!(needs_tracking(&app.world));
        assert!(app.world.get::<PaintedScroll>(scroller).is_none());
        app.render_dirty().unwrap();
        let scrolled = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            scrolled,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );

        app.world.remove::<ScrollOffset>(scroller);
        app.world.invalidate_visual(scroller);
        assert!(needs_tracking(&app.world));
        assert!(app.world.get::<PaintedScroll>(scroller).is_some());
        app.render_dirty().unwrap();
        assert!(!needs_tracking(&app.world));
        let unscrolled = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            unscrolled,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
        assert!(scrolled != unscrolled);
    }
}

#[crate::compose]
fn scroll_scene(radius: u16) {
    use crate::prelude::*;
    ui! {
        View (width: 90, height: 60, border_radius: radius, clip_children: true) {
            Column (id: "scroll", width: 80, height: 50, clip_children: true) [
                ScrollOffset::default(),
            ] {
                View (id: "cached", height: 30, bg_color: Color::rgb(200, 40, 30)) [
                    crate::ui::OffscreenRender::default(),
                ]
                View (height: 30, bg_color: Color::rgb(30, 180, 50))
                View (height: 30, bg_color: Color::rgb(40, 60, 200))
            }
        }
    };
}

#[test]
fn nontransferable_scroll_repaints_descendants_from_the_painted_offset() {
    use crate::surface::FramebufferAccess;
    for radius in [0, 8] {
        let mut app =
            crate::app::App::builder(crate::surface::framebuf::FramebufSurface::headless(100, 80))
                .config(crate::app::AppConfig::default().offscreen_pool_budget(32 * 1024))
                .build();
        let root = app.spawn_root().id();
        app.compose(root, scroll_scene(radius));
        app.render().unwrap();
        let list = app.world.find_by_id("scroll").unwrap();
        let cached = app.world.find_by_id("cached").unwrap();
        let generation = app
            .world
            .get::<crate::ui::OffscreenGeneration>(cached)
            .unwrap()
            .0;
        for offset in [Fixed::from_ratio(7, 2), 75.into(), (-6).into(), 0.into()] {
            let painted = app.world.get::<PaintedScroll>(list).unwrap().offset;
            for target in [offset + Fixed::ONE, offset] {
                app.world.get_mut::<ScrollOffset>(list).unwrap().y = target;
                app.world.invalidate_visual(list);
                for _ in 0..2 {
                    assert!(!app.dirty_regions().unwrap().is_empty());
                    assert_eq!(
                        app.world.get::<PaintedScroll>(list).unwrap().offset,
                        painted
                    );
                }
            }
            app.render_dirty().unwrap();
            let dirty = app
                .backend
                .framebuffer()
                .read_pixels()
                .unwrap()
                .bytes()
                .to_vec();
            app.render().unwrap();
            assert!(
                dirty == app.backend.framebuffer().read_pixels().unwrap().bytes(),
                "radius={radius}, offset={offset:?}"
            );
            assert_eq!(
                app.world
                    .get::<crate::ui::OffscreenGeneration>(cached)
                    .unwrap()
                    .0,
                generation
            );
        }
        app.world.get_mut::<ScrollOffset>(list).unwrap().y = 10.into();
        app.world.invalidate_visual(list);
        app.render_dirty().unwrap();
        let cycle = |app: &mut crate::app::App<_>| {
            for offset in [Fixed::from_ratio(7, 2), 10.into()] {
                app.world.get_mut::<ScrollOffset>(list).unwrap().y = offset;
                app.world.invalidate_visual(list);
                app.dirty_regions().unwrap();
                app.render_dirty().unwrap();
            }
        };
        cycle(&mut app);
        assert_eq!(
            crate::test_support::tracked_allocations(|| cycle(&mut app)),
            0
        );
        app.world.remove::<ScrollOffset>(list);
        app.world.invalidate_visual(list);
        app.render_dirty().unwrap();
        let dirty = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert!(dirty == app.backend.framebuffer().read_pixels().unwrap().bytes());
        assert!(!app.world.has::<PaintedScroll>(list));
    }
}

#[test]
fn ordered_transfers_keep_disconnected_survivors_and_reuse_stack_storage() {
    let shifts = [
        RegionShift {
            area: Rect::new(5, 0, 10, 10),
            dx: 0.into(),
            dy: 3.into(),
        },
        RegionShift {
            area: Rect::new(0, 0, 24, 24),
            dx: 2.into(),
            dy: 1.into(),
        },
    ];
    let run = || {
        let mapped = map_painted_damage(Rect::new(0, 0, 20, 10), &shifts);
        assert_eq!(mapped.as_slice().len(), 3);
        for y in 0..14 {
            for x in 0..24 {
                let covered = mapped
                    .as_slice()
                    .iter()
                    .any(|rect| rect.intersect(&Rect::new(x, y, 1, 1)).is_some());
                let expected = (2..22).contains(&x)
                    && (1..11).contains(&y)
                    && (!(7..17).contains(&x) || y >= 4);
                assert_eq!(covered, expected, "({x}, {y})");
            }
        }
    };
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..16 {
                run();
            }
        }),
        0
    );
}

#[test]
fn mapped_damage_covers_surviving_pixels_through_ordered_transfers() {
    let shifts = [
        RegionShift {
            area: Rect::new(4, 4, 12, 12),
            dx: (-3).into(),
            dy: 2.into(),
        },
        RegionShift {
            area: Rect::new(0, 0, 24, 24),
            dx: 2.into(),
            dy: (-4).into(),
        },
    ];
    for y in -2..24 {
        for x in -2..24 {
            let rect = Rect::new(x, y, 5, 7);
            let mapped = map_painted_damage(rect, &shifts);
            for py in y..y + 7 {
                for px in x..x + 5 {
                    let mut pixel = Some(Rect::new(px, py, 1, 1));
                    for shift in &shifts {
                        pixel = pixel.and_then(|pixel| {
                            if pixel.intersect(&shift.area).is_none() {
                                return Some(pixel);
                            }
                            Rect {
                                x: pixel.x + shift.dx,
                                y: pixel.y + shift.dy,
                                ..pixel
                            }
                            .intersect(&shift.area)
                        });
                    }
                    if let Some(pixel) = pixel {
                        assert!(
                            mapped
                                .as_slice()
                                .iter()
                                .any(|mapped| mapped.intersect(&pixel) == Some(pixel))
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn follow_contour_vertical_scroll_reuses_straight_band_and_repaints_curved_edges() {
    use crate::input::event::scroll::ScrollConfig;
    use crate::prelude::*;
    use crate::surface::framebuf::FramebufSurface;
    use crate::surface::{FramebufferAccess, SafeAreaInsets};
    use crate::ui::{FollowContour, IgnoreSafeArea};

    let surface = FramebufSurface::builder(96, 128, |_, _| {})
        .scale(Fixed::from_int(2))
        .screen_radius(Fixed::from_int(12))
        .screen_insets(SafeAreaInsets::uniform(Fixed::from_int(1)))
        .build();
    let mut app = App::builder(surface).manual_clock().build();
    let root = app.spawn_root().bg_color(Color::rgb(14, 18, 28)).id();
    app.world.insert(root, IgnoreSafeArea::all());
    let scroller = app.compose(root, |cx| {
        ui! {
            Column (id: "contour_scroll", width: Dimension::FULL, height: Dimension::FULL, gap: 3, clip_children: true) [
                ScrollConfig::default(),
                ScrollOffset::default(),
                FollowContour::new(),
            ] {
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(120, 234, 197))
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(137, 193, 255))
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(197, 168, 252))
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(255, 168, 128))
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(255, 211, 103))
                View (width: Dimension::FULL, height: 18, shrink: 0, border_radius: 4, bg_color: Color::rgb(251, 151, 184))
            }
        }
    });
    app.render().unwrap();

    let painted = *app.world.get::<PaintedScroll>(scroller).unwrap();
    let expected_band = Rect::new(0, 13, 48, 38);
    assert!(painted.reusable);
    assert_eq!(painted.area, expected_band);
    assert_eq!(painted.full_area, Rect::new(0, 0, 48, 64));

    // Vertical scroll produces a straight-band shift while preserving curved top/bottom damage.
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(5);
    app.world.invalidate_visual(scroller);
    let plan = app.dirty_regions().unwrap();
    assert_eq!(plan.shifts.len(), 1);
    assert_eq!(plan.shifts[0].area, expected_band);
    assert_eq!(plan.shifts[0].dx, Fixed::ZERO);
    assert_eq!(plan.shifts[0].dy, Fixed::from_int(-5));
    let top_curve = Rect::new(0, 0, 48, 13);
    let bottom_curve = Rect::new(0, 51, 48, 13);
    assert!(
        plan.rects
            .iter()
            .any(|r| r.intersect(&top_curve) == Some(top_curve)),
        "top curved edge must be marked dirty: {:?}",
        plan.rects
    );
    assert!(
        plan.rects
            .iter()
            .any(|r| r.intersect(&bottom_curve) == Some(bottom_curve)),
        "bottom curved edge must be marked dirty: {:?}",
        plan.rects
    );

    // Pixel-exact match against full render across forward and backward steps.
    for offset in [5, 11, 19, 12, 0] {
        app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(offset);
        app.world.invalidate_visual(scroller);
        app.render_dirty().unwrap();
        let actual = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            actual,
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            "contour straight-band scroll mismatch at offset={offset}"
        );
    }

    // Horizontal motion on a VerticalOnly contour scroller refuses scroll-blit shift.
    let mut moved = painted;
    moved.offset.x = Fixed::from_int(2);
    assert!(
        moved
            .shift_from(painted, Some(Point::ZERO), Fixed::from_int(2))
            .is_none()
    );

    // Steady-state scroll incurs zero heap allocations.
    let cycle = |app: &mut App<_>| {
        for offset in [4, 8, 12, 8] {
            app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(offset);
            app.world.invalidate_visual(scroller);
            app.render_dirty().unwrap();
        }
    };
    cycle(&mut app);
    assert_eq!(
        crate::test_support::tracked_allocations(|| cycle(&mut app)),
        0
    );
}
