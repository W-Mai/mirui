use super::*;
use crate::{
    Camera, Geometry, PreparedSpriteStack, SolidStack, SparseLevel, SpriteStackPlugin, StackSample,
    StackStage, StackStageCommands, StackStageHandle, StackViewport, StackVisual, allocations,
};
use mirui::types::{Color, Fixed};

fn transform_point(pose: Pose, local: [Fixed; 3]) -> [Fixed; 3] {
    let m = rotation_matrix(pose);
    let s = [
        Fixed64::from(local[0]).mul_wide(Fixed64::from(pose.scale[0])),
        Fixed64::from(local[1]).mul_wide(Fixed64::from(pose.scale[1])),
        Fixed64::from(local[2]).mul_wide(Fixed64::from(pose.scale[2])),
    ];
    core::array::from_fn(|r| {
        let v = m[r][0].mul_wide(s[0]) + m[r][1].mul_wide(s[1]) + m[r][2].mul_wide(s[2]);
        pose.position[r] + v.to_fixed()
    })
}

#[test]
fn pose_defaults_to_unit_scale_and_builders_are_zero_alloc() {
    let allocs = allocations::tracked_allocations(|| {
        let p = Pose::default();
        assert_eq!(p.scale, [Fixed::ONE; 3]);
        assert_eq!(Pose::at(1, 2, 3).scale, [Fixed::ONE; 3]);
        let scaled = Pose::at(1, 2, 3).scaled(Fixed::from_int(2));
        assert_eq!(scaled.scale, [Fixed::from_int(2); 3]);
        let aniso = Pose::default()
            .scaled_xyz(
                Fixed::from_ratio(124, 100),
                Fixed::from_ratio(96, 100),
                Fixed::from_ratio(124, 100),
            )
            .rotated(30, 15, -10);
        assert_eq!(aniso.yaw, Fixed::from_int(30));
        assert_eq!(aniso.pitch, Fixed::from_int(15));
        assert_eq!(aniso.roll, Fixed::from_int(-10));
        assert_eq!(aniso.scale[1], Fixed::from_ratio(96, 100));
    });
    assert_eq!(allocs, 0);
}

#[test]
fn pose_compose_matches_exact_3d_rigid_hierarchy_and_gimbal_lock() {
    let cases = [
        (
            Pose::at(10, 4, -6).rotated(35, 22, -18),
            Pose::at(3, -2, 5).rotated(-40, 28, 15),
        ),
        (
            Pose::at(-5, 2, 8).rotated(90, 0, 0).scaled(2),
            Pose::at(4, 1, -3).rotated(0, 45, 0),
        ),
        (
            Pose::at(0, 0, 0).rotated(20, 0, 90),
            Pose::at(2, 3, -1).rotated(45, 15, 0),
        ),
        (
            Pose::at(1, -2, 3).rotated(-60, -30, -90),
            Pose::at(-2, 4, 1).rotated(15, -25, 0),
        ),
    ];

    let probes = [
        [Fixed::ZERO, Fixed::ZERO, Fixed::ZERO],
        [Fixed::from_int(4), Fixed::ZERO, Fixed::ZERO],
        [Fixed::ZERO, Fixed::from_int(4), Fixed::ZERO],
        [Fixed::ZERO, Fixed::ZERO, Fixed::from_int(4)],
        [Fixed::from_int(3), Fixed::from_int(-2), Fixed::from_int(5)],
    ];

    let allocs = allocations::tracked_allocations(|| {
        for (parent, child) in cases {
            let composed = parent.compose(child);
            for probe in probes {
                let via_composed = transform_point(composed, probe);
                let via_chain = transform_point(parent, transform_point(child, probe));
                for axis in 0..3 {
                    let err = (via_composed[axis] - via_chain[axis]).abs();
                    assert!(
                        err <= Fixed::from_ratio(2, 10),
                        "compose mismatch axis={axis} err={err:?} parent={parent:?} child={child:?} composed={composed:?}"
                    );
                }
            }
        }
    });
    assert_eq!(allocs, 0);
}

#[test]
fn material_stacks_palette_tint_and_flash_with_independent_preserve_from() {
    use crate::visual::{Material, Tint};

    static RECOLOR: [[u8; 4]; 3] = [
        [200, 40, 40, 255],
        [40, 200, 40, 255],
        [16, 16, 16, 255], // dark outline at index 2
    ];
    let source: [[u8; 4]; 3] = [[10, 10, 10, 255], [20, 20, 20, 255], [16, 16, 16, 255]];
    let material = Material {
        palette: Some(&RECOLOR),
        tint: Tint {
            color: Color::rgb(0, 0, 255),
            strength: Fixed::HALF,
            preserve_from: 2,
        },
        flash: Fixed::HALF,
        flash_preserve_from: 1,
    };

    let mut baked = [0u32; 256];
    let count = material.bake_palette(&source, &mut baked);
    assert_eq!(count, 3);
    for (i, &rgba) in source.iter().enumerate() {
        assert_eq!(baked[i], material.shade(rgba, Some(i)));
    }

    // Index 0 (< 1 and < 2): gets RECOLOR -> 50% blue tint -> 50% white flash.
    let p0 = baked[0].to_le_bytes();
    assert!(
        p0[0] > 160 && p0[2] > 180,
        "expected tinted+flashed p0={p0:?}"
    );
    // Index 1 (>= 1 flash preserve, < 2 tint preserve): gets RECOLOR [40,200,40] -> 50% blue [0,0,255] tint, NO flash.
    let p1 = baked[1].to_le_bytes();
    assert!(
        p1[0] <= 22 && (98..=102).contains(&p1[1]) && (145..=150).contains(&p1[2]),
        "p1={p1:?}"
    );
    // Index 2 (>= 2): preserves dark outline untouched.
    assert_eq!(baked[2].to_le_bytes(), [16, 16, 16, 255]);
}

#[mirui::component]
struct TestSubject;

struct SpawnOnce {
    stage: StackStageHandle,
    visual: Option<StackVisual>,
}

#[mirui::system]
fn spawn_subject(state: res!(mut SpawnOnce), commands: commands!()) {
    if let Some(visual) = state.visual.take() {
        commands.stage(&state.stage).spawn(TestSubject, visual);
    }
}

#[mirui::compose]
fn test_viewport(
    stage: StackStageHandle,
    camera: mirui::prelude::Signal<Camera>,
) -> mirui::ecs::Entity {
    use mirui::prelude::*;
    ui! { StackViewport(width: 64, height: 64, stage: stage, camera: ${camera.get()}) }
}

#[test]
fn anisotropic_scale_renders_solid_prepared_and_sampled_without_holes_and_hidden_skips() {
    use mirui::prelude::*;

    const RED: [u8; 4] = [220, 50, 50, 255];
    const GREEN: [u8; 4] = [50, 220, 50, 255];
    const OUTLINE: [u8; 4] = [10, 10, 10, 255];
    const CELLS: [StackSample; 8] = [
        StackSample {
            x: 0,
            y: 0,
            color: 0,
        },
        StackSample {
            x: 1,
            y: 0,
            color: 0,
        },
        StackSample {
            x: 0,
            y: 1,
            color: 0,
        },
        StackSample {
            x: 1,
            y: 1,
            color: 1,
        },
        StackSample {
            x: 0,
            y: 0,
            color: 1,
        },
        StackSample {
            x: 1,
            y: 0,
            color: 1,
        },
        StackSample {
            x: 0,
            y: 1,
            color: 1,
        },
        StackSample {
            x: 1,
            y: 1,
            color: 2,
        },
    ];
    const MODEL: PreparedSpriteStack<'static> = PreparedSpriteStack::new(
        [2, 2, 2],
        [256, 256, 0],
        256,
        &[RED, GREEN, OUTLINE],
        &[SparseLevel::new(1, &[0, 4, 8], &CELLS).unwrap()],
    )
    .unwrap();

    let solid = mirui::core::cache::Handle::new(SolidStack::new(&MODEL, 1024).unwrap());
    let camera = Camera {
        center: [Fixed::ZERO; 3],
        yaw_deg: Fixed::from_int(25),
        pitch_deg: Fixed::from_int(35),
        roll_deg: Fixed::ZERO,
        scale: Fixed::from_int(4),
        focal_distance: Some(Fixed::from_int(60)),
        range: Fixed::from_int(64),
    };
    let big_pose = Pose::default().scaled_xyz(
        Fixed::from_int(2),
        Fixed::from_ratio(15, 10),
        Fixed::from_int(2),
    );

    let count_lit = |visual: StackVisual| -> usize {
        let mut app = App::headless(64, 64);
        app.add_plugin(SpriteStackPlugin);
        let stage = app.add_model(StackStage::bounded(4)).finish();
        app.add_resource(SpawnOnce {
            stage: stage.clone(),
            visual: Some(visual),
        });
        app.add_system(spawn_subject::system());
        let root = app.spawn_root().id();
        let camera_signal = Signal::new(camera);
        app.compose(root, test_viewport(stage, camera_signal));
        app.tick();
        let frame = app.snapshot().unwrap().unwrap();
        let pixels = frame.read_pixels().unwrap();
        let bytes = pixels.bytes();
        let bg = &bytes[..4];
        bytes.chunks_exact(4).filter(|px| *px != bg).count()
    };

    for (label, base_geo, big_geo) in [
        (
            "Sampled",
            Geometry::Sampled(&MODEL),
            Geometry::Sampled(&MODEL),
        ),
        (
            "Prepared",
            Geometry::Prepared(&MODEL),
            Geometry::Prepared(&MODEL),
        ),
        (
            "Solid",
            Geometry::Solid(solid.clone()),
            Geometry::Solid(solid.clone()),
        ),
    ] {
        let unit = count_lit(StackVisual::new(base_geo));
        let scaled = count_lit(StackVisual::new(big_geo).at(big_pose));
        assert!(
            unit > 0 && scaled > unit * 2,
            "{label}: expected 2x1.5x2 scaled coverage ({scaled}) > 2 * unit ({unit})"
        );
    }

    // Large 3x uniform scale on Sampled: verify layer ordering (top GREEN visible)
    // and that steady-state rendering performs zero heap allocations.
    {
        let mut app = App::headless(64, 64);
        app.add_plugin(SpriteStackPlugin);
        let stage = app.add_model(StackStage::bounded(4)).finish();
        app.add_resource(SpawnOnce {
            stage: stage.clone(),
            visual: Some(
                StackVisual::new(Geometry::Sampled(&MODEL))
                    .at(Pose::default().scaled(3))
                    .tint(Color::rgb(255, 255, 255), Fixed::from_ratio(1, 4))
                    .flash(Fixed::from_ratio(1, 8)),
            ),
        });
        app.add_system(spawn_subject::system());
        let root = app.spawn_root().id();
        let camera_signal = Signal::new(camera);
        app.compose(root, test_viewport(stage, camera_signal.clone()));
        app.tick();
        let frame = app.snapshot().unwrap().unwrap();
        let pixels = frame.read_pixels().unwrap();
        let green_dominant = pixels
            .bytes()
            .chunks_exact(4)
            .filter(|px| px[1] > px[0].saturating_add(40) && px[1] > px[2].saturating_add(40))
            .count();
        assert!(
            green_dominant > 16,
            "expected top green layer visible at 3x scale, got {green_dominant} pixels"
        );
        // Force a real camera redraw in steady state: must allocate 0 bytes.
        let mut next_camera = camera;
        next_camera.yaw_deg = Fixed::from_int(30);
        camera_signal.set(next_camera);
        app.tick();
        let allocs = allocations::tracked_allocations(|| {
            app.render().unwrap();
        });
        assert_eq!(
            allocs, 0,
            "steady-state scaled+tinted render must not allocate"
        );
    }

    // Hidden visual renders zero pixels, even when geometry is valid.
    let hidden_count = count_lit(
        StackVisual::new(Geometry::Sampled(&MODEL))
            .at(big_pose)
            .visible(false),
    );
    assert_eq!(hidden_count, 0);

    // Zero-scale visual skips cleanly without panicking or rendering.
    let zero_scale =
        count_lit(StackVisual::new(Geometry::Sampled(&MODEL)).at(Pose::default().scaled(0)));
    assert_eq!(zero_scale, 0);
}
