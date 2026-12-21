use super::{
    camera::HarborCamera,
    models::VoxelBank,
    palette::{SWATCHES, ScenePalette, SceneTone, is_emissive, lerp_u32},
    terrain::{HarborTerrain, ShadowDisc, WATER_LEVEL},
    vfx::draw_vfx,
};
use crate::{
    app::{FluxRun, FluxRunHandle},
    gameplay::GuardPhase,
    world::{BRIDGE_HEIGHT, CORES, CoreKind, GUARDS, GuardKind, Location, PropKind, SPAWN},
};
use mirui::{
    render::RenderError,
    types::{Fixed, Fixed64},
};
use mirui_sprite_stack::{
    ContentFrame, FrameContent, FrameSize, SolidStack, ViewportContent, ViewportOutput,
    WorldCamera,
    raster::{FrameCamera, FrameEffects, SceneCanvas, SceneLayers, terrain::TerrainView},
};

const MAX_SHADOWS: usize = 1 + CORES + GUARDS;

struct FluxContent {
    compact: bool,
    voxels: VoxelBank,
}

pub(crate) fn flux_content(model: FluxRunHandle, compact: bool) -> ViewportContent {
    let voxels = VoxelBank::new().expect("voxel occupancy tables fit within fixed budget");
    ViewportContent::from_model(
        &model,
        FluxRunHandle::revision,
        FluxContent { compact, voxels },
    )
}

impl FrameContent<FluxRun> for FluxContent {
    fn output(&self) -> ViewportOutput {
        if self.compact {
            ViewportOutput::Bounded
        } else {
            ViewportOutput::Full
        }
    }

    fn camera(&self, model: &FluxRun, size: FrameSize) -> Result<WorldCamera, RenderError> {
        let cam = HarborCamera::from_model(model, size, self.compact);
        let [_, h] = size.pixels();
        Ok(WorldCamera {
            camera: FrameCamera {
                projection: cam.projection,
                position: cam.origin,
                yaw_rad: Fixed::ZERO,
                pitch_rad: Fixed::ZERO,
                roll_rad: Fixed::ZERO,
            },
            pivot: Fixed::from_int(i32::from(h) / 2),
            roll: false,
        })
    }

    fn prepare<'a>(
        &'a mut self,
        model: &'a FluxRun,
        frame: ContentFrame,
    ) -> Result<(impl SceneLayers + 'a, impl FrameEffects + 'a), RenderError> {
        let cam = HarborCamera::from_model(model, frame.size, self.compact);
        Ok((
            HarborLayers::new(model, &self.voxels, cam, self.compact),
            (),
        ))
    }
}

struct VoxelDraw<'a> {
    stack: &'a SolidStack<'static>,
    pos: [Fixed; 3],
    yaw: Fixed,
    bank: Fixed,
    scale: Fixed,
    palette: &'a [[u8; 4]; SWATCHES],
    flash: Fixed,
}

struct HarborLayers<'a> {
    model: &'a FluxRun,
    voxels: &'a VoxelBank,
    cam: HarborCamera,
    palette: &'static ScenePalette,
    tone: SceneTone,
    compact: bool,
    tick: u32,
    shadows: [ShadowDisc; MAX_SHADOWS],
    shadow_count: usize,
}

impl<'a> HarborLayers<'a> {
    fn new(model: &'a FluxRun, voxels: &'a VoxelBank, cam: HarborCamera, compact: bool) -> Self {
        let tone = model.tone;
        let game = &model.game;
        let mut shadows = [ShadowDisc::default(); MAX_SHADOWS];
        let mut shadow_count = 0;
        let mut push_shadow = |loc: Location, elev: Fixed, radius: Fixed| {
            if shadow_count < MAX_SHADOWS {
                shadows[shadow_count] = ShadowDisc {
                    active: true,
                    x: loc.point[0] + elev * Fixed::from_ratio(55, 100),
                    z: loc.point[1] + elev * Fixed::from_ratio(45, 100),
                    r_sq: radius * radius,
                };
                shadow_count += 1;
            }
        };
        if game.respawn == 0 {
            push_shadow(
                game.ship.location,
                Fixed::from_ratio(16, 10),
                Fixed::from_ratio(42, 10),
            );
        }
        for core in &game.cores {
            if core.active() {
                push_shadow(
                    core.body.location,
                    Fixed::from_ratio(22, 10),
                    Fixed::from_ratio(25, 10),
                );
            }
        }
        for guard in &game.guards[..usize::from(game.harbor.guard_count)] {
            push_shadow(
                guard.body.location,
                Fixed::from_ratio(18, 10),
                Fixed::from_ratio(38, 10),
            );
        }

        Self {
            model,
            voxels,
            cam,
            palette: tone.palette(),
            tone,
            compact,
            tick: model.anim_ticks,
            shadows,
            shadow_count,
        }
    }

    fn bob(&self, phase: u32) -> Fixed {
        let deg = Fixed::from_int(((self.tick * 4 + phase) % 360) as i32);
        Fixed::sin_deg(deg) * Fixed::from_ratio(35, 100)
    }

    fn draw_voxel(&self, tile: &mut SceneCanvas<'_, '_>, spec: VoxelDraw<'_>) {
        let transform = self
            .cam
            .object_transform(spec.pos, spec.yaw, spec.bank, spec.scale);
        let (os, oc) = (Fixed::sin_deg(spec.yaw), Fixed::cos_deg(spec.yaw));
        let sun_x = Fixed::from_ratio(-62, 100);
        let sun_z = Fixed::from_ratio(-52, 100);
        let dot_x = oc * sun_x - os * sun_z;
        let dot_y = -os * sun_x - oc * sun_z;

        let face_shade = |axis: usize, side: bool| -> i32 {
            match (axis, side) {
                (2, true) => 278,
                (2, false) => 122,
                (0, s) => (198 + ((if s { dot_x } else { -dot_x }) * 62).to_int()).clamp(132, 260),
                (_, s) => (198 + ((if s { dot_y } else { -dot_y }) * 62).to_int()).clamp(132, 260),
            }
        };
        let night = self.tone == SceneTone::Night;
        let flash_k = (spec.flash * 255).to_int().clamp(0, 255);
        spec.stack.draw_faces(
            tile,
            &self.cam.projection,
            &transform,
            |_, idx, axis, side| {
                let [r, g, b, _] = spec.palette[idx];
                let (mut r, mut g, mut b) = if is_emissive(idx) {
                    (i32::from(r), i32::from(g), i32::from(b))
                } else {
                    let lit = face_shade(axis, side);
                    let cool = (256 - lit).max(0);
                    let sr = (i32::from(r) * lit) >> 8;
                    let sg = (i32::from(g) * (lit + (cool >> 4))) >> 8;
                    let sb = (i32::from(b) * (lit + (cool >> 2))) >> 8;
                    if night {
                        ((sr * 232) >> 8, (sg * 242) >> 8, (sb * 266) >> 8)
                    } else {
                        (sr, sg, sb)
                    }
                };
                if flash_k > 0 {
                    r += ((255 - r) * flash_k) >> 8;
                    g += ((255 - g) * flash_k) >> 8;
                    b += ((255 - b) * flash_k) >> 8;
                }
                u32::from_le_bytes([
                    r.clamp(0, 255) as u8,
                    g.clamp(0, 255) as u8,
                    b.clamp(0, 255) as u8,
                    255,
                ])
            },
        );
    }

    fn draw_structures(&self, tile: &mut SceneCanvas<'_, '_>) {
        let game = &self.model.game;
        let harbor = &game.harbor;
        let p = self.palette;

        for bridge in harbor.bridges.into_iter().flatten() {
            let [bx, bz] = bridge.center().point;
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack: &self.voxels.gantry,
                    pos: [bx, Fixed::from_int(BRIDGE_HEIGHT), bz],
                    yaw: if bridge.axis == 0 {
                        Fixed::from_int(90)
                    } else {
                        Fixed::ZERO
                    },
                    bank: Fixed::ZERO,
                    scale: Fixed::ONE,
                    palette: &p.normal,
                    flash: Fixed::ZERO,
                },
            );
        }
        for prop in harbor.props.into_iter().flatten() {
            if self.compact && matches!(prop.kind, PropKind::Beacon | PropKind::Radar) {
                continue;
            }
            let stack = match prop.kind {
                PropKind::Lighthouse => &self.voxels.lighthouse,
                PropKind::Crane => &self.voxels.crane,
                PropKind::Container => &self.voxels.container,
                PropKind::Coil => &self.voxels.coil,
                PropKind::Radar => &self.voxels.radar,
                PropKind::Beacon => &self.voxels.beacon,
            };
            let mut yaw = prop.yaw;
            if prop.kind == PropKind::Radar {
                yaw += Fixed::from_int(((self.tick * 2) % 360) as i32);
            }
            let flash = if prop.kind == PropKind::Coil
                && harbor.storm_state(game.result.ticks).0
                && (self.tick / 3).is_multiple_of(2)
            {
                Fixed::from_ratio(4, 10)
            } else {
                Fixed::ZERO
            };
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack,
                    pos: prop.position,
                    yaw,
                    bank: Fixed::ZERO,
                    scale: Fixed::ONE,
                    palette: &p.normal,
                    flash,
                },
            );
        }
        if !self.compact {
            for (i, loc) in harbor.buoys.into_iter().flatten().enumerate() {
                self.draw_voxel(
                    tile,
                    VoxelDraw {
                        stack: &self.voxels.buoy,
                        pos: [
                            loc.point[0],
                            WATER_LEVEL + Fixed::from_ratio(4, 10) + self.bob(i as u32 * 67),
                            loc.point[1],
                        ],
                        yaw: Fixed::from_int(((self.tick + i as u32 * 45) % 360) as i32),
                        bank: Fixed::ZERO,
                        scale: Fixed::ONE,
                        palette: &p.normal,
                        flash: Fixed::ZERO,
                    },
                );
            }
        }
        for gate in harbor.recovery_gates() {
            let open = harbor.recovery_open(gate, game.result.ticks);
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack: &self.voxels.gate,
                    pos: [gate.point[0], harbor.height(gate), gate.point[1]],
                    yaw: Fixed::ZERO,
                    bank: Fixed::ZERO,
                    scale: Fixed::ONE,
                    palette: if open { &p.normal } else { &p.warning },
                    flash: Fixed::ZERO,
                },
            );
        }
        self.draw_voxel(
            tile,
            VoxelDraw {
                stack: &self.voxels.portal,
                pos: [
                    harbor.exit.point[0],
                    harbor.height(harbor.exit),
                    harbor.exit.point[1],
                ],
                yaw: Fixed::ZERO,
                bank: Fixed::ZERO,
                scale: Fixed::ONE,
                palette: if game.ready() { &p.normal } else { &p.locked },
                flash: if game.ready() && (self.tick / 8).is_multiple_of(2) {
                    Fixed::from_ratio(18, 100)
                } else {
                    Fixed::ZERO
                },
            },
        );
        self.draw_voxel(
            tile,
            VoxelDraw {
                stack: &self.voxels.portal,
                pos: [SPAWN.point[0], Fixed::ZERO, SPAWN.point[1]],
                yaw: Fixed::ZERO,
                bank: Fixed::ZERO,
                scale: Fixed::from_ratio(85, 100),
                palette: &p.normal,
                flash: Fixed::ZERO,
            },
        );
    }

    fn draw_actors(&self, tile: &mut SceneCanvas<'_, '_>) {
        let game = &self.model.game;
        let harbor = &game.harbor;
        let p = self.palette;
        let target = game.target();

        for (slot, core) in game.cores.iter().enumerate() {
            if !core.active() {
                continue;
            }
            let palette = if core.stability == 1 {
                &p.warning
            } else {
                match core.kind {
                    CoreKind::Standard => &p.normal,
                    CoreKind::Volatile => &p.volatile,
                    CoreKind::Heavy => &p.heavy,
                }
            };
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack: &self.voxels.core,
                    pos: [
                        core.body.location.point[0],
                        harbor.height(core.body.location)
                            + Fixed::from_ratio(14, 10)
                            + self.bob(slot as u32 * 73),
                        core.body.location.point[1],
                    ],
                    yaw: Fixed::from_int(((self.tick * 3 + slot as u32 * 52) % 360) as i32),
                    bank: Fixed::ZERO,
                    scale: Fixed::ONE,
                    palette,
                    flash: if game.tether == Some(slot) || target == Some(slot) || core.overdrive {
                        Fixed::from_ratio(28, 100)
                    } else {
                        Fixed::ZERO
                    },
                },
            );
        }

        for (slot, guard) in game.guards[..usize::from(harbor.guard_count)]
            .iter()
            .enumerate()
        {
            let stack = match guard.kind {
                GuardKind::Rammer => &self.voxels.rammer,
                GuardKind::Skimmer => &self.voxels.skimmer,
                GuardKind::Disruptor => &self.voxels.disruptor,
            };
            let elev = if guard.kind == GuardKind::Disruptor {
                Fixed::from_ratio(12, 10) + self.bob(slot as u32 * 91)
            } else {
                Fixed::from_ratio(3, 10)
            };
            let yaw = if guard.kind == GuardKind::Disruptor {
                Fixed::from_int(((self.tick * 2) % 360) as i32)
            } else if guard.aim != [Fixed::ZERO; 2] {
                heading_deg(guard.aim)
            } else {
                heading_deg(guard.body.velocity)
            };
            let (palette, flash) = match guard.phase {
                GuardPhase::Patrol => (&p.normal, Fixed::ZERO),
                GuardPhase::Stunned(_) => (&p.locked, Fixed::ZERO),
                GuardPhase::Recoil(_) => (&p.locked, Fixed::from_ratio(2, 10)),
                GuardPhase::Warning(_) | GuardPhase::Charge(_) | GuardPhase::Pulse(_) => (
                    &p.warning,
                    if (self.tick / 4).is_multiple_of(2) {
                        Fixed::from_ratio(35, 100)
                    } else {
                        Fixed::ZERO
                    },
                ),
            };
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack,
                    pos: [
                        guard.body.location.point[0],
                        harbor.height(guard.body.location) + elev,
                        guard.body.location.point[1],
                    ],
                    yaw,
                    bank: Fixed::ZERO,
                    scale: Fixed::ONE,
                    palette,
                    flash,
                },
            );
        }

        if game.respawn == 0 {
            self.draw_voxel(
                tile,
                VoxelDraw {
                    stack: &self.voxels.ship,
                    pos: [
                        game.ship.location.point[0],
                        harbor.height(game.ship.location)
                            + Fixed::from_ratio(5, 10)
                            + self.bob(0) * Fixed::HALF,
                        game.ship.location.point[1],
                    ],
                    yaw: heading_deg(game.heading),
                    bank: game.bank,
                    scale: Fixed::ONE,
                    palette: &p.normal,
                    flash: if game.invulnerable != 0 && (self.tick / 8).is_multiple_of(2) {
                        Fixed::from_ratio(26, 100)
                    } else if game.boost_ticks > 0 {
                        Fixed::from_ratio(20, 100)
                    } else {
                        Fixed::ZERO
                    },
                },
            );
        }
    }
}

impl SceneLayers for HarborLayers<'_> {
    fn terrain(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        let (s, c) = self.cam.yaw_sc;
        let extent = Fixed::from_int(self.cam.extent);
        let far = if self.cam.projection.perspective > Fixed64::ZERO {
            extent * 3
        } else {
            extent * 2
        };
        let view = TerrainView {
            projection: self.cam.projection,
            origin: [self.cam.origin[0], -self.cam.origin[2]],
            altitude: self.cam.origin[1],
            yaw: (-s, c),
            heights: [WATER_LEVEL, Fixed::from_int(14)],
            depth: [-extent * 2, depth_limit.map_or(far, |l| l.min(far))],
        };
        let mut surface = HarborTerrain {
            harbor: &self.model.game.harbor,
            env: self.palette.env,
            tick: self.tick,
            game_tick: self.model.game.result.ticks,
            ready: self.model.game.ready(),
            night: self.tone == SceneTone::Night,
            shadows: &self.shadows[..self.shadow_count],
            fog_start: extent * Fixed::from_ratio(115, 100),
            far,
            fog: Fixed::ZERO,
            row_has_shadows: false,
            storm_active: self
                .model
                .game
                .harbor
                .storm_state(self.model.game.result.ticks)
                .0,
        };
        view.draw(tile, &mut surface);
    }

    fn background(&self, tile: &mut SceneCanvas<'_, '_>) {
        let [x0, y0, x1, y1] = tile.color.clip;
        let h = tile.color.height.max(1) as i32;
        let env = self.palette.env;
        let night = self.tone == SceneTone::Night;
        for y in y0..y1 {
            let t = ((y * 256) / (h / 2).max(1)).clamp(0, 256);
            let sky = if t < 128 {
                lerp_u32(env.sky_top, env.sky_mid, t * 2)
            } else {
                lerp_u32(env.sky_mid, env.sky_horizon, (t - 128) * 2)
            };
            let row_offset = (y - tile.color.origin[1]) as usize * tile.color.pitch;
            for x in x0..x1 {
                let idx = row_offset + (x - tile.color.origin[0]) as usize;
                if tile.depth[idx] == Fixed::MAX {
                    let color = if night && y < h / 3 && star_hash(x, y) {
                        u32::from_le_bytes([224, 240, 255, 255])
                    } else {
                        sky
                    };
                    tile.put(idx, color);
                }
            }
        }
    }

    fn objects(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.draw_structures(tile);
        self.draw_actors(tile);
        Ok(())
    }

    fn sprites(&self, tile: &mut SceneCanvas<'_, '_>) {
        draw_vfx(
            tile,
            &self.cam,
            &self.model.game,
            self.tick,
            self.palette.env.water_foam,
            self.compact,
        );
    }
}

fn heading_deg([x, z]: [Fixed; 2]) -> Fixed {
    Fixed::atan2(x, z) * Fixed::from_ratio(57296, 1000)
}

fn star_hash(x: i32, y: i32) -> bool {
    let h = (x as u32).wrapping_mul(0x045d_9f3b) ^ (y as u32).wrapping_mul(0x119d_e1f3);
    (h ^ (h >> 15)).wrapping_mul(0x27d4_eb2d) & 0x1ff == 0
}
