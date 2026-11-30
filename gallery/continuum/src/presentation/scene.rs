//! Pure fixed-point `StackViewport` scene renderer implementing `SceneLayers`.
//! Zero floating-point arithmetic, zero per-frame heap allocations.

use crate::app::{ContinuumApp, ContinuumAppHandle};
use crate::math::{
    HALF_PI, abs, clamp, cos, div_wide, fx, fxi, hash_u32, lerp_color, mul_wide, sin,
};
use crate::presentation::camera::RoadCamera;
use crate::presentation::models::{CarLivery, DEFAULT_PALETTE, ModelBank, mat};
use crate::presentation::styles::StylePassConfig;
use crate::sim::{CameraMode, ContinuumSim};
use crate::world::{
    LiquidKind, PropKind, ROAD_HALF_WIDTH, RoadStructure, TerrainMaterial, WorldBlend, WorldId,
    WorldPalette, WorldProp, blended_terrain_height, classify_material, collect_visible_props,
    shaped_ground_height,
};
use mirui::render::RenderError;
use mirui::types::{Color, Fixed};
use mirui_sprite_stack::{
    ContentFrame, FrameContent, FrameSize, ViewportContent, ViewportOutput, WorldCamera,
    raster::{FrameEffects, SceneCanvas, SceneLayers},
};

const MAX_VISIBLE_PROPS: usize = 40;
/// Rendered asphalt deck elevation above the mathematical road centerline `sample.y`.
const ROAD_DECK_OFFSET: Fixed = fx(14, 100);

struct ContinuumContent {
    compact: bool,
    bank: ModelBank,
}

pub fn continuum_content(model: ContinuumAppHandle, compact: bool) -> ViewportContent {
    let bank = ModelBank::new().expect("procedural voxel occupancy tables fit fixed budget");
    ViewportContent::from_model(
        &model,
        ContinuumAppHandle::revision,
        ContinuumContent { compact, bank },
    )
}

impl FrameContent<ContinuumApp> for ContinuumContent {
    fn output(&self) -> ViewportOutput {
        if self.compact {
            ViewportOutput::Bounded
        } else {
            ViewportOutput::Full
        }
    }

    fn camera(&self, app: &ContinuumApp, size: FrameSize) -> Result<WorldCamera, RenderError> {
        let [w, h] = size.pixels();
        let banner = !self.compact && u32::from(w) * 100 >= u32::from(h.max(1)) * 255;
        Ok(RoadCamera::from_sim(&app.sim, size, banner).world_camera())
    }

    fn prepare<'a>(
        &'a mut self,
        app: &'a ContinuumApp,
        input: ContentFrame,
    ) -> Result<(impl SceneLayers + 'a, impl FrameEffects + 'a), RenderError> {
        let [w, h] = input.size.pixels();
        let banner = !self.compact && u32::from(w) * 100 >= u32::from(h.max(1)) * 255;
        let cam = RoadCamera::from_sim(&app.sim, input.size, banner);
        Ok((
            ContinuumLayers::prepare(&app.sim, &self.bank, cam, app.livery, self.compact),
            (),
        ))
    }
}

/// Borrowed per-frame scene snapshot rendered across one or more `SceneCanvas` tiles.
pub struct ContinuumLayers<'a> {
    pub sim: &'a ContinuumSim,
    pub bank: &'a ModelBank,
    pub cam: RoadCamera,
    pub palette: WorldPalette,
    pub blend: WorldBlend,
    pub livery: CarLivery,
    pub style_pass: StylePassConfig,
    pub compact: bool,
    props: [Option<WorldProp>; MAX_VISIBLE_PROPS],
    prop_count: usize,
}

impl<'a> ContinuumLayers<'a> {
    pub fn prepare(
        sim: &'a ContinuumSim,
        bank: &'a ModelBank,
        cam: RoadCamera,
        livery: CarLivery,
        compact: bool,
    ) -> Self {
        let blend = sim.current_blend();
        let mut palette = blend.palette(sim.schedule.sky_mood);

        if sim.lightning_flash > fx(1, 100) {
            let f = mul_wide(sim.lightning_flash, fx(55, 100));
            palette.sky_zenith = lerp_color(palette.sky_zenith, Color::rgb(255, 118, 108), f);
            palette.sky_horizon = lerp_color(palette.sky_horizon, Color::rgb(255, 168, 146), f);
            palette.fog = lerp_color(palette.fog, Color::rgb(220, 96, 88), mul_wide(f, fx(7, 10)));
        }

        let mut raw_props = [WorldProp::default(); MAX_VISIBLE_PROPS];
        let cap = if compact { 18 } else { MAX_VISIBLE_PROPS };
        let prop_count = collect_visible_props(
            &sim.road,
            &sim.schedule,
            sim.car.s,
            sim.time_s,
            &mut raw_props[..cap],
        );
        let mut props = [None; MAX_VISIBLE_PROPS];
        for i in 0..prop_count {
            props[i] = Some(raw_props[i]);
        }

        let style_pass = StylePassConfig {
            active: sim.style,
            transition: sim.style_transition,
            split_curtain: sim.split_curtain,
            far_depth: cam.far_depth,
        };

        Self {
            sim,
            bank,
            cam,
            palette,
            blend,
            livery,
            style_pass,
            compact,
            props,
            prop_count,
        }
    }

    fn draw_sky(&self, tile: &mut SceneCanvas<'_, '_>) {
        let [left, top, right, bottom] = tile.color.clip;
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;
        let w = tile.color.width.max(1) as i32;
        let h = tile.color.height.max(1) as i32;
        let horizon = self
            .cam
            .horizon_y
            .to_int()
            .clamp(h * 14 / 100, h * 62 / 100)
            .max(1);

        let sun_x = (w * 74 / 100) - (sin(self.cam.yaw_rad / 2) * (w * 18 / 100)).to_int();
        let sun_y = horizon * 44 / 100;
        let sun_r = (w.min(h) * 55 / 1000).max(5);
        let sun_r2 = sun_r * sun_r;
        let halo_r = (sun_r * 38) / 10;
        let halo_r2 = (halo_r * halo_r).max(1);

        let dominant = self.blend.dominant();
        let has_stars = matches!(
            dominant,
            WorldId::City | WorldId::Space | WorldId::UpsideDown
        );
        let ridge_scale_100: i32 = match dominant {
            WorldId::Alpine => 125,
            WorldId::City => 35,
            WorldId::Coast | WorldId::Heaven => 45,
            WorldId::Desert => 55,
            _ => 85,
        };

        for y in top..bottom {
            let ly = (y - oy) as usize;
            let row_col = if y <= horizon {
                let sky_t = fx(y.clamp(0, horizon), horizon);
                lerp_color(
                    self.palette.sky_zenith,
                    self.palette.sky_horizon,
                    mul_wide(sky_t, sky_t),
                )
            } else {
                let below_t = fx(
                    (y - horizon).clamp(0, (h - horizon).max(1)),
                    (h - horizon).max(1),
                );
                lerp_color(
                    self.palette.fog,
                    self.palette.liquid_deep,
                    mul_wide(below_t, fx(7, 10)),
                )
            };

            for x in left..right {
                let lx = (x - ox) as usize;
                let idx = ly * pitch + lx;
                if idx >= tile.depth.len() || tile.depth[idx] < Fixed::MAX - Fixed::ONE {
                    continue;
                }

                let mut col = row_col;

                if y <= horizon + 2 {
                    let az = fx((x * 2 - w) * 11, w * 10) + self.cam.yaw_rad;
                    let r1 = (sin(mul_wide(az, fx(31, 10)) + Fixed::HALF) + Fixed::ONE) * 11;
                    let r2 = (sin(mul_wide(az, fx(73, 10)) - fx(11, 10)) + Fixed::ONE) * 5;
                    let ridge_h = ((r1 + r2).to_int() * ridge_scale_100 * h) / (100 * 240);
                    let ridge_top = horizon - ridge_h;

                    if y >= ridge_top {
                        let span = (horizon - ridge_top).max(1);
                        let mist = fx((y - ridge_top).clamp(0, span), span);
                        col = lerp_color(
                            self.palette.cliff,
                            self.palette.fog,
                            fx(58, 100) + mul_wide(mist, fx(32, 100)),
                        );
                    } else {
                        let dx = x - sun_x;
                        let dy = y - sun_y;
                        let d2 = dx * dx + dy * dy;
                        if d2 < sun_r2 {
                            col = self.palette.sun;
                        } else if d2 < halo_r2 {
                            let h_t = fx(halo_r2 - d2, halo_r2);
                            let glow = mul_wide(mul_wide(h_t, h_t), fx(42, 100));
                            col = lerp_color(col, self.palette.sun, glow);
                        }

                        if has_stars && y < horizon * 72 / 100 {
                            let sh = hash_u32(
                                ((x as u32).wrapping_mul(1973))
                                    ^ ((y as u32).wrapping_mul(9277))
                                    ^ 0x3141_5926,
                            );
                            if (sh & 0x3ff) == 0 {
                                col = Color::rgb(236, 242, 255);
                            }
                        }

                        if !self.compact && y < horizon * 78 / 100 && y > horizon * 14 / 100 {
                            let cx = fx(x, 72)
                                + mul_wide(self.cam.yaw_rad, fx(24, 10))
                                + self.sim.time_s / 20;
                            let cy = fx(y, 22);
                            let cloud = mul_wide(sin(cx), sin(cx * 2 + cy)) + sin(cx / 2 - cy);
                            if cloud > fx(112, 100) {
                                let ct = clamp(
                                    mul_wide(cloud - fx(112, 100), fx(85, 100)),
                                    Fixed::ZERO,
                                    fx(55, 100),
                                );
                                col = lerp_color(col, self.palette.sky_horizon, ct);
                            }
                        }
                    }
                }

                let off = idx * 4;
                if off + 4 <= tile.color.bytes.len() {
                    tile.color.bytes[off] = col.r;
                    tile.color.bytes[off + 1] = col.g;
                    tile.color.bytes[off + 2] = col.b;
                    tile.color.bytes[off + 3] = 255;
                }
            }
        }
    }

    /// Pure fixed-point per-column Voxel-Space heightfield terrain + liquid raymarcher.
    fn draw_terrain_columns(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        let [left, top, right, bottom] = tile.color.clip;
        if left >= right || top >= bottom {
            return;
        }
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;
        let proj = &self.cam.frame.projection;
        let cx = proj.center[0];
        let cy = proj.center[1];
        let scale = proj.scale.max(Fixed::HALF);
        let slope_cam = proj.slope;
        let eye = self.cam.eye_world;
        let sin_y = self.cam.sin_yaw;
        let cos_y = self.cam.cos_yaw;
        let car_sin = sin(self.sim.car.heading);
        let car_cos = cos(self.sim.car.heading);

        let far = depth_limit
            .map(|d| d.min(self.cam.far_depth))
            .unwrap_or(self.cam.far_depth);
        let (liq_kind, liq_y, _) = self.blend.blended_liquid();
        let has_liquid = liq_kind != LiquidKind::None && liq_kind != LiquidKind::OceanCeiling;
        let col_step: i32 = if !self.compact && tile.color.width > 340 {
            2
        } else {
            1
        };

        let mut x = left;
        while x < right {
            let x_end = (x + col_step).min(right);
            let screen_dx = fxi(x) + Fixed::HALF - cx;
            let ray_k = div_wide(screen_dx, scale);

            let mut horizon_row = bottom;
            let mut d = fx(7, 2);
            let mut prev_h = eye[1] - fxi(4);

            while d < far && horizon_row > top {
                let denom = Fixed::ONE + proj.apply_perspective(d);
                let right_cam = mul_wide(ray_k, denom);
                let wx = eye[0] + mul_wide(right_cam, cos_y) + mul_wide(d, sin_y);
                let wz = eye[2] - mul_wide(right_cam, sin_y) + mul_wide(d, cos_y);
                let approx_s = (self.sim.car.s
                    + mul_wide(wz - self.sim.car.z, car_cos)
                    + mul_wide(wx - self.sim.car.x, car_sin))
                .max(Fixed::ZERO);

                let raw_h = if d < fxi(180) {
                    shaped_ground_height(&self.sim.road, &self.sim.schedule, wx, wz, approx_s)
                } else {
                    blended_terrain_height(self.sim.road.seed, &self.sim.schedule, wx, wz, approx_s)
                };
                let is_liq = has_liquid && raw_h <= liq_y;
                let surf_h = if is_liq { liq_y } else { raw_h };

                let sc = div_wide(scale, denom);
                let up_rel = surf_h - eye[1];
                let sy_f = cy - mul_wide(sc, up_rel + mul_wide(slope_cam, d));
                let sy = sy_f.floor().to_int().clamp(top, bottom);

                if sy < horizon_row {
                    let df = div_wide(d, far);
                    let fog_t = clamp(
                        mul_wide(mul_wide(df, df), fx(115, 100)),
                        Fixed::ZERO,
                        fx(92, 100),
                    );
                    let col = if depth_limit.is_some() {
                        Color::rgb(0, 0, 0)
                    } else if is_liq {
                        self.shade_liquid(liq_kind, wx, wz, d, fog_t)
                    } else {
                        let step_denom = fx(3, 2) + d / 25;
                        let slope_est = div_wide(abs(surf_h - prev_h), step_denom);
                        self.shade_terrain(wx, wz, surf_h, slope_est, fog_t)
                    };

                    let fill_top = sy.max(top);
                    let fill_bot = horizon_row.min(bottom);
                    for py in fill_top..fill_bot {
                        let ly = (py - oy) as usize;
                        for px_x in x..x_end {
                            let lx = (px_x - ox) as usize;
                            let idx = ly * pitch + lx;
                            if idx < tile.depth.len() && d < tile.depth[idx] {
                                tile.depth[idx] = d;
                                if depth_limit.is_none() {
                                    let off = idx * 4;
                                    if off + 4 <= tile.color.bytes.len() {
                                        tile.color.bytes[off] = col.r;
                                        tile.color.bytes[off + 1] = col.g;
                                        tile.color.bytes[off + 2] = col.b;
                                        tile.color.bytes[off + 3] = 255;
                                    }
                                }
                            }
                        }
                    }
                    horizon_row = sy;
                }

                prev_h = surf_h;
                d += if self.compact {
                    fx(22, 10) + d / 18
                } else {
                    fx(105, 100) + d / 28
                };
            }

            x = x_end;
        }
    }

    #[inline]
    fn shade_terrain(&self, wx: Fixed, wz: Fixed, y: Fixed, slope: Fixed, fog_t: Fixed) -> Color {
        let mat_kind = classify_material(y, slope, self.blend);
        let mut base = match mat_kind {
            TerrainMaterial::GroundLow => self.palette.ground_low,
            TerrainMaterial::GroundMid => self.palette.ground_mid,
            TerrainMaterial::GroundHigh => self.palette.ground_high,
            TerrainMaterial::Cliff => self.palette.cliff,
            TerrainMaterial::Liquid => self.palette.liquid_surface,
        };
        if mat_kind == TerrainMaterial::Cliff {
            let strata = sin(mul_wide(y, fx(55, 100)) + wx / 66);
            if strata > fx(35, 100) {
                base = lerp_color(base, Color::rgb(230, 232, 236), fx(14, 100));
            } else if strata < fx(-45, 100) {
                base = lerp_color(base, Color::rgb(24, 28, 34), fx(22, 100));
            }
        } else {
            let shade = clamp(
                fx(86, 100) + sin(wx / 25 + wz / 33) / 12 - mul_wide(slope, fx(22, 100)),
                fx(58, 100),
                fx(108, 100),
            );
            let k = (shade * 256).to_int().clamp(140, 276);
            base = Color::rgb(
                ((i32::from(base.r) * k) >> 8).min(255) as u8,
                ((i32::from(base.g) * k) >> 8).min(255) as u8,
                ((i32::from(base.b) * k) >> 8).min(255) as u8,
            );
        }
        lerp_color(base, self.palette.fog, fog_t)
    }

    #[inline]
    fn shade_liquid(
        &self,
        kind: LiquidKind,
        wx: Fixed,
        wz: Fixed,
        depth: Fixed,
        fog_t: Fixed,
    ) -> Color {
        let t = self.sim.time_s;
        let col = match kind {
            LiquidKind::Lava => {
                let crack = mul_wide(sin(wx / 7 + t), cos(wz / 8 - t / 2));
                if crack > fx(38, 100) {
                    self.palette.liquid_surface
                } else {
                    lerp_color(
                        self.palette.liquid_deep,
                        Color::rgb(36, 18, 16),
                        fx(55, 100),
                    )
                }
            }
            LiquidKind::CloudSea => {
                let billow = mul_wide(sin(wx / 28 + t / 4), cos(wz / 36 - t / 5)) / 2 + Fixed::HALF;
                lerp_color(
                    self.palette.liquid_deep,
                    self.palette.liquid_surface,
                    billow,
                )
            }
            _ => {
                let wave = sin(wx / 6 + wz / 9 + t * 2) / 2 + Fixed::HALF;
                let base = lerp_color(self.palette.liquid_deep, self.palette.liquid_surface, wave);
                if wave > fx(88, 100) && depth < fxi(140) {
                    lerp_color(base, self.palette.sun, fx(42, 100))
                } else {
                    base
                }
            }
        };
        lerp_color(col, self.palette.fog, mul_wide(fog_t, fx(88, 100)))
    }

    fn draw_road_ribbon(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        let (s_start, s_end) = if self.cam.mode == CameraMode::Front {
            (
                (self.sim.car.s - self.cam.far_depth).max(self.sim.road.first_s()),
                (self.sim.car.s + fxi(22)).min(self.sim.road.last_s()),
            )
        } else {
            (
                (self.sim.car.s - fxi(18)).max(self.sim.road.first_s()),
                (self.sim.car.s + self.cam.far_depth).min(self.sim.road.last_s()),
            )
        };

        let mut s = s_start;
        while s < s_end {
            let near_car = abs(s - self.sim.car.s) < fxi(24);
            let seg_step = if near_car {
                fx(5, 2)
            } else if self.compact {
                fxi(10)
            } else {
                fxi(7)
            };
            let s_next = (s + seg_step).min(s_end);
            let a = self.sim.road.sample_at(s);
            let b = self.sim.road.sample_at(s_next);

            let (ra_x, ra_z) = (cos(a.heading), -sin(a.heading));
            let (rb_x, rb_z) = (cos(b.heading), -sin(b.heading));
            let hw = ROAD_HALF_WIDTH;
            let sh_w = hw + Fixed::ONE;

            let dist_from_car = abs(s - self.sim.car.s);
            let d_norm = div_wide(dist_from_car, self.cam.far_depth);
            let fog_t = clamp(mul_wide(d_norm, d_norm), Fixed::ZERO, fx(85, 100));
            // Keep road comparison bias tight near the car and scale gently with distance
            // where the terrain raymarch step grows coarser; stored depth remains true 3D depth.
            let road_bias = fx(32, 100) + mul_wide(d_norm, fx(155, 100));
            let deck_col = lerp_color(self.palette.road_deck, self.palette.fog, fog_t);
            let sh_col = lerp_color(self.palette.road_shoulder, self.palette.fog, fog_t);
            let stripe_col = lerp_color(
                self.palette.road_stripe,
                self.palette.fog,
                mul_wide(fog_t, fx(3, 4)),
            );

            let sh_ax = mul_wide(ra_x, sh_w);
            let sh_az = mul_wide(ra_z, sh_w);
            let sh_bx = mul_wide(rb_x, sh_w);
            let sh_bz = mul_wide(rb_z, sh_w);
            let hw_ax = mul_wide(ra_x, hw);
            let hw_az = mul_wide(ra_z, hw);
            let hw_bx = mul_wide(rb_x, hw);
            let hw_bz = mul_wide(rb_z, hw);
            // Draw left and right shoulder strips separately outside the asphalt deck so
            // consecutive segments never bleed shoulder pixels across deck seams.
            self.draw_world_quad(
                tile,
                [
                    [a.x - sh_ax, a.y + fx(6, 100), a.z - sh_az],
                    [a.x - hw_ax, a.y + fx(10, 100), a.z - hw_az],
                    [b.x - hw_bx, b.y + fx(10, 100), b.z - hw_bz],
                    [b.x - sh_bx, b.y + fx(6, 100), b.z - sh_bz],
                ],
                sh_col,
                -road_bias,
                depth_limit.is_some(),
            );
            self.draw_world_quad(
                tile,
                [
                    [a.x + hw_ax, a.y + fx(10, 100), a.z + hw_az],
                    [a.x + sh_ax, a.y + fx(6, 100), a.z + sh_az],
                    [b.x + sh_bx, b.y + fx(6, 100), b.z + sh_bz],
                    [b.x + hw_bx, b.y + fx(10, 100), b.z + hw_bz],
                ],
                sh_col,
                -road_bias,
                depth_limit.is_some(),
            );
            self.draw_world_quad(
                tile,
                [
                    [a.x - hw_ax, a.y + ROAD_DECK_OFFSET, a.z - hw_az],
                    [a.x + hw_ax, a.y + ROAD_DECK_OFFSET, a.z + hw_az],
                    [b.x + hw_bx, b.y + ROAD_DECK_OFFSET, b.z + hw_bz],
                    [b.x - hw_bx, b.y + ROAD_DECK_OFFSET, b.z - hw_bz],
                ],
                deck_col,
                -(road_bias + fx(10, 100)),
                depth_limit.is_some(),
            );

            if ((s.to_int() / 14) & 1) == 0 {
                let sw = fx(28, 100);
                let sw_ax = mul_wide(ra_x, sw);
                let sw_az = mul_wide(ra_z, sw);
                let sw_bx = mul_wide(rb_x, sw);
                let sw_bz = mul_wide(rb_z, sw);
                self.draw_world_quad(
                    tile,
                    [
                        [
                            a.x - sw_ax,
                            a.y + ROAD_DECK_OFFSET + fx(4, 100),
                            a.z - sw_az,
                        ],
                        [
                            a.x + sw_ax,
                            a.y + ROAD_DECK_OFFSET + fx(4, 100),
                            a.z + sw_az,
                        ],
                        [
                            b.x + sw_bx,
                            b.y + ROAD_DECK_OFFSET + fx(4, 100),
                            b.z + sw_bz,
                        ],
                        [
                            b.x - sw_bx,
                            b.y + ROAD_DECK_OFFSET + fx(4, 100),
                            b.z - sw_bz,
                        ],
                    ],
                    stripe_col,
                    -(road_bias + fx(18, 100)),
                    depth_limit.is_some(),
                );
            }

            if matches!(
                a.structure,
                RoadStructure::Bridge | RoadStructure::Corkscrew
            ) {
                let rail_col = if a.structure == RoadStructure::Corkscrew {
                    Color::rgb(255, 64, 68)
                } else {
                    lerp_color(self.palette.bridge_pier, self.palette.fog, fog_t)
                };
                let rail_off = hw + fx(65, 100);
                for side in [-Fixed::ONE, Fixed::ONE] {
                    let off_s = mul_wide(side, rail_off);
                    let rx_a = mul_wide(ra_x, off_s);
                    let rz_a = mul_wide(ra_z, off_s);
                    let rx_b = mul_wide(rb_x, off_s);
                    let rz_b = mul_wide(rb_z, off_s);
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x + rx_a, a.y - fx(3, 2), a.z + rz_a],
                            [a.x + rx_a, a.y + fx(85, 100), a.z + rz_a],
                            [b.x + rx_b, b.y + fx(85, 100), b.z + rz_b],
                            [b.x + rx_b, b.y - fx(3, 2), b.z + rz_b],
                        ],
                        rail_col,
                        fx(-75, 100),
                        depth_limit.is_some(),
                    );
                }
            }

            if a.structure == RoadStructure::Tunnel {
                let wall_col = Color::rgb(26, 30, 38);
                let ceil_col = Color::rgb(18, 22, 28);
                let th = fx(74, 10);
                let tw = hw + fx(9, 10);
                for side in [-Fixed::ONE, Fixed::ONE] {
                    let off_s = mul_wide(side, tw);
                    let rx_a = mul_wide(ra_x, off_s);
                    let rz_a = mul_wide(ra_z, off_s);
                    let rx_b = mul_wide(rb_x, off_s);
                    let rz_b = mul_wide(rb_z, off_s);
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x + rx_a, a.y, a.z + rz_a],
                            [a.x + rx_a, a.y + th, a.z + rz_a],
                            [b.x + rx_b, b.y + th, b.z + rz_b],
                            [b.x + rx_b, b.y, b.z + rz_b],
                        ],
                        wall_col,
                        -Fixed::HALF,
                        depth_limit.is_some(),
                    );
                }
                let tw_ax = mul_wide(ra_x, tw);
                let tw_az = mul_wide(ra_z, tw);
                let tw_bx = mul_wide(rb_x, tw);
                let tw_bz = mul_wide(rb_z, tw);
                self.draw_world_quad(
                    tile,
                    [
                        [a.x - tw_ax, a.y + th, a.z - tw_az],
                        [a.x + tw_ax, a.y + th, a.z + tw_az],
                        [b.x + tw_bx, b.y + th, b.z + tw_bz],
                        [b.x - tw_bx, b.y + th, b.z - tw_bz],
                    ],
                    ceil_col,
                    -Fixed::HALF,
                    depth_limit.is_some(),
                );
                if ((s.to_int() / 21) & 1) == 0 {
                    let lw = fx(11, 10);
                    let lx_a = mul_wide(ra_x, lw);
                    let lz_a = mul_wide(ra_z, lw);
                    let lx_b = mul_wide(rb_x, lw);
                    let lz_b = mul_wide(rb_z, lw);
                    let ly = th - fx(15, 100);
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x - lx_a, a.y + ly, a.z - lz_a],
                            [a.x + lx_a, a.y + ly, a.z + lz_a],
                            [b.x + lx_b, b.y + ly, b.z + lz_b],
                            [b.x - lx_b, b.y + ly, b.z - lz_b],
                        ],
                        Color::rgb(255, 214, 134),
                        fx(-8, 10),
                        depth_limit.is_some(),
                    );
                }
            }

            if self.cam.mode == CameraMode::Surveyor {
                let col_guide = match a.structure {
                    RoadStructure::Bridge => Color::rgb(78, 226, 255),
                    RoadStructure::Tunnel => Color::rgb(255, 166, 62),
                    _ => Color::rgb(112, 242, 168),
                };
                for side in [-Fixed::ONE, Fixed::ONE] {
                    let g0 = mul_wide(side, hw + fx(34, 10));
                    let g1 = g0 + mul_wide(side, fx(6, 10));
                    self.draw_world_quad(
                        tile,
                        [
                            [
                                a.x + mul_wide(ra_x, g0),
                                a.y + fx(3, 10),
                                a.z + mul_wide(ra_z, g0),
                            ],
                            [
                                a.x + mul_wide(ra_x, g1),
                                a.y + fx(3, 10),
                                a.z + mul_wide(ra_z, g1),
                            ],
                            [
                                b.x + mul_wide(rb_x, g1),
                                b.y + fx(3, 10),
                                b.z + mul_wide(rb_z, g1),
                            ],
                            [
                                b.x + mul_wide(rb_x, g0),
                                b.y + fx(3, 10),
                                b.z + mul_wide(rb_z, g0),
                            ],
                        ],
                        col_guide,
                        -Fixed::ONE,
                        depth_limit.is_some(),
                    );
                }
            }

            s = s_next;
        }

        if self.sim.road.surveyor_pin.active {
            let pin = self.sim.road.surveyor_pin;
            let py = blended_terrain_height(
                self.sim.road.seed,
                &self.sim.schedule,
                pin.x,
                pin.z,
                self.sim.car.s + fxi(300),
            );
            let beacon_col = Color::rgb(255, 132, 54);
            let bw = fx(12, 10);
            self.draw_world_quad(
                tile,
                [
                    [pin.x - bw, py, pin.z],
                    [pin.x + bw, py, pin.z],
                    [pin.x + bw, py + fxi(34), pin.z],
                    [pin.x - bw, py + fxi(34), pin.z],
                ],
                beacon_col,
                fx(-12, 10),
                depth_limit.is_some(),
            );
        }
    }

    fn draw_world_quad(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        corners: [[Fixed; 3]; 4],
        color: Color,
        depth_bias: Fixed,
        depth_only: bool,
    ) {
        let mut pts = [[Fixed::ZERO; 3]; 4];
        for (i, c) in corners.iter().enumerate() {
            let Some(p) = self.cam.project_world(c[0], c[1], c[2]) else {
                return;
            };
            pts[i] = p;
        }
        self.raster_tri(tile, pts[0], pts[1], pts[2], color, depth_bias, depth_only);
        self.raster_tri(tile, pts[0], pts[2], pts[3], color, depth_bias, depth_only);
    }

    /// Alpha-blends a ground decal (contact shadow / hover glow) onto the road surface
    /// without overwriting `tile.depth` so tires and chassis never get clipped by their shadow.
    fn draw_ground_decal_quad(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        corners: [[Fixed; 3]; 4],
        color: Color,
        alpha_256: i32,
        test_bias: Fixed,
    ) {
        if alpha_256 <= 0 {
            return;
        }
        let mut pts = [[Fixed::ZERO; 3]; 4];
        for (i, c) in corners.iter().enumerate() {
            let Some(p) = self.cam.project_world(c[0], c[1], c[2]) else {
                return;
            };
            pts[i] = p;
        }
        self.raster_decal_tri(tile, pts[0], pts[1], pts[2], color, alpha_256, test_bias);
        self.raster_decal_tri(tile, pts[0], pts[2], pts[3], color, alpha_256, test_bias);
    }

    /// Pure integer subpixel (`16×` fixed grid) barycentric triangle rasterizer.
    /// `depth_bias` is applied only to the depth comparison; the Z-buffer stores true 3D depth
    /// (+3 cm tie-break margin) so road surfaces beat terrain without clipping vehicles on top.
    #[allow(clippy::too_many_arguments)]
    fn raster_tri(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        a: [Fixed; 3],
        b: [Fixed; 3],
        c: [Fixed; 3],
        color: Color,
        depth_bias: Fixed,
        depth_only: bool,
    ) {
        let [left, top, right, bottom] = tile.color.clip;
        let min_x = a[0].min(b[0]).min(c[0]).floor().to_int().max(left);
        let max_x = a[0].max(b[0]).max(c[0]).ceil().to_int().min(right - 1);
        let min_y = a[1].min(b[1]).min(c[1]).floor().to_int().max(top);
        let max_y = a[1].max(b[1]).max(c[1]).ceil().to_int().min(bottom - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        // Convert screen coords to 1/16th pixel integer units (`i64`) for exact edge tests.
        let ax = i64::from((a[0] * 16).to_int());
        let ay = i64::from((a[1] * 16).to_int());
        let bx = i64::from((b[0] * 16).to_int());
        let by = i64::from((b[1] * 16).to_int());
        let cx = i64::from((c[0] * 16).to_int());
        let cy = i64::from((c[1] * 16).to_int());

        let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        if area.abs() < 16 {
            return;
        }
        let sign = if area > 0 { 1i64 } else { -1i64 };
        let abs_area = area * sign;

        let da = i64::from((a[2] * 256).to_int());
        let db = i64::from((b[2] * 256).to_int());
        let dc = i64::from((c[2] * 256).to_int());
        let bias_q8 = (depth_bias * 256).to_int();

        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;

        for y in min_y..=max_y {
            let py = i64::from(y) * 16 + 8;
            let ly = (y - oy) as usize;
            for x in min_x..=max_x {
                let px = i64::from(x) * 16 + 8;
                let w0 = ((bx - px) * (cy - py) - (by - py) * (cx - px)) * sign;
                let w1 = ((cx - px) * (ay - py) - (cy - py) * (ax - px)) * sign;
                let w2 = abs_area - w0 - w1;
                if w0 >= 0 && w1 >= 0 && w2 >= 0 {
                    let true_q8 = ((w0 * da + w1 * db + w2 * dc) / abs_area) as i32;
                    let d_test = Fixed::from_ratio(true_q8 + bias_q8, 256);
                    // Store true depth (+3 cm tie-break margin) so grounded tires never z-clip.
                    let d_store = Fixed::from_ratio(true_q8 + 8, 256);
                    let lx = (x - ox) as usize;
                    let idx = ly * pitch + lx;
                    if idx < tile.depth.len() && d_test < tile.depth[idx] {
                        tile.depth[idx] = d_store;
                        if !depth_only {
                            let off = idx * 4;
                            if off + 4 <= tile.color.bytes.len() {
                                tile.color.bytes[off] = color.r;
                                tile.color.bytes[off + 1] = color.g;
                                tile.color.bytes[off + 2] = color.b;
                                tile.color.bytes[off + 3] = 255;
                            }
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_decal_tri(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        a: [Fixed; 3],
        b: [Fixed; 3],
        c: [Fixed; 3],
        color: Color,
        alpha_256: i32,
        test_bias: Fixed,
    ) {
        let [left, top, right, bottom] = tile.color.clip;
        let min_x = a[0].min(b[0]).min(c[0]).floor().to_int().max(left);
        let max_x = a[0].max(b[0]).max(c[0]).ceil().to_int().min(right - 1);
        let min_y = a[1].min(b[1]).min(c[1]).floor().to_int().max(top);
        let max_y = a[1].max(b[1]).max(c[1]).ceil().to_int().min(bottom - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        let ax = i64::from((a[0] * 16).to_int());
        let ay = i64::from((a[1] * 16).to_int());
        let bx = i64::from((b[0] * 16).to_int());
        let by = i64::from((b[1] * 16).to_int());
        let cx = i64::from((c[0] * 16).to_int());
        let cy = i64::from((c[1] * 16).to_int());

        let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        if area.abs() < 16 {
            return;
        }
        let sign = if area > 0 { 1i64 } else { -1i64 };
        let abs_area = area * sign;

        let da = i64::from((a[2] * 256).to_int());
        let db = i64::from((b[2] * 256).to_int());
        let dc = i64::from((c[2] * 256).to_int());
        let bias_q8 = (test_bias * 256).to_int();
        let alpha = alpha_256.clamp(0, 256);
        let inv = 256 - alpha;

        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;

        for y in min_y..=max_y {
            let py = i64::from(y) * 16 + 8;
            let ly = (y - oy) as usize;
            for x in min_x..=max_x {
                let px = i64::from(x) * 16 + 8;
                let w0 = ((bx - px) * (cy - py) - (by - py) * (cx - px)) * sign;
                let w1 = ((cx - px) * (ay - py) - (cy - py) * (ax - px)) * sign;
                let w2 = abs_area - w0 - w1;
                if w0 >= 0 && w1 >= 0 && w2 >= 0 {
                    let true_q8 = ((w0 * da + w1 * db + w2 * dc) / abs_area) as i32;
                    let d_test = Fixed::from_ratio(true_q8 + bias_q8, 256);
                    let lx = (x - ox) as usize;
                    let idx = ly * pitch + lx;
                    if idx < tile.depth.len() && d_test < tile.depth[idx] {
                        let off = idx * 4;
                        if off + 4 <= tile.color.bytes.len() {
                            let dr = i32::from(tile.color.bytes[off]);
                            let dg = i32::from(tile.color.bytes[off + 1]);
                            let db_c = i32::from(tile.color.bytes[off + 2]);
                            tile.color.bytes[off] =
                                ((dr * inv + i32::from(color.r) * alpha) >> 8) as u8;
                            tile.color.bytes[off + 1] =
                                ((dg * inv + i32::from(color.g) * alpha) >> 8) as u8;
                            tile.color.bytes[off + 2] =
                                ((db_c * inv + i32::from(color.b) * alpha) >> 8) as u8;
                            tile.color.bytes[off + 3] = 255;
                        }
                    }
                }
            }
        }
    }

    fn draw_hero_car(&self, tile: &mut SceneCanvas<'_, '_>) {
        if self.cam.mode == CameraMode::Hood {
            return;
        }
        let car = self.sim.car;
        let mut palette = DEFAULT_PALETTE;
        let (main_c, shade_c, stripe_c) = self.livery.body_colors();
        palette[mat::BODY_MAIN as usize] = main_c;
        palette[mat::BODY_SHADE as usize] = shade_c;
        palette[mat::BODY_STRIPE as usize] = stripe_c;

        if car.braking {
            palette[mat::TAILLIGHT as usize] = [255, 92, 68, 255];
        }
        if car.hover.glow < fx(15, 100) {
            palette[mat::HOVER_RING as usize] = [118, 128, 142, 255];
        } else {
            let pulse = fx(85, 100) + mul_wide(sin(self.sim.time_s * 14), fx(15, 100));
            let pk = (pulse * 256).to_int().clamp(180, 256);
            palette[mat::HOVER_RING as usize] =
                [((72 * pk) >> 8) as u8, ((238 * pk) >> 8) as u8, 255, 255];
        }

        let is_dark =
            !self.blend.dominant().spec().daytime || car.current_structure == RoadStructure::Tunnel;

        let shade_fn = |_: [u8; 4], idx: usize, axis: usize, side: bool| -> u32 {
            let [r, g, b, _] = palette[idx];
            let emissive = matches!(
                idx as u8,
                mat::HEADLIGHT | mat::TAILLIGHT | mat::ENGINE_GLOW
            ) || (idx as u8 == mat::HOVER_RING && car.hover.glow >= fx(15, 100));
            if emissive {
                return u32::from_le_bytes([r, g, b, 255]);
            }
            let lit: i32 = match (axis, side) {
                (2, true) => 256,
                (2, false) => 122,
                (0, true) => 226,
                (0, false) => 168,
                (1, true) => 240,
                _ => 152,
            };
            let night_k = if is_dark { 222 } else { 256 };
            let sr = ((((i32::from(r) * lit) >> 8) * night_k) >> 8).min(255) as u8;
            let sg = ((((i32::from(g) * lit) >> 8) * night_k) >> 8).min(255) as u8;
            let sb = ((((i32::from(b) * lit) >> 8) * (night_k + 18).min(256)) >> 8).min(255) as u8;
            u32::from_le_bytes([sr, sg, sb, 255])
        };

        // Anchor the car cleanly to the rendered asphalt surface (`road.y + ROAD_DECK_OFFSET`).
        let scale = fx(145, 1000);
        let on_road_offset = if car.off_road {
            Fixed::ZERO
        } else {
            ROAD_DECK_OFFSET
        };
        let ground_y = if car.off_road {
            shaped_ground_height(&self.sim.road, &self.sim.schedule, car.x, car.z, car.s)
        } else {
            self.sim.road.sample_at(car.s).y + ROAD_DECK_OFFSET
        };
        let deck_y = car.y + on_road_offset;
        let hover_lift = mul_wide(car.hover.ride_offset(), fx(62, 100));
        let susp = mul_wide(car.suspension_compress, fx(16, 100));
        let body_y = deck_y + fx(24, 100) + hover_lift - susp;

        let rx = cos(car.heading);
        let rz = -sin(car.heading);
        let fx_v = sin(car.heading);
        let fz_v = cos(car.heading);
        let cp = cos(car.pitch);
        let sp = sin(car.pitch);

        // Pitched ground-aligned decal helper: projects onto the sloped asphalt right below the car.
        let air_h = (deck_y - ground_y).max(Fixed::ZERO);
        let air_fade_num = (fxi(4) - air_h).clamp(Fixed::ZERO, fxi(4));
        let air_fade = div_wide(air_fade_num, fxi(4));
        let decal_y = ground_y + fx(3, 100);
        let decal_corners =
            |cx: Fixed, cy: Fixed, cz: Fixed, hw: Fixed, hl: Fixed| -> [[Fixed; 3]; 4] {
                let rx_w = mul_wide(rx, hw);
                let rz_w = mul_wide(rz, hw);
                let fwd_l = mul_wide(hl, cp);
                let fx_l = mul_wide(fx_v, fwd_l);
                let fz_l = mul_wide(fz_v, fwd_l);
                let dy_l = mul_wide(hl, sp);
                [
                    [cx - rx_w - fx_l, cy - dy_l, cz - rz_w - fz_l],
                    [cx + rx_w - fx_l, cy - dy_l, cz + rz_w - fz_l],
                    [cx + rx_w + fx_l, cy + dy_l, cz + rz_w + fz_l],
                    [cx - rx_w + fx_l, cy + dy_l, cz - rz_w + fz_l],
                ]
            };

        let fold = car.hover.fold;
        let wheel_specs = [
            (fx(-122, 100), fx(154, 100), -Fixed::ONE, true),
            (fx(122, 100), fx(154, 100), Fixed::ONE, true),
            (fx(-132, 100), fx(-166, 100), -Fixed::ONE, false),
            (fx(132, 100), fx(-166, 100), Fixed::ONE, false),
        ];

        // 1. Soft outer ambient shadow (and subtle cool cyan ground-effect spill in hover mode).
        let soft_a = (air_fade * 84).to_int().clamp(0, 92);
        self.draw_ground_decal_quad(
            tile,
            decal_corners(car.x, decal_y, car.z, fx(192, 100), fx(334, 100)),
            Color::rgb(12, 16, 22),
            soft_a,
            fx(-42, 100),
        );
        if car.hover.glow > fx(15, 100) {
            let glow_a = (mul_wide(mul_wide(car.hover.glow, air_fade), fxi(52)))
                .to_int()
                .clamp(0, 62);
            self.draw_ground_decal_quad(
                tile,
                decal_corners(car.x, decal_y, car.z, fx(184, 100), fx(318, 100)),
                Color::rgb(52, 206, 240),
                glow_a,
                fx(-44, 100),
            );
        }

        // 2. Crisp dark under-chassis contact shadow anchoring the car directly onto the asphalt.
        let core_base = if car.hover.glow > fx(3, 10) { 172 } else { 196 };
        let core_a = (air_fade * core_base).to_int().clamp(0, 204);
        self.draw_ground_decal_quad(
            tile,
            decal_corners(car.x, decal_y, car.z, fx(158, 100), fx(298, 100)),
            Color::rgb(8, 11, 16),
            core_a,
            fx(-46, 100),
        );

        // 3. Per-wheel tire contact patches (or focused cyan repulsor pools directly under each pod).
        for (lx, lz, side_sign, _) in wheel_specs {
            let out_x = lx - mul_wide(side_sign, mul_wide(fold, fx(8, 100)));
            let f_proj = mul_wide(lz, cp);
            let gx = car.x + mul_wide(out_x, rx) + mul_wide(f_proj, fx_v);
            let gy = decal_y + mul_wide(lz, sp);
            let gz = car.z + mul_wide(out_x, rz) + mul_wide(f_proj, fz_v);
            if car.hover.glow > fx(25, 100) {
                let pa = (mul_wide(mul_wide(car.hover.glow, air_fade), fxi(120)))
                    .to_int()
                    .clamp(0, 128);
                self.draw_ground_decal_quad(
                    tile,
                    decal_corners(gx, gy, gz, fx(58, 100), fx(68, 100)),
                    Color::rgb(74, 232, 255),
                    pa,
                    fx(-48, 100),
                );
            } else {
                let pa = (air_fade * 212).to_int().clamp(0, 218);
                self.draw_ground_decal_quad(
                    tile,
                    decal_corners(gx, gy, gz, fx(46, 100), fx(66, 100)),
                    Color::rgb(6, 8, 12),
                    pa,
                    fx(-48, 100),
                );
            }
        }

        let body_tf = self.cam.object_transform(
            [car.x, body_y, car.z],
            car.heading,
            car.pitch,
            Fixed::ZERO,
            scale,
        );
        self.bank
            .car_body
            .draw_faces(tile, &self.cam.frame.projection, &body_tf, shade_fn);

        let wy_local =
            fx(66, 100) + mul_wide(hover_lift, fx(55, 100)) - mul_wide(fold, fx(22, 100)) - susp;
        for (lx, lz, side_sign, is_front) in wheel_specs {
            let out_x = lx - mul_wide(side_sign, mul_wide(fold, fx(8, 100)));
            let fwd_p = mul_wide(lz, cp);
            let wx = car.x + mul_wide(out_x, rx) + mul_wide(fwd_p, fx_v);
            let wz = car.z + mul_wide(out_x, rz) + mul_wide(fwd_p, fz_v);
            let wy = deck_y + mul_wide(wy_local, cp) + mul_wide(lz, sp);
            let steer = if is_front {
                mul_wide(car.steer_angle, Fixed::ONE - mul_wide(fold, fx(65, 100)))
            } else {
                Fixed::ZERO
            };
            let fold_roll = mul_wide(mul_wide(side_sign, fold), HALF_PI);
            let pod_tf = self.cam.object_transform(
                [wx, wy, wz],
                car.heading + steer,
                car.pitch,
                fold_roll,
                scale,
            );
            self.bank
                .wheel_pod
                .draw_faces(tile, &self.cam.frame.projection, &pod_tf, shade_fn);
        }
    }

    fn draw_world_props(&self, tile: &mut SceneCanvas<'_, '_>) {
        let fog = self.palette.fog;
        let far = self.cam.far_depth;
        let max_d = mul_wide(far, fx(95, 100));
        let is_dark = !self.blend.dominant().spec().daytime;

        for i in 0..self.prop_count {
            let Some(prop) = self.props[i] else {
                continue;
            };
            let cam_p = self.cam.world_to_camera(prop.x, prop.y, prop.z);
            let depth = cam_p[1];
            if depth < fxi(2) || depth > max_d {
                continue;
            }

            let (stack, base_scale) = match prop.kind {
                PropKind::PineTree => (&self.bank.pine_tree, fx(46, 100)),
                PropKind::BroadleafTree => (&self.bank.broadleaf_tree, fx(50, 100)),
                PropKind::StoneWall => (&self.bank.stone_wall, fx(34, 100)),
                PropKind::SnowPole => (&self.bank.snow_pole, fx(28, 100)),
                PropKind::StreetLamp => (&self.bank.street_lamp, fx(42, 100)),
                PropKind::Sailboat => (&self.bank.sailboat, fx(46, 100)),
                PropKind::SeaRock => (&self.bank.sea_rock, fx(55, 100)),
                PropKind::Lighthouse => (&self.bank.lighthouse, fx(65, 100)),
                PropKind::Cactus => (&self.bank.cactus, fx(36, 100)),
                PropKind::RoadSign => (&self.bank.road_sign, fx(34, 100)),
                PropKind::Tumbleweed => (&self.bank.tumbleweed, fx(24, 100)),
                PropKind::CityTower => (&self.bank.city_tower, fx(105, 100)),
                PropKind::MetroTrain => (&self.bank.metro_car, fx(42, 100)),
                PropKind::CrystalCluster => (&self.bank.crystal_cluster, fx(42, 100)),
                PropKind::RoadTorch => (&self.bank.road_torch, fx(30, 100)),
                PropKind::BasaltSpire => (&self.bank.basalt_spire, fx(54, 100)),
                PropKind::KelpStalk => (&self.bank.kelp_stalk, fx(42, 100)),
                PropKind::GlowFish => (&self.bank.glow_fish, fx(28, 100)),
                PropKind::HeavenPagoda => (&self.bank.heaven_pagoda, fx(62, 100)),
                PropKind::Crane => (&self.bank.crane, fx(32, 100)),
                PropKind::SpaceBollard => (&self.bank.space_bollard, fx(26, 100)),
                PropKind::CorkscrewArch => (&self.bank.corkscrew_arch, fx(58, 100)),
                PropKind::Tentacle => (&self.bank.tentacle, fx(46, 100)),
                PropKind::SporePod => (&self.bank.spore_pod, fx(32, 100)),
                PropKind::BridgePier => (&self.bank.bridge_pier, fx(72, 100)),
                PropKind::TunnelPortal => (&self.bank.tunnel_portal, fx(68, 100)),
            };

            let dn = div_wide(depth, far);
            let fog_t = clamp(
                mul_wide(mul_wide(dn, dn), fx(92, 100)),
                Fixed::ZERO,
                fx(88, 100),
            );
            let tf = self.cam.object_transform(
                [prop.x, prop.y, prop.z],
                prop.yaw,
                prop.pitch,
                prop.roll,
                mul_wide(base_scale, prop.scale),
            );

            stack.draw_faces(
                tile,
                &self.cam.frame.projection,
                &tf,
                |_, idx, axis, side| {
                    let [r, g, b, _] = DEFAULT_PALETTE[idx];
                    let emissive = matches!(
                        idx as u8,
                        mat::HEADLIGHT
                            | mat::TAILLIGHT
                            | mat::TOWER_WIN_WARM
                            | mat::TOWER_WIN_CYAN
                            | mat::RED_BEACON
                            | mat::RIFT_GLOW
                    );
                    let col = if emissive {
                        Color::rgb(r, g, b)
                    } else {
                        let lit: i32 = match (axis, side) {
                            (2, true) => 256,
                            (2, false) => 124,
                            (0, true) => 222,
                            (0, false) => 168,
                            (1, true) => 236,
                            _ => 152,
                        };
                        let dk = if is_dark { 205 } else { 256 };
                        Color::rgb(
                            ((((i32::from(r) * lit) >> 8) * dk) >> 8).min(255) as u8,
                            ((((i32::from(g) * lit) >> 8) * dk) >> 8).min(255) as u8,
                            ((((i32::from(b) * lit) >> 8) * (dk + 18).min(256)) >> 8).min(255)
                                as u8,
                        )
                    };
                    let final_c = lerp_color(
                        col,
                        fog,
                        if emissive {
                            mul_wide(fog_t, fx(45, 100))
                        } else {
                            fog_t
                        },
                    );
                    u32::from_le_bytes([final_c.r, final_c.g, final_c.b, 255])
                },
            );
        }
    }

    fn draw_atmosphere_fx(&self, tile: &mut SceneCanvas<'_, '_>) {
        let dominant = self.blend.dominant();
        if !matches!(
            dominant,
            WorldId::UpsideDown | WorldId::Heaven | WorldId::Desert
        ) {
            return;
        }
        let [left, top, right, bottom] = tile.color.clip;
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;
        let w = tile.color.width.max(1) as i32;
        let h = tile.color.height.max(1) as i32;
        let count = if self.compact { 10 } else { 28 };
        let time_q = self.sim.time_s;

        for i in 0..count {
            let h0 = hash_u32(0x9182_7364 ^ (i as u32).wrapping_mul(2_654_435_761));
            let base_x = (h0 % w as u32) as i32;
            let speed = 28 + (((h0 >> 10) & 31) as i32) * 2;
            let seed_y = (h0 >> 16) as i32;
            let (px, py, col, len) = match dominant {
                WorldId::UpsideDown => {
                    let y =
                        (h - ((time_q * speed).to_int() + seed_y).rem_euclid(h)).clamp(0, h - 1);
                    (base_x, y, Color::rgb(236, 98, 92), 4)
                }
                WorldId::Heaven => {
                    let x = (base_x + (time_q * 18).to_int()).rem_euclid(w);
                    let y = (seed_y + (sin(time_q + fxi(i)) * 14).to_int()).rem_euclid(h);
                    (x, y, Color::rgb(255, 244, 198), 1)
                }
                _ => {
                    let x = (base_x - (time_q * (speed * 14 / 10)).to_int()).rem_euclid(w);
                    let y = h / 2 + seed_y.rem_euclid((h / 2).max(1));
                    (x, y.clamp(0, h - 1), Color::rgb(242, 212, 162), 2)
                }
            };
            for dy in 0..len {
                let yy = py + dy;
                if px >= left && px < right && yy >= top && yy < bottom {
                    let idx = ((yy - oy) as usize) * pitch + ((px - ox) as usize);
                    let off = idx * 4;
                    if off + 4 <= tile.color.bytes.len() {
                        tile.color.bytes[off] = col.r;
                        tile.color.bytes[off + 1] = col.g;
                        tile.color.bytes[off + 2] = col.b;
                        tile.color.bytes[off + 3] = 255;
                    }
                }
            }
        }
    }
}

impl SceneLayers for ContinuumLayers<'_> {
    fn terrain(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        self.draw_terrain_columns(tile, depth_limit);
        self.draw_road_ribbon(tile, depth_limit);
    }

    fn background(&self, tile: &mut SceneCanvas<'_, '_>) {
        self.draw_sky(tile);
    }

    fn objects(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.draw_world_props(tile);
        self.draw_hero_car(tile);
        Ok(())
    }

    fn effects_behind_sprites(&self, tile: &mut SceneCanvas<'_, '_>) {
        self.draw_atmosphere_fx(tile);
    }

    fn post_tile(&self, tile: &mut SceneCanvas<'_, '_>) {
        self.style_pass.apply(tile);
    }
}
