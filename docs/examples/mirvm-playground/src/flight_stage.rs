//! Shared 2.5D SpriteStack flight scene (voxel fighter jet + repeating canyon/runway HeightField)
//! exposed to dynamic `mirvm` modules via `PlaygroundFlightApi`.

use mirui::app::{App, RendererFactory};
use mirui::core::cache::Handle;
use mirui::surface::Surface;
use mirui::types::{Color, Fixed};
use mirui_sprite_stack::{
    HeightField, Pose, SpriteStackAsset, SpriteStackPlugin, StackStage, StackStageCommands,
    StackStageHandle, StackViewport, StackVisual, TerrainCell, TerrainGrid, ViewportStage,
};

const JET_MIRX: &[u8] = include_bytes!("../../../../gallery/pixel-flight/assets/jet.mirx");

const TERRAIN_PALETTE: &[Color] = &[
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
];

fn build_flight_terrain() -> Result<HeightField, String> {
    let grid = TerrainGrid::repeating([32, 32], Fixed::from_int(6))
        .and_then(|g| g.with_elevation(Fixed::from_int(-16), Fixed::from_int(3)))
        .map_err(|err| format!("terrain grid: {err:?}"))?;

    HeightField::generate(grid, TERRAIN_PALETTE, |[col, row]| {
        // Wrap distance from x = 0 (col 0) so the jet flies directly above the canyon runway!
        let dist = col.min(32 - col);

        // Central runway corridor (dist 0..=2)
        if dist <= 2 {
            let mat = if dist == 0 && (row % 4 < 2) {
                3 // bright centerline dashes
            } else if dist == 2 && (row % 4 == 0) {
                4 // amber edge lights
            } else {
                2 // dark asphalt
            };
            return TerrainCell {
                level: 1,
                material: mat,
            };
        }

        // Flanking river / coastal channels (dist 3..=5)
        if dist <= 5 {
            return TerrainCell {
                level: 0,
                material: if dist == 3 { 1 } else { 0 },
            };
        }

        // Stepped pine foothills -> slate canyon walls -> snow-capped peaks
        let wave_a = ((row * 3 + col * 5) % 9) - 4;
        let wave_b = ((row * 7 - col * 3).rem_euclid(7)) - 3;
        let ridge = (dist - 5) + (wave_a.abs() / 2) + (wave_b / 2);
        let level = ridge.clamp(2, 11) as u8;
        let material = match level {
            0..=1 => 1,
            2..=4 => 5,
            5..=6 => 6,
            7..=8 => 7,
            9 => 8,
            _ => 9,
        };
        TerrainCell { level, material }
    })
    .map_err(|err| format!("terrain heightfield: {err:?}"))
}

#[mirui::model]
struct JetPoseModel {
    #[observe]
    pose: Pose,
}

#[mirui::model]
impl JetPoseModel {
    fn new() -> Self {
        Self {
            pose: Pose::at(0, 12, 0),
        }
    }

    fn set_pose(&mut self, pose: Pose) {
        self.pose = pose;
    }
}

/// Host-managed 2.5D flight stage resource exposed to `mirvm` dynamic modules.
#[mirui::native(opaque, resource, namespace = "mirui_playground")]
#[derive(Clone)]
pub struct FlightStage {
    stage: StackStageHandle,
    jet_pose: JetPoseModelHandle,
    jet_asset: Handle<SpriteStackAsset>,
}

#[mirui::native]
impl FlightStage {
    /// Update the live 2.5D fighter jet pose (position, yaw, pitch, roll in degrees).
    pub fn set_jet_pose(&self, pose: Pose) {
        self.jet_pose.set_pose(pose);
    }
}

mirui::native_manifest! {
    pub PlaygroundFlightApi;
    namespace = "mirui_playground";
    mount = "mirui_playground";
    version = 1;
    types: [
        crate::flight_stage::FlightStage,
    ];
    impls: [
        crate::flight_stage::FlightStage,
    ];
    resources: [
        crate::flight_stage::FlightStage,
    ];
}

#[mirui::system(order = Normal)]
fn attach_default_flight_stage(
    flight: res!(FlightStage),
    viewports: query!(Entity, StackViewport),
    commands: commands!(),
) {
    for (entity, vp) in viewports {
        if vp.stage.is_none() {
            commands.set::<ViewportStage>(entity, flight.stage.clone());
        }
    }
}

#[mirui::component]
struct FlightStageSetupPending;

#[mirui::component]
struct FlightTerrainMember;

#[mirui::component]
struct FlightJetMember;

#[mirui::system(order = Normal)]
fn populate_flight_stage_once(
    flight: res!(FlightStage),
    pending: query!(Entity; with FlightStageSetupPending;),
    commands: commands!(),
) {
    let mut any = false;
    for entity in pending {
        commands.despawn(entity);
        any = true;
    }
    if !any {
        return;
    }

    let Ok(terrain) = build_flight_terrain() else {
        return;
    };
    let stage = flight.stage.clone();
    let jet_asset = flight.jet_asset.clone();
    let jet_pose = flight.jet_pose.clone();

    let mut stage_cmds = commands.stage(&stage);
    stage_cmds.spawn(
        FlightTerrainMember,
        StackVisual::new(terrain).at(Pose::default()),
    );
    stage_cmds.spawn(
        FlightJetMember,
        StackVisual::from_model(&jet_pose, move |m| {
            StackVisual::new(jet_asset.clone()).at(m.pose())
        }),
    );
}

/// Install `SpriteStackPlugin`, preload `jet.mirx` + repeating canyon terrain, and expose `FlightStage`.
pub fn install_flight_stage<S: Surface, F: RendererFactory<S>>(
    app: &mut App<S, F>,
) -> Result<(), String> {
    app.add_plugin(SpriteStackPlugin);
    let jet_asset = Handle::new(
        SpriteStackAsset::from_mirx(JET_MIRX).map_err(|err| format!("load jet.mirx: {err}"))?,
    );
    let stage = app.add_model(StackStage::bounded(4)).finish();
    let jet_pose = app.add_model(JetPoseModel::new()).finish();
    app.add_resource(FlightStage {
        stage,
        jet_pose,
        jet_asset,
    });
    app.world.spawn(FlightStageSetupPending);
    app.add_system(populate_flight_stage_once::system());
    app.add_system(attach_default_flight_stage::system());
    Ok(())
}
