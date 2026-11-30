use super::palette::{EnvironmentPalette, lerp_u32};
use crate::world::{BRIDGE_HEIGHT, CELL_SIZE, Harbor, Location, SPAWN};
use mirui::types::Fixed;
use mirui_sprite_stack::raster::terrain::{TerrainColumn, TerrainRow, TerrainSurface};

pub(crate) const WATER_LEVEL: Fixed = Fixed::from_int(-3);
const BRIDGE_THICKNESS: Fixed = Fixed::from_ratio(18, 10);

#[derive(Clone, Copy, Default)]
pub(crate) struct ShadowDisc {
    pub active: bool,
    pub x: Fixed,
    pub z: Fixed,
    pub r_sq: Fixed,
}

#[derive(Clone, Copy)]
pub(crate) enum GroundKind {
    Water { shoal: u8, under_bridge: bool },
    Quay { col: usize, row: usize },
    Building { col: usize, row: usize, height: u8 },
}

/// Procedural harbor heightfield: animated ocean swells, coastal shoals, surf foam,
/// lit concrete/freight quays, glowing Flux Pads, multi-height warehouses, smooth
/// `TerrainColumn::slab` arched bridges, and real sun-cast shadows.
pub(crate) struct HarborTerrain<'a> {
    pub harbor: &'a Harbor,
    pub env: EnvironmentPalette,
    pub tick: u32,
    pub game_tick: u32,
    pub ready: bool,
    pub night: bool,
    pub shadows: &'a [ShadowDisc],
    pub fog_start: Fixed,
    pub far: Fixed,
    pub fog: Fixed,
    pub row_has_shadows: bool,
    pub storm_active: bool,
}

impl HarborTerrain<'_> {
    fn in_shadow(&self, wx: Fixed, wz: Fixed) -> bool {
        if !self.row_has_shadows {
            return false;
        }
        for s in self.shadows {
            if !s.active {
                continue;
            }
            let dx = wx - s.x;
            let dz = wz - s.z;
            if dx * dx + dz * dz <= s.r_sq {
                return true;
            }
        }
        false
    }

    fn near_land(&self, wx: Fixed, wz: Fixed) -> u8 {
        let side = self.harbor.layout.side() as i32;
        let extent = self.harbor.extent();
        let ix = wx.to_int();
        let iz = wz.to_int();
        if ix < -10 || iz < -10 || ix > extent + 10 || iz > extent + 10 {
            return 0;
        }
        for [ox, oz] in [[-2, 0], [2, 0], [0, -2], [0, 2]] {
            let cx = (ix + ox).div_euclid(CELL_SIZE);
            let cz = (iz + oz).div_euclid(CELL_SIZE);
            if (0..side).contains(&cx)
                && (0..side).contains(&cz)
                && self.harbor.layout.on_land(cx as usize, cz as usize)
            {
                return 2;
            }
        }
        for [ox, oz] in [
            [-7, 0],
            [7, 0],
            [0, -7],
            [0, 7],
            [-5, -5],
            [5, -5],
            [-5, 5],
            [5, 5],
        ] {
            let cx = (ix + ox).div_euclid(CELL_SIZE);
            let cz = (iz + oz).div_euclid(CELL_SIZE);
            if (0..side).contains(&cx)
                && (0..side).contains(&cz)
                && self.harbor.layout.on_land(cx as usize, cz as usize)
            {
                return 1;
            }
        }
        0
    }

    fn under_bridge(&self, wx: Fixed, wz: Fixed) -> bool {
        self.harbor
            .bridges
            .into_iter()
            .flatten()
            .any(|b| b.height([wx, wz]).is_some())
    }

    fn special_deck_color(&self, wx: Fixed, wz: Fixed, col: usize, row: usize) -> Option<u32> {
        let e = self.env;
        let ix = wx.to_int();
        let iz = wz.to_int();
        for pad in self.harbor.flux_pads.into_iter().flatten() {
            if pad.cell == [col, row] {
                let along = if pad.dir[0] != 0 {
                    (ix - pad.location.point[0].to_int()) * i32::from(pad.dir[0])
                } else {
                    (iz - pad.location.point[1].to_int()) * i32::from(pad.dir[1])
                };
                let across = if pad.dir[0] != 0 {
                    (iz - pad.location.point[1].to_int()).abs()
                } else {
                    (ix - pad.location.point[0].to_int()).abs()
                };
                let phase = (along - (self.tick / 3) as i32 - across).rem_euclid(4);
                return Some(if phase == 0 { e.pad_glow } else { e.pad_base });
            }
        }
        let loc = Location { point: [wx, wz] };
        for gate in self.harbor.recovery_gates() {
            if loc.within(gate, Fixed::from_ratio(42, 10)) {
                let open = self.harbor.recovery_open(gate, self.game_tick);
                let ring = !loc.within(gate, Fixed::from_ratio(30, 10));
                return Some(if open {
                    if ring {
                        e.gate_open
                    } else {
                        lerp_u32(e.concrete_a, e.gate_open, 90)
                    }
                } else if ring {
                    e.gate_closed
                } else {
                    lerp_u32(e.concrete_b, e.gate_closed, 80)
                });
            }
        }
        if loc.within(self.harbor.exit, Fixed::from_ratio(55, 10)) {
            let ring = !loc.within(self.harbor.exit, Fixed::from_ratio(42, 10));
            return Some(if self.ready {
                if ring {
                    e.exit_ready
                } else {
                    lerp_u32(e.concrete_a, e.exit_ready, 85)
                }
            } else if ring {
                e.exit_locked
            } else {
                e.concrete_b
            });
        }
        if loc.within(SPAWN, Fixed::from_ratio(44, 10)) {
            let ring = !loc.within(SPAWN, Fixed::from_ratio(34, 10));
            return Some(if ring {
                e.spawn_pad
            } else {
                lerp_u32(e.concrete_a, e.spawn_pad, 40)
            });
        }
        None
    }
}

impl TerrainSurface for HarborTerrain<'_> {
    type Sample = GroundKind;

    fn begin_row(&mut self, row: TerrainRow) {
        self.fog = if row.depth > self.fog_start {
            let t = ((row.depth - self.fog_start) / (self.far - self.fog_start).max(Fixed::ONE))
                .clamp(Fixed::ZERO, Fixed::ONE);
            t * t
        } else {
            Fixed::ZERO
        };
        self.row_has_shadows = !self.shadows.is_empty();
    }

    fn shade(&self, color: u32) -> u32 {
        if self.fog.is_zero() {
            color | 0xff00_0000
        } else {
            let k = (self.fog * 230).to_int().clamp(0, 230);
            lerp_u32(color, self.env.haze, k)
        }
    }

    fn overlay(&self, [wx, neg_wz]: [Fixed; 2], column: &mut TerrainColumn<'_, '_, '_>) {
        let wz = -neg_wz;
        let extent = Fixed::from_int(self.harbor.extent());
        if wx < Fixed::ZERO || wz < Fixed::ZERO || wx >= extent || wz >= extent {
            return;
        }
        let cell = self.harbor.layout.cell([wx, wz]);
        if !self.harbor.layout.on_bridge(cell) {
            return;
        }
        for bridge in self.harbor.bridges.into_iter().flatten() {
            let Some(h) = bridge.height([wx, wz]) else {
                continue;
            };
            if h <= Fixed::from_ratio(1, 4) {
                continue;
            }
            let bounds = bridge.footprint();
            let across_axis = 1 - bridge.axis;
            let across_coord = if across_axis == 0 { wx } else { wz };
            let along_coord = if bridge.axis == 0 { wx } else { wz };
            let local_across =
                across_coord - Fixed::from_int(bounds.min[across_axis] as i32 * CELL_SIZE);
            let local_along = along_coord - Fixed::from_int(bridge.start as i32 * CELL_SIZE);
            let width = Fixed::from_int(CELL_SIZE * 3);

            let edge = local_across < Fixed::from_ratio(16, 10)
                || local_across > width - Fixed::from_ratio(16, 10);
            let center_line = (local_across - width * Fixed::HALF).abs() < Fixed::from_ratio(6, 10)
                && local_along.to_int().rem_euclid(6) < 3;
            let ramp_warning = (local_along.to_int() == 5
                || local_along.to_int() == bridge.length() as i32 - 6)
                && local_across.to_int().rem_euclid(2) == 0;

            let mut top = if edge {
                self.env.bridge_curb
            } else if ramp_warning {
                u32::from_le_bytes([242, 74, 56, 255])
            } else if center_line {
                self.env.bridge_dash
            } else {
                self.env.bridge_deck
            };
            if self.in_shadow(wx, wz) {
                top = lerp_u32(top, self.env.shadow_tint, 96);
            }
            let on_ramp = h < Fixed::from_int(BRIDGE_HEIGHT);
            let base = if on_ramp {
                (h - Fixed::from_ratio(22, 10)).max(Fixed::ZERO)
            } else {
                (h - BRIDGE_THICKNESS).max(Fixed::ZERO)
            };
            let top_wall = if on_ramp && !edge {
                lerp_u32(top, self.env.bridge_under, 38)
            } else {
                self.env.bridge_wall
            };
            let walls = [self.env.bridge_under, top_wall];
            column.slab(
                base,
                Fixed::from_ratio(9, 10),
                self.shade(top),
                self.shade(self.env.bridge_under),
                walls.into_iter().map(|c| self.shade(c)),
            );
            break;
        }
    }

    fn height_at(&self, [wx, neg_wz]: [Fixed; 2]) -> Option<(Fixed, Self::Sample)> {
        let wz = -neg_wz;
        let extent = Fixed::from_int(self.harbor.extent());
        if wx >= Fixed::ZERO && wz >= Fixed::ZERO && wx < extent && wz < extent {
            let [col, row] = self.harbor.layout.cell([wx, wz]);
            if self.harbor.layout.on_land(col, row) {
                if self.harbor.layout.blocked(col, row) {
                    let height = self.harbor.layout.building_height(col, row);
                    return Some((
                        Fixed::from_int(i32::from(height)),
                        GroundKind::Building { col, row, height },
                    ));
                }
                return Some((Fixed::ZERO, GroundKind::Quay { col, row }));
            }
        }
        let shoal = self.near_land(wx, wz);
        let under_bridge = self.under_bridge(wx, wz);
        Some((
            WATER_LEVEL,
            GroundKind::Water {
                shoal,
                under_bridge,
            },
        ))
    }

    fn colors(&self, [wx, neg_wz]: [Fixed; 2], _: Fixed, sample: Self::Sample) -> [u32; 2] {
        let wz = -neg_wz;
        let e = self.env;
        match sample {
            GroundKind::Water {
                shoal,
                under_bridge,
            } => {
                let ix = wx.to_int();
                let iz = wz.to_int();
                let t = (self.tick / 6) as i32;
                let swell_a = Fixed::sin_deg(Fixed::from_int((ix * 9 + iz * 5 + t * 6) % 360));
                let swell_b = Fixed::cos_deg(Fixed::from_int((ix * 4 - iz * 11 - t * 4) % 360));
                let swell = swell_a + swell_b * Fixed::from_ratio(6, 10);
                let sparkle = water_glint_hash(ix >> 1, iz >> 1, (self.tick / 14) as i32);

                let mut color = if shoal >= 2 {
                    if swell > Fixed::from_ratio(2, 10) || (sparkle & 3) == 0 {
                        e.water_foam
                    } else {
                        e.water_shallow
                    }
                } else if shoal == 1 {
                    if swell > Fixed::from_ratio(95, 100) {
                        e.water_crest
                    } else if swell > Fixed::from_ratio(-2, 10) {
                        e.water_shallow
                    } else {
                        e.water_mid
                    }
                } else if swell > Fixed::from_ratio(11, 10)
                    && sparkle == 0
                    && self.fog < Fixed::HALF
                {
                    e.water_glint
                } else if swell > Fixed::from_ratio(75, 100) {
                    e.water_crest
                } else if swell > Fixed::from_ratio(-15, 100) {
                    e.water_mid
                } else {
                    e.water_deep
                };
                if under_bridge {
                    color = lerp_u32(color, e.water_shadow, 145);
                }
                [color, color]
            }
            GroundKind::Building { col, row, height } => {
                let variant = (col * 3 + row * 5 + usize::from(self.harbor.phase)) % 3;
                let [roof_main, roof_trim, wall] = e.roof_colors[variant];
                let lx = wx.to_int().rem_euclid(CELL_SIZE).unsigned_abs() as usize;
                let lz = wz.to_int().rem_euclid(CELL_SIZE).unsigned_abs() as usize;
                let is_trim = lx == 0
                    || lz == 0
                    || lx + 1 == CELL_SIZE as usize
                    || lz + 1 == CELL_SIZE as usize;
                let top = if is_trim {
                    roof_trim
                } else if lx.is_multiple_of(2) {
                    roof_main
                } else {
                    lerp_u32(roof_main, wall, 52)
                };
                let wall_col = if height >= 7 {
                    lerp_u32(wall, e.ambient_shadow, 48)
                } else {
                    wall
                };
                [top, wall_col]
            }
            GroundKind::Quay { col, row } => {
                let ix = wx.to_int();
                let iz = wz.to_int();
                let lx = ix.rem_euclid(CELL_SIZE);
                let lz = iz.rem_euclid(CELL_SIZE);
                let layout = &self.harbor.layout;
                let side = layout.side();
                let edge_x = (lx == 0 && (col == 0 || !layout.on_land(col - 1, row)))
                    || (lx == CELL_SIZE - 1 && (col + 1 >= side || !layout.on_land(col + 1, row)));
                let edge_z = (lz == 0 && (row == 0 || !layout.on_land(col, row - 1)))
                    || (lz == CELL_SIZE - 1 && (row + 1 >= side || !layout.on_land(col, row + 1)));

                let mut top = if edge_x || edge_z {
                    e.curb_top
                } else if let Some(color) = self.special_deck_color(wx, wz, col, row) {
                    color
                } else {
                    let freight = self.harbor.docks[2..]
                        .iter()
                        .flatten()
                        .any(|d| d.contains_cell([col, row]));
                    if freight {
                        if (lx == 0 || lz == 0) && (ix + iz).rem_euclid(4) < 2 {
                            e.freight_stripe
                        } else {
                            e.freight_a
                        }
                    } else if lx == 0 || lz == 0 {
                        e.joint
                    } else {
                        match tile_hash(col, row, self.harbor.phase) % 7 {
                            0 | 1 => e.concrete_b,
                            2 => e.concrete_c,
                            _ => e.concrete_a,
                        }
                    }
                };

                let building_ao = (col > 0 && layout.blocked(col - 1, row) && lx <= 1)
                    || (row > 0 && layout.blocked(col, row - 1) && lz <= 1);
                if building_ao {
                    top = lerp_u32(top, e.ambient_shadow, 90);
                } else if self.in_shadow(wx, wz) {
                    top = lerp_u32(top, e.shadow_tint, if self.night { 128 } else { 104 });
                }
                if self.storm_active {
                    let loc = Location { point: [wx, wz] };
                    if loc.within(self.harbor.field(), Fixed::from_int(11)) {
                        let pulse = if (self.tick / 3).is_multiple_of(2) {
                            52
                        } else {
                            28
                        };
                        top = lerp_u32(top, u32::from_le_bytes([188, 72, 244, 255]), pulse);
                    }
                }
                let wall = if (ix + iz) % 3 == 0 {
                    e.seawall_wet
                } else {
                    e.seawall_top
                };
                [top, wall]
            }
        }
    }
}

fn tile_hash(x: usize, z: usize, seed: u16) -> u32 {
    let h = (x as u32).wrapping_mul(0x9e37_79b9)
        ^ (z as u32).wrapping_mul(0x85eb_ca6b)
        ^ u32::from(seed);
    (h ^ (h >> 16)).wrapping_mul(0x7feb_352d) >> 20
}

fn water_glint_hash(x: i32, z: i32, phase: i32) -> u32 {
    let h = (x as u32).wrapping_mul(0x9e37_79b9)
        ^ (z as u32).wrapping_mul(0x85eb_ca6b)
        ^ (phase as u32).wrapping_mul(0xc2b2_ae35);
    ((h ^ (h >> 16)).wrapping_mul(0x7feb_352d) >> 20) & 31
}
