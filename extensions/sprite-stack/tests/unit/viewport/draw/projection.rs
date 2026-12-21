use super::*;

impl<'a> ObjectProjection<'a> {
    pub(in crate::viewport::draw) fn new(camera: &'a ViewProjection, pose: Pose) -> Self {
        Self {
            camera,
            instance: InstancePose::new(pose),
        }
    }
}
use crate::raster::{Frame, Workspace};

#[test]
fn crossing_the_eye_plane_clips_faces_and_preserves_projective_depth() {
    let camera = ViewProjection::horizontal(
        Projection {
            perspective: Fixed64::from_ratio(1, 8),
            slope: Fixed::ZERO,
            scale: Fixed::from_int(6),
            center: [Fixed::from_int(16); 2],
        },
        [Fixed::ZERO; 3],
        [Fixed::ZERO, Fixed::ONE],
        Fixed::from_int(32),
    );
    let object = ObjectProjection::new(&camera, Pose::default());
    let mut frame = Frame::new(32, 32).unwrap();
    let mut work = Workspace::new(32, 32).unwrap();
    work.with_canvas(&mut frame, |tile| {
        tile.clear_depth();
        let q = |v: [i32; 3]| v.map(Fixed::from_int);
        object.quad(
            tile,
            [[-1, -4, -10], [2, -4, 8], [2, 4, 8], [-1, 4, -10]].map(q),
            u32::MAX,
        );
        // At pixel center x=16.5 the ray has x=(1+z/8)/12 and the face has z=6*x-4.
        let depth = tile.sample_depth(16, 16).unwrap();
        assert!(
            (depth - Fixed::from_ratio(-56, 15)).abs() < Fixed::from_ratio(1, 10),
            "{depth:?}"
        );
        let i = tile.color.index(16, 16);
        object.quad(
            tile,
            [[-8, -8, -9], [8, -8, -9], [8, 8, -9], [-8, 8, -9]].map(q),
            0xff0000ff,
        );
        assert_eq!(tile.get(i), u32::MAX);
    });
}

#[test]
fn project_and_unproject_horizontal_plane_round_trip_across_yaw_pitch_roll_and_slope() {
    use crate::allocations;

    let cameras = [
        // Orthographic with yaw + pitch + roll
        ViewProjection::from_camera(
            Camera {
                center: [Fixed::from_int(10), Fixed::from_int(4), Fixed::from_int(-6)],
                yaw_deg: Fixed::from_int(30),
                pitch_deg: Fixed::from_int(40),
                roll_deg: Fixed::from_int(15),
                scale: Fixed::from_int(3),
                focal_distance: None,
                range: Fixed::from_int(128),
            },
            [320, 180],
        )
        .unwrap(),
        // Perspective with yaw + pitch + roll
        ViewProjection::from_camera(
            Camera {
                center: [Fixed::from_int(-8), Fixed::from_int(5), Fixed::from_int(12)],
                yaw_deg: Fixed::from_int(-42),
                pitch_deg: Fixed::from_int(35),
                roll_deg: Fixed::from_int(-20),
                scale: Fixed::from_int(2),
                focal_distance: Some(Fixed::from_int(120)),
                range: Fixed::from_int(128),
            },
            [320, 180],
        )
        .unwrap(),
        // Perspective with non-zero Projection::slope
        ViewProjection::from_plane(
            Camera {
                center: [Fixed::from_int(3), Fixed::from_int(12), Fixed::from_int(-5)],
                yaw_deg: Fixed::from_int(18),
                pitch_deg: Fixed::from_int(20),
                roll_deg: Fixed::ZERO,
                scale: Fixed::from_int(2),
                focal_distance: Some(Fixed::from_int(100)),
                range: Fixed::from_int(128),
            },
            Projection {
                perspective: Fixed64::from_ratio(1, 100),
                slope: Fixed::from_ratio(1, 8),
                scale: Fixed::from_int(2),
                center: [Fixed::from_int(160), Fixed::from_int(90)],
            },
        ),
    ];

    let plane_y = Fixed::from_int(2);
    let world_points = [
        [Fixed::from_int(0), plane_y, Fixed::from_int(0)],
        [Fixed::from_int(24), plane_y, Fixed::from_int(18)],
        [Fixed::from_int(-15), plane_y, Fixed::from_int(32)],
        [Fixed::from_int(12), plane_y, Fixed::from_int(-14)],
    ];

    let allocs = allocations::tracked_allocations(|| {
        for (ci, vp) in cameras.iter().enumerate() {
            for world in world_points {
                let projected = vp
                    .project_world(world)
                    .expect("visible world point should project");
                let recovered = vp
                    .unproject_horizontal_plane(projected.point, plane_y)
                    .expect("projected plane point should unproject");
                assert_eq!(recovered[1], plane_y);
                assert!(
                    (recovered[0] - world[0]).abs() <= Fixed::ONE
                        && (recovered[2] - world[2]).abs() <= Fixed::ONE,
                    "camera {ci}: world={world:?} projected={projected:?} recovered={recovered:?}"
                );
            }
        }
    });
    assert_eq!(allocs, 0, "projection and unprojection must not allocate");
}

#[test]
fn project_to_viewport_matches_frame_point_inverse_for_native_and_integer() {
    use core::num::NonZeroU16;

    let vp = ViewProjection::from_camera(
        Camera {
            yaw_deg: Fixed::from_int(20),
            pitch_deg: Fixed::from_int(45),
            roll_deg: Fixed::from_int(12),
            scale: Fixed::from_int(2),
            focal_distance: Some(Fixed::from_int(90)),
            ..Camera::default()
        },
        [160, 90],
    )
    .unwrap();
    let world = [Fixed::from_int(12), Fixed::from_int(4), Fixed::from_int(18)];
    let frame_proj = vp.project_world(world).unwrap();
    let viewport = Rect::new(
        Fixed::from_int(10),
        Fixed::from_int(20),
        Fixed::from_int(320),
        Fixed::from_int(180),
    );

    for frame_size in [
        FrameSize::stretch([160, 90]),
        FrameSize::integer([160, 90], NonZeroU16::new(2).unwrap()),
    ] {
        let on_viewport = vp.project_to_viewport(world, viewport, frame_size).unwrap();
        let back = frame_size.frame_point(viewport, on_viewport.point).unwrap();
        assert!(
            (back.x - frame_proj.point.x).abs() <= Fixed::from_ratio(1, 32)
                && (back.y - frame_proj.point.y).abs() <= Fixed::from_ratio(1, 32),
            "frame_size={frame_size:?} frame={:?} back={back:?}",
            frame_proj.point
        );
        assert_eq!(on_viewport.depth, frame_proj.depth);
    }
}

#[test]
fn project_segment_clips_against_near_plane_and_rejects_behind_camera() {
    let vp = ViewProjection::from_camera(
        Camera {
            center: [Fixed::ZERO; 3],
            yaw_deg: Fixed::ZERO,
            pitch_deg: Fixed::ZERO,
            roll_deg: Fixed::ZERO,
            scale: Fixed::from_int(4),
            focal_distance: Some(Fixed::from_int(10)),
            range: Fixed::from_int(64),
        },
        [64, 64],
    )
    .unwrap();

    // Wholly behind eye (z < -10): returns None.
    assert!(
        vp.project_segment(
            [Fixed::ZERO, Fixed::ZERO, Fixed::from_int(-20)],
            [Fixed::from_int(2), Fixed::ZERO, Fixed::from_int(-15)],
        )
        .is_none()
    );

    // Crossing near plane (z = -20 behind eye to z = +10 in front): returns Some with clipped start.
    let [start, end] = vp
        .project_segment(
            [Fixed::ZERO, Fixed::ZERO, Fixed::from_int(-20)],
            [Fixed::from_int(3), Fixed::ZERO, Fixed::from_int(10)],
        )
        .expect("segment crossing near plane should clip cleanly");
    assert!(start.depth < end.depth);
    assert!(start.depth > Fixed::from_int(-10));
    let expected_end = vp
        .project_world([Fixed::from_int(3), Fixed::ZERO, Fixed::from_int(10)])
        .unwrap();
    assert_eq!(end, expected_end);
}

#[test]
fn horizon_y_and_eye_position_handle_perspective_slope_overhead_and_roll() {
    // Orthographic: no finite eye and no horizon.
    let ortho = ViewProjection::from_camera(Camera::default(), [100, 80]).unwrap();
    assert!(ortho.eye_position().is_none());
    assert!(ortho.horizon_y().is_none());

    // Overhead perspective (pitch = 90): cos(pitch) == 0 -> horizon_y is None, eye is above center.
    let overhead = ViewProjection::from_camera(
        Camera {
            focal_distance: Some(Fixed::from_int(50)),
            ..Camera::overhead()
        },
        [100, 80],
    )
    .unwrap();
    assert!(overhead.horizon_y().is_none());
    let eye = overhead.eye_position().unwrap();
    assert!(
        eye[0].abs() <= Fixed::ONE
            && (eye[1] - Fixed::from_int(50)).abs() <= Fixed::ONE
            && eye[2].abs() <= Fixed::ONE,
        "overhead eye={eye:?}"
    );

    // Rolled perspective: horizon is tilted -> horizon_y returns None.
    let rolled = ViewProjection::from_camera(
        Camera {
            pitch_deg: Fixed::from_int(20),
            roll_deg: Fixed::from_int(15),
            focal_distance: Some(Fixed::from_int(80)),
            ..Camera::default()
        },
        [100, 80],
    )
    .unwrap();
    assert!(rolled.horizon_y().is_none());

    // Perspective with pitch + slope: unprojected ray at horizon_y is horizontal (dir.y == 0),
    // and clicking above the horizon returns None for ground below the eye.
    let sloped = ViewProjection::from_plane(
        Camera {
            center: [Fixed::ZERO, Fixed::from_int(10), Fixed::ZERO],
            yaw_deg: Fixed::ZERO,
            pitch_deg: Fixed::from_int(20),
            roll_deg: Fixed::ZERO,
            scale: Fixed::from_int(2),
            focal_distance: Some(Fixed::from_int(60)),
            range: Fixed::from_int(100),
        },
        Projection {
            perspective: Fixed64::from_ratio(1, 60),
            slope: Fixed::from_ratio(1, 10),
            scale: Fixed::from_int(2),
            center: [Fixed::from_int(100), Fixed::from_int(80)],
        },
    );
    let hy = sloped
        .horizon_y()
        .expect("unrolled perspective has horizon");
    let ray = sloped
        .unproject_ray(Point::new(Fixed::from_int(100), hy))
        .unwrap();
    assert!(
        ray.direction[1].abs() <= Fixed64::from_ratio(1, 32),
        "ray at horizon_y={hy:?} must be horizontal, got ray={ray:?}"
    );
    // Above the horizon (smaller screen y) cannot hit ground below camera.
    assert!(
        sloped
            .unproject_horizontal_plane(
                Point::new(Fixed::from_int(100), hy - Fixed::from_int(20)),
                Fixed::ZERO
            )
            .is_none()
    );
    // Eye position accounts for slope != 0: projecting eye back through ray origin matches.
    let eye = sloped.eye_position().unwrap();
    // At slope = +1/10, focal = 60: camera-space eye is [0, -60, +6]; with pitch 20 deg:
    // world_y = 10 + 60*sin(20) + 6*cos(20) ≈ 10 + 20.52 + 5.64 = 36.16.
    assert!(
        (eye[1] - Fixed::from_int(36)).abs() <= Fixed::from_int(2),
        "sloped eye={eye:?}"
    );
}

#[test]
fn camera_roll_rotates_camera_space_without_double_rolling_frame_camera() {
    let base = Camera {
        center: [Fixed::ZERO; 3],
        yaw_deg: Fixed::ZERO,
        pitch_deg: Fixed::ZERO,
        roll_deg: Fixed::from_int(90),
        scale: Fixed::from_int(2),
        focal_distance: None,
        range: Fixed::from_int(64),
    };
    let rolled = ViewProjection::from_camera(base, [64, 64]).unwrap();
    // World point at (+10, 0, 0): at 90° camera roll, right (+10) rotates to up (+10),
    // which projects above center (y = 32 - 20 = 12, x = 32).
    let pt = rolled
        .project_world([Fixed::from_int(10), Fixed::ZERO, Fixed::ZERO])
        .unwrap();
    assert!(
        (pt.point.x - Fixed::from_int(32)).abs() <= Fixed::ONE,
        "{pt:?}"
    );
    assert!(
        (pt.point.y - Fixed::from_int(12)).abs() <= Fixed::ONE,
        "{pt:?}"
    );

    // ViewProjection::from_frame keeps 3D roll = 0 even when FrameCamera.roll_rad != 0,
    // because FrameCamera.roll_rad is applied once via 2D RollMapping.
    let frame_vp = ViewProjection::from_frame(
        FrameCamera {
            projection: rolled.projection(),
            position: [Fixed::ZERO; 3],
            yaw_rad: Fixed::ZERO,
            pitch_rad: Fixed::ZERO,
            roll_rad: Fixed::PI / 2,
        },
        Fixed::from_int(64),
    );
    let unrolled_pt = frame_vp
        .project_world([Fixed::from_int(10), Fixed::ZERO, Fixed::ZERO])
        .unwrap();
    assert!(
        (unrolled_pt.point.x - Fixed::from_int(52)).abs() <= Fixed::ONE
            && (unrolled_pt.point.y - Fixed::from_int(32)).abs() <= Fixed::ONE,
        "from_frame must not double-roll: {unrolled_pt:?}"
    );
}

#[test]
fn project_segment_handles_large_coordinates_near_clip_plane_without_overflow() {
    let vp = ViewProjection::from_camera(
        Camera {
            center: [Fixed::ZERO; 3],
            yaw_deg: Fixed::ZERO,
            pitch_deg: Fixed::ZERO,
            roll_deg: Fixed::ZERO,
            scale: Fixed::ONE,
            focal_distance: Some(Fixed::ONE),
            range: Fixed::from_int(64),
        },
        [64, 64],
    )
    .unwrap();
    let [start, end] = vp
        .project_segment(
            [
                Fixed::from_int(-4_000_000),
                Fixed::ZERO,
                Fixed::from_int(-4_000_000),
            ],
            [
                Fixed::from_int(4_000_000),
                Fixed::ZERO,
                Fixed::from_int(4_000_000),
            ],
        )
        .expect("large segment crossing near plane must clip without i64 overflow");
    assert!(start.depth < end.depth);
    assert!(
        (start.depth - (Projection::NEAR_DENOMINATOR - Fixed::ONE)).abs() <= Fixed::ONE,
        "clipped start depth should sit on near plane, got {:?}",
        start.depth
    );
}

#[test]
fn unproject_viewport_ray_and_plane_round_trip_without_allocating() {
    use crate::allocations;
    use core::num::NonZeroU16;

    let cameras = [
        ViewProjection::from_camera(
            Camera {
                center: [Fixed::from_int(6), Fixed::from_int(3), Fixed::from_int(-4)],
                yaw_deg: Fixed::from_int(25),
                pitch_deg: Fixed::from_int(40),
                roll_deg: Fixed::from_int(10),
                scale: Fixed::from_int(2),
                focal_distance: None,
                range: Fixed::from_int(128),
            },
            [160, 90],
        )
        .unwrap(),
        ViewProjection::from_camera(
            Camera {
                center: [Fixed::from_int(-5), Fixed::from_int(8), Fixed::from_int(9)],
                yaw_deg: Fixed::from_int(-30),
                pitch_deg: Fixed::from_int(35),
                roll_deg: Fixed::from_int(-12),
                scale: Fixed::from_int(2),
                focal_distance: Some(Fixed::from_int(100)),
                range: Fixed::from_int(128),
            },
            [160, 90],
        )
        .unwrap(),
    ];
    let viewport = Rect::new(
        Fixed::from_int(16),
        Fixed::from_int(24),
        Fixed::from_int(320),
        Fixed::from_int(180),
    );
    let frame_sizes = [
        FrameSize::stretch([160, 90]),
        FrameSize::integer([160, 90], NonZeroU16::new(2).unwrap()),
    ];
    let plane_y = Fixed::from_int(3);
    let world_points = [
        [Fixed::from_int(0), plane_y, Fixed::from_int(0)],
        [Fixed::from_int(18), plane_y, Fixed::from_int(12)],
        [Fixed::from_int(-14), plane_y, Fixed::from_int(20)],
    ];

    let allocs = allocations::tracked_allocations(|| {
        for vp in &cameras {
            for frame_size in frame_sizes {
                for world in world_points {
                    let projected = vp
                        .project_to_viewport(world, viewport, frame_size)
                        .expect("visible world point projects to viewport");
                    let ray = vp
                        .unproject_viewport_ray(projected.point, viewport, frame_size)
                        .expect("viewport point unprojects to ray");
                    let on_ray = ray.at(Fixed64::from(projected.depth));
                    for axis in 0..3 {
                        assert!(
                            (on_ray[axis] - Fixed64::from(world[axis])).abs() <= Fixed64::ONE,
                            "ray.at mismatch axis={axis}: world={world:?} on_ray={on_ray:?}"
                        );
                    }
                    let recovered = vp
                        .unproject_viewport_plane(projected.point, viewport, frame_size, plane_y)
                        .expect("viewport point unprojects onto plane");
                    assert_eq!(recovered[1], plane_y);
                    assert!(
                        (recovered[0] - world[0]).abs() <= Fixed::ONE
                            && (recovered[2] - world[2]).abs() <= Fixed::ONE,
                        "world={world:?} recovered={recovered:?}"
                    );
                }
            }
        }
        // Invalid viewport dimensions reject cleanly.
        let empty = Rect::new(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(10));
        assert!(
            cameras[0]
                .unproject_viewport_ray(Point::ZERO, empty, frame_sizes[0])
                .is_none()
        );
        assert!(
            cameras[0]
                .unproject_viewport_plane(Point::ZERO, empty, frame_sizes[0], plane_y)
                .is_none()
        );
    });
    assert_eq!(
        allocs, 0,
        "viewport unprojection must perform zero heap allocations"
    );
}
