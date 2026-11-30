//! Unified `StackViewport` scene renderer implementing `SceneLayers`:
//! - Sky dome, sun/moon, stars, clouds, lightning, distant mountain silhouettes
//! - Per-column Voxel-Space terrain & animated liquid plane (water / lava / cloud sea)
//! - Depth-tested 3D engineered highway ribbon (asphalt, shoulders, dashed stripe, bridges, tunnels, corkscrew)
//! - Procedural `SolidStack` Stratos-GT Hover Tourer (5 articulated parts) & world landmarks
//! - Depth-aware `post_tile` stylizer (Voxel, Ink, Qianjiang, Blueprint, Cel, Dither + split curtain)

use crate::app::{ContinuumApp, ContinuumAppHandle};
use crate::math::{PI, abs, ceil, clamp, cos, floor, hash_u32, lerp_color, sin, to_fixed};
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
        let banner = !self.compact && (f32::from(w) / f32::from(h.max(1))) >= 2.55;
        Ok(RoadCamera::from_sim(&app.sim, size, banner).world_camera())
    }

    fn prepare<'a>(
        &'a mut self,
        app: &'a ContinuumApp,
        input: ContentFrame,
    ) -> Result<(impl SceneLayers + 'a, impl FrameEffects + 'a), RenderError> {
        let [w, h] = input.size.pixels();
        let banner = !self.compact && (f32::from(w) / f32::from(h.max(1))) >= 2.55;
        let cam = RoadCamera::from_sim(&app.sim, input.size, banner);
        Ok((
            ContinuumLayers::prepare(&app.sim, &self.bank, cam, app.livery, self.compact),
            (),
        ))
    }
}

const MAX_VISIBLE_PROPS: usize = 40;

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

        // Upside-Down red lightning flash brightens sky & fog briefly!
        if sim.lightning_flash > 0.01 {
            let f = sim.lightning_flash * 0.55;
            palette.sky_zenith = lerp_color(palette.sky_zenith, Color::rgb(255, 118, 108), f);
            palette.sky_horizon = lerp_color(palette.sky_horizon, Color::rgb(255, 168, 146), f);
            palette.fog = lerp_color(palette.fog, Color::rgb(220, 96, 88), f * 0.7);
        }

        let mut raw_props = [WorldProp {
            kind: PropKind::PineTree,
            world: WorldId::Alpine,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            scale: 1.0,
            variant: 0,
            station_s: 0.0,
        }; MAX_VISIBLE_PROPS];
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
        let w = tile.color.width.max(1) as f32;
        let h = tile.color.height.max(1) as f32;
        let horizon = clamp(self.cam.horizon_y, h * 0.14, h * 0.62);

        let sun_x = w * 0.74 - sin(self.cam.yaw_rad * 0.5) * w * 0.18;
        let sun_y = horizon * 0.44;
        let sun_r = (w.min(h) * 0.055).max(5.0);
        let dominant = self.blend.dominant();
        let has_stars = matches!(
            dominant,
            WorldId::City | WorldId::Space | WorldId::UpsideDown
        );

        for y in top..bottom {
            let ly = (y - oy) as usize;
            let sky_t = clamp((y as f32) / horizon.max(1.0), 0.0, 1.0);
            let grad = sky_t * sky_t;
            let row_col = if (y as f32) <= horizon {
                lerp_color(self.palette.sky_zenith, self.palette.sky_horizon, grad)
            } else {
                // Below horizon fallback if a gap appears beyond far terrain.
                lerp_color(
                    self.palette.fog,
                    self.palette.liquid_deep,
                    clamp(((y as f32) - horizon) / (h - horizon).max(1.0), 0.0, 0.7),
                )
            };

            for x in left..right {
                let lx = (x - ox) as usize;
                let idx = ly * pitch + lx;
                if idx >= tile.depth.len() || tile.depth[idx] < Fixed::MAX - Fixed::ONE {
                    continue;
                }

                let mut col = row_col;

                // Distant silhouetted mountain horizon band (above horizon line).
                let xf = x as f32;
                let yf = y as f32;
                if yf <= horizon + 2.0 {
                    let az = (xf / w - 0.5) * 2.2 + self.cam.yaw_rad;
                    let ridge_h = (sin(az * 3.1 + 0.5) * 0.5 + 0.5) * 22.0
                        + (sin(az * 7.3 - 1.1) * 0.5 + 0.5) * 10.0;
                    let ridge_scale = match dominant {
                        WorldId::Alpine => 1.25,
                        WorldId::City => 0.35,
                        WorldId::Coast | WorldId::Heaven => 0.45,
                        WorldId::Desert => 0.55,
                        _ => 0.85,
                    };
                    let ridge_top = horizon - ridge_h * ridge_scale * (h / 240.0);
                    if yf >= ridge_top {
                        let mist = clamp((yf - ridge_top) / (horizon - ridge_top + 1.0), 0.0, 1.0);
                        let peak_col =
                            lerp_color(self.palette.cliff, self.palette.fog, 0.58 + mist * 0.32);
                        col = peak_col;
                    } else {
                        // Sun/Moon disc + soft halo!
                        let dx = xf - sun_x;
                        let dy = yf - sun_y;
                        let d2 = dx * dx + dy * dy;
                        let halo_r2 = (sun_r * 3.8) * (sun_r * 3.8);
                        if d2 < sun_r * sun_r {
                            col = self.palette.sun;
                        } else if d2 < halo_r2 {
                            let h_t = 1.0 - (d2 / halo_r2);
                            col = lerp_color(col, self.palette.sun, h_t * h_t * 0.42);
                        }

                        // Twinkling stars in blue-hour / space / upside-down skies.
                        if has_stars && yf < horizon * 0.72 {
                            let sh = hash_u32(
                                ((x as u32).wrapping_mul(1973))
                                    ^ ((y as u32).wrapping_mul(9277))
                                    ^ 0x3141_5926,
                            );
                            if (sh & 0x3ff) == 0 {
                                col = Color::rgb(236, 242, 255);
                            }
                        }

                        // Soft stylized cirrus cloud wisps.
                        if !self.compact && yf < horizon * 0.78 && yf > horizon * 0.14 {
                            let cx = xf * 0.014 + self.cam.yaw_rad * 2.4 + self.sim.time_s * 0.05;
                            let cy = yf * 0.045;
                            let cloud = sin(cx) * sin(cx * 2.1 + cy) + sin(cx * 0.5 - cy * 1.4);
                            if cloud > 1.12 {
                                let ct = clamp((cloud - 1.12) * 0.85, 0.0, 0.55);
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

    /// Fast per-column Voxel-Space heightfield terrain + liquid raymarcher.
    /// Writes both shaded RGBA and true perspective depth into `SceneCanvas` with zero alloc.
    fn draw_terrain_columns(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        let [left, top, right, bottom] = tile.color.clip;
        if left >= right || top >= bottom {
            return;
        }
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;
        let proj = &self.cam.frame.projection;
        let cx = proj.center[0].to_f32();
        let cy = proj.center[1].to_f32();
        let scale = proj.scale.to_f32().max(0.5);
        let slope_cam = proj.slope.to_f32();
        let persp = proj.perspective.to_f32();
        let eye = self.cam.eye_world;
        let sin_y = self.cam.sin_yaw;
        let cos_y = self.cam.cos_yaw;
        let far = depth_limit
            .map(|d| d.to_f32().min(self.cam.far_depth))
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
            let screen_dx = (x as f32 + 0.5) - cx;
            // For a screen column `screen_dx`, camera-space right at depth `d` is:
            // `right(d) = (screen_dx / scale) * (1 + persp * d)`.
            let ray_k = screen_dx / scale;

            let mut horizon_row = bottom;
            let mut d = 3.5_f32;
            let mut prev_h = eye[1] - 4.0;

            while d < far && horizon_row > top {
                let denom = 1.0 + persp * d;
                let right_cam = ray_k * denom;
                let wx = eye[0] + right_cam * cos_y + d * sin_y;
                let wz = eye[2] - right_cam * sin_y + d * cos_y;
                let approx_s = (self.sim.car.s
                    + (wz - self.sim.car.z) * cos(self.sim.car.heading)
                    + (wx - self.sim.car.x) * sin(self.sim.car.heading))
                .max(0.0);

                // Apply real roadbed cut/embankment/bridge/tunnel earthwork near the highway
                // so roads sit cleanly on carved benches with zero terrain poke-through!
                let raw_h = if d < 180.0 {
                    shaped_ground_height(&self.sim.road, &self.sim.schedule, wx, wz, approx_s)
                } else {
                    blended_terrain_height(self.sim.road.seed, &self.sim.schedule, wx, wz, approx_s)
                };
                let is_liq = has_liquid && raw_h <= liq_y;
                let surf_h = if is_liq { liq_y } else { raw_h };

                let sc = scale / denom;
                let up_rel = surf_h - eye[1];
                let sy_f = cy - sc * (up_rel + slope_cam * d);
                let sy = (floor(sy_f) as i32).clamp(top, bottom);

                if sy < horizon_row {
                    let fog_t = clamp((d / far) * (d / far) * 1.15, 0.0, 0.92);
                    let col = if depth_limit.is_some() {
                        Color::rgb(0, 0, 0)
                    } else if is_liq {
                        self.shade_liquid(liq_kind, wx, wz, d, fog_t)
                    } else {
                        let slope_est = abs(surf_h - prev_h) / (1.5 + d * 0.04);
                        self.shade_terrain(wx, wz, surf_h, slope_est, fog_t)
                    };

                    let d_fixed = to_fixed(d);
                    let fill_top = sy.max(top);
                    let fill_bot = horizon_row.min(bottom);
                    for py in fill_top..fill_bot {
                        let ly = (py - oy) as usize;
                        for px_x in x..x_end {
                            let lx = (px_x - ox) as usize;
                            let idx = ly * pitch + lx;
                            if idx < tile.depth.len() && d_fixed < tile.depth[idx] {
                                tile.depth[idx] = d_fixed;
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
                // Adaptive ray step: fine near camera for smooth cuts/hills, wider far away.
                d += if self.compact {
                    2.2 + d * 0.055
                } else {
                    1.05 + d * 0.036
                };
            }

            x = x_end;
        }
    }

    #[inline]
    fn shade_terrain(&self, wx: f32, wz: f32, y: f32, slope: f32, fog_t: f32) -> Color {
        let mat_kind = classify_material(y, slope, self.blend);
        let mut base = match mat_kind {
            TerrainMaterial::GroundLow => self.palette.ground_low,
            TerrainMaterial::GroundMid => self.palette.ground_mid,
            TerrainMaterial::GroundHigh => self.palette.ground_high,
            TerrainMaterial::Cliff => self.palette.cliff,
            TerrainMaterial::Liquid => self.palette.liquid_surface,
        };
        // Stratified rock bands (~12 m geological strata) on steep cliffs + crisp micro-texture!
        if mat_kind == TerrainMaterial::Cliff {
            let strata = sin(y * 0.55 + wx * 0.015);
            if strata > 0.35 {
                base = lerp_color(base, Color::rgb(230, 232, 236), 0.14);
            } else if strata < -0.45 {
                base = lerp_color(base, Color::rgb(24, 28, 34), 0.22);
            }
        } else {
            // Subtle directional sun shading by slope + gentle elevation contrast.
            let shade = clamp(
                0.86 + (sin(wx * 0.04 + wz * 0.03) * 0.08) - slope * 0.22,
                0.58,
                1.08,
            );
            base = Color::rgb(
                clamp(f32::from(base.r) * shade, 0.0, 255.0) as u8,
                clamp(f32::from(base.g) * shade, 0.0, 255.0) as u8,
                clamp(f32::from(base.b) * shade, 0.0, 255.0) as u8,
            );
        }
        lerp_color(base, self.palette.fog, fog_t)
    }

    #[inline]
    fn shade_liquid(&self, kind: LiquidKind, wx: f32, wz: f32, depth: f32, fog_t: f32) -> Color {
        let t = self.sim.time_s;
        let col = match kind {
            LiquidKind::Lava => {
                // Dark cooling magma crust with glowing orange-gold lava cracks!
                let crack = sin(wx * 0.14 + t * 0.8) * cos(wz * 0.12 - t * 0.6);
                if crack > 0.38 {
                    self.palette.liquid_surface
                } else {
                    lerp_color(self.palette.liquid_deep, Color::rgb(36, 18, 16), 0.55)
                }
            }
            LiquidKind::CloudSea => {
                // Soft billowy layered cloud sea beneath Heaven sky-bridges!
                let billow = sin(wx * 0.035 + t * 0.25) * cos(wz * 0.028 - t * 0.18) * 0.5 + 0.5;
                lerp_color(
                    self.palette.liquid_deep,
                    self.palette.liquid_surface,
                    billow,
                )
            }
            _ => {
                // Animated coastal / river water with crisp sunlit specular wave glints!
                let wave = sin(wx * 0.16 + wz * 0.11 + t * 2.4) * 0.5 + 0.5;
                let base = lerp_color(self.palette.liquid_deep, self.palette.liquid_surface, wave);
                if wave > 0.88 && depth < 140.0 {
                    lerp_color(base, self.palette.sun, 0.42)
                } else {
                    base
                }
            }
        };
        lerp_color(col, self.palette.fog, fog_t * 0.88)
    }

    /// Projects and depth-renders the 3D engineered highway ribbon (asphalt, shoulders,
    /// center lane stripe, bridge girders, tunnel ceiling arches, corkscrew rails, and Surveyor beacons).
    fn draw_road_ribbon(&self, tile: &mut SceneCanvas<'_, '_>, depth_limit: Option<Fixed>) {
        let s_start = (self.sim.car.s - 18.0).max(self.sim.road.first_s());
        let s_end = (self.sim.car.s + self.cam.far_depth).min(self.sim.road.last_s());

        let mut s = s_start;
        while s < s_end {
            let seg_step = if s < self.sim.car.s + 22.0 {
                2.5
            } else if self.compact {
                10.0
            } else {
                7.0
            };
            let s_next = (s + seg_step).min(s_end);
            let a = self.sim.road.sample_at(s);
            let b = self.sim.road.sample_at(s_next);

            let (ra_x, ra_z) = (cos(a.heading), -sin(a.heading));
            let (rb_x, rb_z) = (cos(b.heading), -sin(b.heading));
            let hw = ROAD_HALF_WIDTH;
            let sh_w = hw + 1.0;

            let d_norm = (s - self.sim.car.s).max(0.0) / self.cam.far_depth;
            let fog_t = clamp(d_norm * d_norm, 0.0, 0.85);
            let deck_col = lerp_color(self.palette.road_deck, self.palette.fog, fog_t);
            let sh_col = lerp_color(self.palette.road_shoulder, self.palette.fog, fog_t);
            let stripe_col = lerp_color(self.palette.road_stripe, self.palette.fog, fog_t * 0.75);

            // Road shoulders (outer strip) — crisp depth bias above earthwork bed.
            self.draw_world_quad(
                tile,
                [
                    [a.x - ra_x * sh_w, a.y + 0.04, a.z - ra_z * sh_w],
                    [a.x + ra_x * sh_w, a.y + 0.04, a.z + ra_z * sh_w],
                    [b.x + rb_x * sh_w, b.y + 0.04, b.z + rb_z * sh_w],
                    [b.x - rb_x * sh_w, b.y + 0.04, b.z - rb_z * sh_w],
                ],
                sh_col,
                -2.1,
                depth_limit.is_some(),
            );

            // Asphalt road deck.
            self.draw_world_quad(
                tile,
                [
                    [a.x - ra_x * hw, a.y + 0.14, a.z - ra_z * hw],
                    [a.x + ra_x * hw, a.y + 0.14, a.z + ra_z * hw],
                    [b.x + rb_x * hw, b.y + 0.14, b.z + rb_z * hw],
                    [b.x - rb_x * hw, b.y + 0.14, b.z - rb_z * hw],
                ],
                deck_col,
                -2.6,
                depth_limit.is_some(),
            );

            // Dashed highway center stripe (every alternate 14 m segment).
            if ((s / 14.0) as i32) % 2 == 0 {
                let sw = 0.28;
                self.draw_world_quad(
                    tile,
                    [
                        [a.x - ra_x * sw, a.y + 0.18, a.z - ra_z * sw],
                        [a.x + ra_x * sw, a.y + 0.18, a.z + ra_z * sw],
                        [b.x + rb_x * sw, b.y + 0.18, b.z + rb_z * sw],
                        [b.x - rb_x * sw, b.y + 0.18, b.z - rb_z * sw],
                    ],
                    stripe_col,
                    -2.9,
                    depth_limit.is_some(),
                );
            }

            // Bridge side girders & luminous edge rails on Bridge / Corkscrew / City viaduct!
            if matches!(
                a.structure,
                RoadStructure::Bridge | RoadStructure::Corkscrew
            ) {
                let rail_col = if a.structure == RoadStructure::Corkscrew {
                    Color::rgb(255, 64, 68)
                } else {
                    lerp_color(self.palette.bridge_pier, self.palette.fog, fog_t)
                };
                for side in [-1.0_f32, 1.0_f32] {
                    let rx_a = ra_x * side * (hw + 0.65);
                    let rz_a = ra_z * side * (hw + 0.65);
                    let rx_b = rb_x * side * (hw + 0.65);
                    let rz_b = rb_z * side * (hw + 0.65);
                    // Side girder beam hanging 1.5 m below deck + 0.9 m parapet above deck
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x + rx_a, a.y - 1.5, a.z + rz_a],
                            [a.x + rx_a, a.y + 0.85, a.z + rz_a],
                            [b.x + rx_b, b.y + 0.85, b.z + rz_b],
                            [b.x + rx_b, b.y - 1.5, b.z + rz_b],
                        ],
                        rail_col,
                        -0.75,
                        depth_limit.is_some(),
                    );
                }
            }

            // Tunnel interior dark arched walls + glowing amber ceiling lights!
            if a.structure == RoadStructure::Tunnel {
                let wall_col = Color::rgb(26, 30, 38);
                let ceil_col = Color::rgb(18, 22, 28);
                let th = 7.4;
                for side in [-1.0_f32, 1.0_f32] {
                    let rx_a = ra_x * side * (hw + 0.9);
                    let rz_a = ra_z * side * (hw + 0.9);
                    let rx_b = rb_x * side * (hw + 0.9);
                    let rz_b = rb_z * side * (hw + 0.9);
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x + rx_a, a.y, a.z + rz_a],
                            [a.x + rx_a, a.y + th, a.z + rz_a],
                            [b.x + rx_b, b.y + th, b.z + rz_b],
                            [b.x + rx_b, b.y, b.z + rz_b],
                        ],
                        wall_col,
                        -0.5,
                        depth_limit.is_some(),
                    );
                }
                // Ceiling slab
                self.draw_world_quad(
                    tile,
                    [
                        [a.x - ra_x * (hw + 0.9), a.y + th, a.z - ra_z * (hw + 0.9)],
                        [a.x + ra_x * (hw + 0.9), a.y + th, a.z + ra_z * (hw + 0.9)],
                        [b.x + rb_x * (hw + 0.9), b.y + th, b.z + rb_z * (hw + 0.9)],
                        [b.x - rb_x * (hw + 0.9), b.y + th, b.z - rb_z * (hw + 0.9)],
                    ],
                    ceil_col,
                    -0.5,
                    depth_limit.is_some(),
                );
                // Warm amber overhead strip light every 21 m
                if ((s / 21.0) as i32) % 2 == 0 {
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x - ra_x * 1.1, a.y + th - 0.15, a.z - ra_z * 1.1],
                            [a.x + ra_x * 1.1, a.y + th - 0.15, a.z + ra_z * 1.1],
                            [b.x + rb_x * 1.1, b.y + th - 0.15, b.z + rb_z * 1.1],
                            [b.x - rb_x * 1.1, b.y + th - 0.15, b.z - rb_z * 1.1],
                        ],
                        Color::rgb(255, 214, 134),
                        -0.8,
                        depth_limit.is_some(),
                    );
                }
            }

            // Surveyor Mode: glowing cyan/amber corridor guidelines on road flanks!
            if self.cam.mode == CameraMode::Surveyor {
                let col_guide = match a.structure {
                    RoadStructure::Bridge => Color::rgb(78, 226, 255),
                    RoadStructure::Tunnel => Color::rgb(255, 166, 62),
                    _ => Color::rgb(112, 242, 168),
                };
                for side in [-1.0_f32, 1.0_f32] {
                    let g_off = side * (hw + 3.4);
                    self.draw_world_quad(
                        tile,
                        [
                            [a.x + ra_x * g_off, a.y + 0.3, a.z + ra_z * g_off],
                            [
                                a.x + ra_x * (g_off + side * 0.6),
                                a.y + 0.3,
                                a.z + ra_z * (g_off + side * 0.6),
                            ],
                            [
                                b.x + rb_x * (g_off + side * 0.6),
                                b.y + 0.3,
                                b.z + rb_z * (g_off + side * 0.6),
                            ],
                            [b.x + rb_x * g_off, b.y + 0.3, b.z + rb_z * g_off],
                        ],
                        col_guide,
                        -1.0,
                        depth_limit.is_some(),
                    );
                }
            }

            s = s_next;
        }

        // Surveyor pinned target beacon column!
        if self.sim.road.surveyor_pin.active {
            let pin = self.sim.road.surveyor_pin;
            let py = blended_terrain_height(
                self.sim.road.seed,
                &self.sim.schedule,
                pin.x,
                pin.z,
                self.sim.car.s + 300.0,
            );
            let beacon_col = Color::rgb(255, 132, 54);
            self.draw_world_quad(
                tile,
                [
                    [pin.x - 1.2, py, pin.z],
                    [pin.x + 1.2, py, pin.z],
                    [pin.x + 1.2, py + 34.0, pin.z],
                    [pin.x - 1.2, py + 34.0, pin.z],
                ],
                beacon_col,
                -1.2,
                depth_limit.is_some(),
            );
        }
    }

    /// Rasterizes a convex 3D world quad into `SceneCanvas` with depth bias and tile clipping.
    fn draw_world_quad(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        corners: [[f32; 3]; 4],
        color: Color,
        depth_bias: f32,
        depth_only: bool,
    ) {
        let mut pts = [[0.0_f32; 3]; 4];
        for (i, c) in corners.iter().enumerate() {
            let Some(p) = self.cam.project_world_f32(c[0], c[1], c[2]) else {
                return;
            };
            pts[i] = p;
        }
        self.raster_tri(tile, pts[0], pts[1], pts[2], color, depth_bias, depth_only);
        self.raster_tri(tile, pts[0], pts[2], pts[3], color, depth_bias, depth_only);
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_tri(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        a: [f32; 3],
        b: [f32; 3],
        c: [f32; 3],
        color: Color,
        depth_bias: f32,
        depth_only: bool,
    ) {
        let [left, top, right, bottom] = tile.color.clip;
        let min_x = (floor(a[0].min(b[0]).min(c[0])) as i32).max(left);
        let max_x = (ceil(a[0].max(b[0]).max(c[0])) as i32).min(right - 1);
        let min_y = (floor(a[1].min(b[1]).min(c[1])) as i32).max(top);
        let max_y = (ceil(a[1].max(b[1]).max(c[1])) as i32).min(bottom - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if abs(area) < 0.05 {
            return;
        }
        let inv_area = 1.0 / area;
        let ox = tile.color.origin[0];
        let oy = tile.color.origin[1];
        let pitch = tile.color.pitch;

        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            let ly = (y - oy) as usize;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) * inv_area;
                let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -0.001 && w1 >= -0.001 && w2 >= -0.001 {
                    let depth = w0 * a[2] + w1 * b[2] + w2 * c[2] + depth_bias;
                    let d_fixed = to_fixed(depth);
                    let lx = (x - ox) as usize;
                    let idx = ly * pitch + lx;
                    if idx < tile.depth.len() && d_fixed < tile.depth[idx] {
                        tile.depth[idx] = d_fixed;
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

        // Live brake-light flare & hover-thruster ignition!
        if car.braking {
            palette[mat::TAILLIGHT as usize] = [255, 92, 68, 255];
        }
        if car.hover.glow < 0.15 {
            palette[mat::HOVER_RING as usize] = [118, 128, 142, 255];
        } else {
            let pulse = 0.85 + 0.15 * sin(self.sim.time_s * 14.0);
            palette[mat::HOVER_RING as usize] =
                [(72.0 * pulse) as u8, (238.0 * pulse) as u8, 255, 255];
        }

        let is_dark =
            !self.blend.dominant().spec().daytime || car.current_structure == RoadStructure::Tunnel;

        let shade_fn = |_: [u8; 4], idx: usize, axis: usize, side: bool| -> u32 {
            let [r, g, b, _] = palette[idx];
            let emissive = matches!(
                idx as u8,
                mat::HEADLIGHT | mat::TAILLIGHT | mat::ENGINE_GLOW
            ) || (idx as u8 == mat::HOVER_RING && car.hover.glow >= 0.15);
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

        let scale = 0.145;
        let lift = car.hover.ride_offset() * 1.15 - car.suspension_compress * 0.25;
        let body_y = car.y + lift.max(0.05);

        // Contact ground shadow + cyan hover thruster glow under the car!
        let rx = cos(car.heading);
        let rz = -sin(car.heading);
        let fx = sin(car.heading);
        let fz = cos(car.heading);
        let shadow_y = self.sim.road.sample_at(car.s).y + 0.08;
        let sw = 1.65;
        let sl = 3.1;
        let shadow_col = if car.hover.glow > 0.3 {
            Color::rgb(36, 118, 146)
        } else {
            Color::rgb(22, 26, 32)
        };
        self.draw_world_quad(
            tile,
            [
                [
                    car.x - rx * sw - fx * sl,
                    shadow_y,
                    car.z - rz * sw - fz * sl,
                ],
                [
                    car.x + rx * sw - fx * sl,
                    shadow_y,
                    car.z + rz * sw - fz * sl,
                ],
                [
                    car.x + rx * sw + fx * sl,
                    shadow_y,
                    car.z + rz * sw + fz * sl,
                ],
                [
                    car.x - rx * sw + fx * sl,
                    shadow_y,
                    car.z - rz * sw + fz * sl,
                ],
            ],
            shadow_col,
            -0.85,
            false,
        );

        // 1. Sculpted GT body shell
        let body_tf =
            self.cam
                .object_transform([car.x, body_y, car.z], car.heading, car.pitch, 0.0, scale);
        self.bank
            .car_body
            .draw_faces(tile, &self.cam.frame.projection, &body_tf, shade_fn);

        // 2. Four articulated wheel / 90°-folding hover pods (FL, FR, RL, RR)
        let fold = car.hover.fold;
        let wheel_specs = [
            (-1.22_f32, 1.54_f32, -1.0_f32, true),   // FL
            (1.22_f32, 1.54_f32, 1.0_f32, true),     // FR
            (-1.32_f32, -1.66_f32, -1.0_f32, false), // RL
            (1.32_f32, -1.66_f32, 1.0_f32, false),   // RR
        ];
        for (lx, lz, side_sign, is_front) in wheel_specs {
            let out_x = lx - side_sign * fold * 0.08;
            let wy = car.y + 0.42 + lift * 0.52 - fold * 0.18;
            let wx = car.x + out_x * rx + lz * fx;
            let wz = car.z + out_x * rz + lz * fz;
            let steer = if is_front {
                car.steer_angle * (1.0 - fold * 0.65)
            } else {
                0.0
            };
            let fold_roll = side_sign * fold * (PI * 0.5);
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
        let is_dark = !self.blend.dominant().spec().daytime;

        for i in 0..self.prop_count {
            let Some(prop) = self.props[i] else {
                continue;
            };
            let cam_p = self.cam.world_to_camera_f32(prop.x, prop.y, prop.z);
            let depth = cam_p[1];
            if depth < 2.0 || depth > far * 0.95 {
                continue;
            }

            let (stack, base_scale) = match prop.kind {
                PropKind::PineTree => (&self.bank.pine_tree, 0.44),
                PropKind::SnowPole => (&self.bank.snow_pole, 0.28),
                PropKind::Sailboat => (&self.bank.sailboat, 0.46),
                PropKind::SeaRock => (&self.bank.sea_rock, 0.55),
                PropKind::Lighthouse => (&self.bank.lighthouse, 0.65),
                PropKind::Cactus => (&self.bank.cactus, 0.36),
                PropKind::RoadSign => (&self.bank.road_sign, 0.34),
                PropKind::Tumbleweed => (&self.bank.tumbleweed, 0.24),
                PropKind::CityTower => (&self.bank.city_tower, 1.05),
                PropKind::MetroTrain => (&self.bank.metro_car, 0.42),
                PropKind::HeavenPagoda => (&self.bank.heaven_pagoda, 0.62),
                PropKind::Crane => (&self.bank.crane, 0.32),
                PropKind::CorkscrewArch => (&self.bank.corkscrew_arch, 0.58),
                PropKind::Tentacle => (&self.bank.tentacle, 0.46),
                PropKind::SporePod => (&self.bank.spore_pod, 0.32),
                PropKind::BridgePier => (&self.bank.bridge_pier, 0.72),
                PropKind::TunnelPortal => (&self.bank.tunnel_portal, 0.68),
            };

            let dn = depth / far;
            let fog_t = clamp(dn * dn * 0.92, 0.0, 0.88);
            let tf = self.cam.object_transform(
                [prop.x, prop.y, prop.z],
                prop.yaw,
                prop.pitch,
                prop.roll,
                base_scale * prop.scale,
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
                    let final_c = lerp_color(col, fog, if emissive { fog_t * 0.45 } else { fog_t });
                    u32::from_le_bytes([final_c.r, final_c.g, final_c.b, 255])
                },
            );
        }
    }

    fn draw_atmosphere_fx(&self, tile: &mut SceneCanvas<'_, '_>) {
        // Upside-Down upward-falling red rain/ash streaks OR Heaven drifting light motes!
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

        for i in 0..count {
            let h0 = hash_u32(0x9182_7364 ^ (i as u32).wrapping_mul(2654435761));
            let base_x = (h0 % w as u32) as i32;
            let speed = 28.0 + ((h0 >> 10) & 31) as f32 * 2.0;
            let (px, py, col, len) = match dominant {
                WorldId::UpsideDown => {
                    // Upward-rising eerie crimson ash streaks!
                    let y = (h
                        - (((self.sim.time_s * speed + (h0 >> 16) as f32) as i32).rem_euclid(h)))
                    .clamp(0, h - 1);
                    (base_x, y, Color::rgb(236, 98, 92), 4)
                }
                WorldId::Heaven => {
                    // Golden drifting sky motes
                    let x =
                        ((base_x + (self.sim.time_s * 18.0) as i32).rem_euclid(w)).clamp(0, w - 1);
                    let y = (((h0 >> 16) as i32 + (sin(self.sim.time_s + i as f32) * 14.0) as i32)
                        .rem_euclid(h))
                    .clamp(0, h - 1);
                    (x, y, Color::rgb(255, 244, 198), 1)
                }
                _ => {
                    // Desert blowing dust motes
                    let x = ((base_x - (self.sim.time_s * speed * 1.4) as i32).rem_euclid(w))
                        .clamp(0, w - 1);
                    let y =
                        (h / 2 + (((h0 >> 16) as i32).rem_euclid((h / 2).max(1)))).clamp(0, h - 1);
                    (x, y, Color::rgb(242, 212, 162), 2)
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
