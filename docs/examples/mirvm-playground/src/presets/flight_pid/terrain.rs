use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui::types::Color;
use mirui::ui::IgnoreHitTest;
use mirui_sprite_stack::{
    Camera, HeightField, Pose, Resolution, SpriteStackAssets, StackViewport, StackVisual,
    TerrainCell, TerrainGrid,
};

use crate::assets;
use crate::control::FlightDeck;

// Alt+Drag camera constants or click any terrain Color::rgb swatch to recolor the canyon live!
const CAMERA_YAW_DEG: i32 = 8;
const CAMERA_PITCH_DEG: i32 = 25;
const CAMERA_SCALE: f32 = 1.33;
pub const TERRAIN_COLS: u16 = 32;
pub const TERRAIN_ROWS: u16 = 16;
pub const TERRAIN_CELL_SIZE: i32 = 6;

pub fn terrain_palette() -> Vec<Color> {
    vec![
        Color::rgb(18, 42, 68),    // 0: deep ocean / river water
        Color::rgb(26, 62, 92),    // 1: coastal shallows
        Color::rgb(46, 54, 66),    // 2: runway asphalt
        Color::rgb(198, 214, 234), // 3: runway centerline stripe
        Color::rgb(245, 168, 52),  // 4: amber runway edge beacon
        Color::rgb(34, 88, 64),    // 5: pine lowland
        Color::rgb(48, 114, 78),   // 6: sunlit meadow / ridge
        Color::rgb(78, 92, 108),   // 7: alpine slate rock
        Color::rgb(112, 128, 146), // 8: high canyon crest
        Color::rgb(218, 228, 240), // 9: snow-capped peak
    ]
}

pub fn build_flight_terrain() -> HeightField {
    let grid = TerrainGrid::repeating([TERRAIN_COLS, TERRAIN_ROWS], TERRAIN_CELL_SIZE.into())
        .unwrap()
        .with_elevation((-16).into(), 3.into())
        .unwrap();
    let mut field = HeightField::empty(grid, terrain_palette());
    let rows = TERRAIN_ROWS;

    // 1. Coastal river shallows + central runway asphalt (wraps around col 0)
    let _ = field.fill_rect(
        [3, 0],
        [1, rows],
        TerrainCell {
            level: 0,
            material: 1,
        },
    );
    let _ = field.fill_rect(
        [28, 0],
        [1, rows],
        TerrainCell {
            level: 0,
            material: 1,
        },
    );
    let _ = field.fill_rect(
        [0, 0],
        [3, rows],
        TerrainCell {
            level: 1,
            material: 2,
        },
    );
    let _ = field.fill_rect(
        [30, 0],
        [2, rows],
        TerrainCell {
            level: 1,
            material: 2,
        },
    );

    // 2. Stepped canyon walls: pine foothills -> meadow -> alpine slate -> snow crests
    let _ = field.fill_rect(
        [6, 0],
        [2, rows],
        TerrainCell {
            level: 3,
            material: 5,
        },
    );
    let _ = field.fill_rect(
        [24, 0],
        [2, rows],
        TerrainCell {
            level: 3,
            material: 5,
        },
    );
    let _ = field.fill_rect(
        [8, 0],
        [2, rows],
        TerrainCell {
            level: 5,
            material: 6,
        },
    );
    let _ = field.fill_rect(
        [22, 0],
        [2, rows],
        TerrainCell {
            level: 5,
            material: 6,
        },
    );
    let _ = field.fill_rect(
        [10, 0],
        [2, rows],
        TerrainCell {
            level: 7,
            material: 7,
        },
    );
    let _ = field.fill_rect(
        [20, 0],
        [2, rows],
        TerrainCell {
            level: 7,
            material: 7,
        },
    );
    let _ = field.fill_rect(
        [12, 0],
        [2, rows],
        TerrainCell {
            level: 9,
            material: 8,
        },
    );
    let _ = field.fill_rect(
        [18, 0],
        [2, rows],
        TerrainCell {
            level: 9,
            material: 8,
        },
    );
    let _ = field.fill_rect(
        [14, 0],
        [4, rows],
        TerrainCell {
            level: 11,
            material: 9,
        },
    );

    // 3. Runway centerline dashes, amber edge beacons, and staggered canyon ridges
    for band in 0..4 {
        let r = (band * 4) as u16;
        let _ = field.fill_rect(
            [0, r],
            [1, 2],
            TerrainCell {
                level: 1,
                material: 3,
            },
        );
        let _ = field.set_cell(
            [2, r],
            TerrainCell {
                level: 1,
                material: 4,
            },
        );
        let _ = field.set_cell(
            [30, r],
            TerrainCell {
                level: 1,
                material: 4,
            },
        );
        let _ = field.fill_rect(
            [7, r],
            [2, 2],
            TerrainCell {
                level: 5,
                material: 6,
            },
        );
        let _ = field.fill_rect(
            [23, r + 2],
            [2, 2],
            TerrainCell {
                level: 5,
                material: 6,
            },
        );
        let _ = field.fill_rect(
            [11, r + 1],
            [2, 2],
            TerrainCell {
                level: 9,
                material: 8,
            },
        );
        let _ = field.fill_rect(
            [19, r],
            [2, 2],
            TerrainCell {
                level: 9,
                material: 8,
            },
        );
        let _ = field.fill_rect(
            [13, r + 2],
            [2, 2],
            TerrainCell {
                level: 11,
                material: 9,
            },
        );
    }
    field
}

#[component]
pub struct TerrainActor {
    pub mounted: bool,
}

#[component]
pub struct JetActor {
    pub mounted: bool,
}

#[system(order = Animation, export)]
pub fn sync_stage(
    state: model!(FlightDeck),
    stacks: res!(SpriteStackAssets),
    terrains: query!(Entity, mut TerrainActor),
    jets: query!(Entity, mut JetActor),
    commands: commands!(),
) {
    let stage = state.stage();
    for (entity, mut actor) in terrains {
        if !actor.mounted {
            actor.mounted = true;
            commands.stage(&stage).attach(
                entity,
                StackVisual::new(state.terrain()).at(Pose::default()),
            );
        }
    }
    let yaw_crab = (state.vel_x() * Fixed::from(0.55)).clamp((-22).into(), 22.into());
    let jet_pose = Pose {
        position: [state.jet_x(), state.altitude(), state.flight_z()],
        yaw: yaw_crab,
        pitch: state.pitch(),
        // StackViewport +roll tilts left wing down; negate so +roll = right wing down (+x turn)
        roll: -state.roll(),
        ..Pose::default()
    };
    for (entity, mut actor) in jets {
        if !actor.mounted {
            if let Some(jet) = stacks.get(assets::sprite_stack::JET) {
                actor.mounted = true;
                commands
                    .stage(&stage)
                    .attach(entity, StackVisual::new(jet).at(jet_pose));
            }
        } else {
            commands.stage(&stage).set_pose(entity, jet_pose);
        }
    }
}

pub fn chase_camera(x: Fixed, z: Fixed, alt: Fixed) -> Camera {
    Camera {
        center: [x / 3, alt - Fixed::from(5), z + Fixed::from(9)],
        yaw_deg: CAMERA_YAW_DEG.into(),
        pitch_deg: CAMERA_PITCH_DEG.into(),
        roll_deg: Fixed::ZERO,
        scale: CAMERA_SCALE.into(),
        focal_distance: Some(140.into()),
        range: 86.into(),
    }
}

pub fn overhead_camera(x: Fixed, z: Fixed) -> Camera {
    Camera {
        center: [x / 2, Fixed::ZERO, z + Fixed::from(10)],
        yaw_deg: Fixed::ZERO,
        pitch_deg: 62.into(),
        roll_deg: Fixed::ZERO,
        scale: 1.05.into(),
        focal_distance: Some(180.into()),
        range: 92.into(),
    }
}

pub fn viewport_resolution() -> Resolution {
    Resolution::Integer {
        limit: [NonZeroU16::new(240).unwrap(), NonZeroU16::new(128).unwrap()],
        minimum: [1, 1],
        scale: NonZeroU16::new(1).unwrap(),
    }
}

/// Reusable 2.5D canyon chase viewport component.
#[compose(export)]
pub fn chase_viewport(state: model!(FlightDeck)) -> Entity {
    ui! {
        StackViewport (
            id: "flight_viewport",
            stage: ${ state.stage() },
            camera: ${ chase_camera(state.jet_x(), state.flight_z(), state.altitude()) },
            resolution: viewport_resolution(),
            width: Dimension::FULL,
            grow: 1,
            bg_color: Color::rgb(11, 21, 36),
            border: (ColorToken::Outline, 1)
        )
    }
}

// Per-file #[preview]: opening `terrain.rs` in Studio isolates just the 2.5D canyon & jet!
#[preview(name = "Canyon Chase", size = (380, 220), theme = "dark")]
pub fn chase_preview(state: model!(FlightDeck)) -> Entity {
    ui! {
        Stack (frame: Dimension::FULL, padding: 4, bg_color: ColorToken::Surface) {
            View (frame: 0) [
                TerrainActor { mounted: false },
                IgnoreHitTest,
            ]
            View (frame: 0) [
                JetActor { mounted: false },
                IgnoreHitTest,
            ]
            chase_viewport (state)
        }
    }
}

#[preview(name = "Overhead Map", size = (340, 240), theme = "dark")]
pub fn overhead_preview(state: model!(FlightDeck)) -> Entity {
    ui! {
        Stack (frame: Dimension::FULL, padding: 4, bg_color: ColorToken::Surface) {
            View (frame: 0) [
                TerrainActor { mounted: false },
                IgnoreHitTest,
            ]
            View (frame: 0) [
                JetActor { mounted: false },
                IgnoreHitTest,
            ]
            StackViewport (
                stage: ${ state.stage() },
                camera: ${ overhead_camera(state.jet_x(), state.flight_z()) },
                resolution: viewport_resolution(),
                frame: Dimension::FULL,
                bg_color: Color::rgb(11, 21, 36),
                border: (ColorToken::Outline, 1)
            )
        }
    }
}
