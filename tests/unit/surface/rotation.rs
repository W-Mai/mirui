use super::*;
use crate::app::App;
use crate::surface::Surface;
use crate::surface::framebuf::FramebufSurface;

#[test]
fn display_rotation_group_laws_and_safe_area_permutations() {
    assert_eq!(DisplayRotation::from_u8(0), Some(DisplayRotation::Deg0));
    assert_eq!(DisplayRotation::from_u8(1), Some(DisplayRotation::Deg90));
    assert_eq!(DisplayRotation::from_u8(2), Some(DisplayRotation::Deg180));
    assert_eq!(DisplayRotation::from_u8(3), Some(DisplayRotation::Deg270));
    assert_eq!(DisplayRotation::from_u8(4), None);

    let all = [
        DisplayRotation::Deg0,
        DisplayRotation::Deg90,
        DisplayRotation::Deg180,
        DisplayRotation::Deg270,
    ];
    for r in all {
        assert_eq!(r.cw().ccw(), r);
        assert_eq!(r.ccw().cw(), r);
        assert_eq!(r.cw().cw(), r.opposite());
        assert_eq!(r.opposite().opposite(), r);
        assert_eq!(r.cw().cw().cw().cw(), r);
        assert_eq!(r.is_transposed(), r.degrees() == 90 || r.degrees() == 270);
    }

    let base = SafeAreaInsets {
        top: Fixed::from_int(10),
        right: Fixed::from_int(20),
        bottom: Fixed::from_int(30),
        left: Fixed::from_int(40),
    };
    let r90 = DisplayRotation::Deg90.rotate_safe_area(base);
    assert_eq!(
        r90,
        SafeAreaInsets {
            top: Fixed::from_int(20),
            right: Fixed::from_int(30),
            bottom: Fixed::from_int(40),
            left: Fixed::from_int(10),
        }
    );
    assert_eq!(
        DisplayRotation::Deg90.rotate_safe_area(r90),
        DisplayRotation::Deg180.rotate_safe_area(base)
    );
    assert_eq!(
        DisplayRotation::Deg90.rotate_safe_area(DisplayRotation::Deg180.rotate_safe_area(base)),
        DisplayRotation::Deg270.rotate_safe_area(base)
    );
    assert_eq!(
        DisplayRotation::Deg90.rotate_safe_area(DisplayRotation::Deg270.rotate_safe_area(base)),
        base
    );
}

#[test]
fn pixel_point_and_rect_transforms_are_exact_inverses_on_rect_and_square_panels() {
    for (pw, ph) in [(320u16, 240u16), (480u16, 480u16), (128u16, 64u16)] {
        for rot in [
            DisplayRotation::Deg0,
            DisplayRotation::Deg90,
            DisplayRotation::Deg180,
            DisplayRotation::Deg270,
        ] {
            let (lw, lh) = rot.rotate_size(pw, ph);
            for (lx, ly) in [
                (0, 0),
                (lw - 1, 0),
                (0, lh - 1),
                (lw - 1, lh - 1),
                (lw / 3, lh / 2),
            ] {
                let (px, py) = rot.rotate_pixel(lx, ly, pw, ph).unwrap();
                assert_eq!(rot.unrotate_pixel(px, py, pw, ph), Some((lx, ly)));
                // Continuous center-of-pixel unrotate matches discrete pixel center.
                let half = Fixed::from_ratio(1, 2);
                let (fx, fy) = rot.unrotate_point(
                    Fixed::from(px) + half,
                    Fixed::from(py) + half,
                    Fixed::from(pw),
                    Fixed::from(ph),
                );
                assert_eq!(fx, Fixed::from(lx) + half);
                assert_eq!(fy, Fixed::from(ly) + half);
            }
            assert_eq!(rot.rotate_pixel(lw, 0, pw, ph), None);
            assert_eq!(rot.unrotate_pixel(pw, 0, pw, ph), None);

            let rect = PhysicalRect::new(lw / 4, lh / 5, (lw / 3).max(1), (lh / 4).max(1)).unwrap();
            let phys = rot.rotate_physical_rect(rect, pw, ph).unwrap();
            assert_eq!(rot.unrotate_physical_rect(phys, pw, ph), Some(rect));
            // Verify corners of rect land inside phys.
            let (px0, py0) = rot.rotate_pixel(rect.x(), rect.y(), pw, ph).unwrap();
            let (px1, py1) = rot
                .rotate_pixel(
                    rect.x() + rect.width() - 1,
                    rect.y() + rect.height() - 1,
                    pw,
                    ph,
                )
                .unwrap();
            assert_eq!(px0.min(px1), phys.x());
            assert_eq!(py0.min(py1), phys.y());
            assert_eq!(px0.max(px1) - px0.min(px1) + 1, phys.width());
            assert_eq!(py0.max(py1) - py0.min(py1) + 1, phys.height());
        }
    }
}

#[test]
fn rotation_host_and_control_track_generations_and_drop_cleanly() {
    let host = DisplayRotationHost::new(DisplayRotation::Deg0);
    let ctrl = host.control();
    assert_eq!(ctrl.state_untracked().actual, DisplayRotation::Deg0);

    ctrl.request_rotation(DisplayRotation::Deg90).unwrap();
    let req1 = host.take_request().unwrap();
    assert_eq!(req1.rotation(), DisplayRotation::Deg90);

    // Supersede req1 before completion; stale completion must be ignored.
    ctrl.request_rotation(DisplayRotation::Deg180).unwrap();
    host.complete(req1, Ok(DisplayRotation::Deg90));
    assert_eq!(ctrl.state_untracked().actual, DisplayRotation::Deg0);
    assert_eq!(
        ctrl.state_untracked().requested,
        Some(DisplayRotation::Deg180)
    );

    let req2 = host.take_request().unwrap();
    host.complete(req2, Ok(DisplayRotation::Deg180));
    assert_eq!(ctrl.state_untracked().actual, DisplayRotation::Deg180);
    assert_eq!(ctrl.state_untracked().requested, None);
    assert_eq!(ctrl.state_untracked().error, None);

    drop(host);
    assert_eq!(
        ctrl.request_rotation(DisplayRotation::Deg270),
        Err(DisplayRotationError::Unavailable)
    );
    assert!(!ctrl.state_untracked().available);
}

#[test]
fn app_and_framebuf_surface_rotate_in_place_on_rect_and_square_displays() {
    let base_safe = SafeAreaInsets {
        top: Fixed::from_int(12),
        right: Fixed::ZERO,
        bottom: Fixed::from_int(4),
        left: Fixed::ZERO,
    };
    let surface = FramebufSurface::builder(320, 240, |_, _| {})
        .safe_area_insets(base_safe)
        .build();
    let mut app = App::new(surface);
    let _root = app.spawn_root().id();

    app.step();
    app.render().unwrap();
    assert_eq!(app.viewport().logical_size(), (320, 240));
    assert_eq!(app.display_rotation(), DisplayRotation::Deg0);

    // Queue via commands-equivalent World resource to verify frame-boundary commit.
    app.world
        .insert_resource(PendingDisplayRotation(DisplayRotation::Deg90));
    app.step();
    app.render().unwrap();

    assert_eq!(app.display_rotation(), DisplayRotation::Deg90);
    assert_eq!(
        app.world
            .resource::<DisplayRotationSignal>()
            .unwrap()
            .get_untracked(),
        DisplayRotation::Deg90
    );
    assert_eq!(app.viewport().logical_size(), (240, 320));
    assert_eq!(app.backend.physical_size(), (240, 320));
    assert_eq!(
        app.world
            .resource::<crate::surface::SafeAreaSignal>()
            .unwrap()
            .get_untracked(),
        DisplayRotation::Deg90.rotate_safe_area(base_safe)
    );

    // Square display (480x480 @ 2x) keeps logical 240x240 yet still updates rotation signal.
    let sq = FramebufSurface::builder(480, 480, |_, _| {})
        .scale(Fixed::from_int(2))
        .build();
    let mut sq_app = App::new(sq);
    let _sq_root = sq_app.spawn_root().id();
    sq_app.step();
    sq_app.render().unwrap();
    assert!(sq_app.set_display_rotation(DisplayRotation::Deg270));
    assert_eq!(sq_app.viewport().logical_size(), (240, 240));
    assert_eq!(
        sq_app
            .world
            .resource::<DisplayRotationSignal>()
            .unwrap()
            .get_untracked(),
        DisplayRotation::Deg270
    );
}

#[test]
fn pending_display_rotation_updates_viewport_before_snapshot_render_and_dirty_plan() {
    let surface = FramebufSurface::builder(64, 96, |_, _| {}).build();
    let mut app = App::new(surface);
    let _root = app.spawn_root().id();
    app.step();

    // Queue a non-square 90° rotation via PendingDisplayRotation (same resource used by
    // `commands.set_display_rotation`) and invoke `snapshot()` directly without a prior `step()`.
    app.world
        .insert_resource(PendingDisplayRotation(DisplayRotation::Deg90));
    let tex = app
        .snapshot()
        .expect("snapshot must succeed after pending non-square rotation")
        .expect("non-empty snapshot");
    assert_eq!((tex.width, tex.height), (96, 64));
    assert_eq!(app.display_rotation(), DisplayRotation::Deg90);

    // Queue 180° back to portrait and verify direct `render()` and `render_dirty()` stay aligned.
    app.world
        .insert_resource(PendingDisplayRotation(DisplayRotation::Deg180));
    app.render().expect("render after pending rotation");
    assert_eq!(app.backend.viewport().physical_size(), (64, 96));

    app.world
        .insert_resource(PendingDisplayRotation(DisplayRotation::Deg270));
    app.render_dirty()
        .expect("render_dirty after pending rotation");
    assert_eq!(app.backend.viewport().physical_size(), (96, 64));
}
