use crate::math::{PI, clamp, cos, div_wide, fx, fxi, mul_wide, sin};
use crate::sim::{CameraMode, ContinuumSim};
use mirui::types::{Fixed, Fixed64};
use mirui_sprite_stack::raster::{FrameCamera, Projection, sprites::StackTransform};
use mirui_sprite_stack::{FrameSize, WorldCamera};

/// Resolved per-frame 3D camera basis in pure `Fixed` / `Fixed64` arithmetic.
#[derive(Clone, Copy)]
pub struct RoadCamera {
    pub frame: FrameCamera,
    pub roll_enabled: bool,
    pub pivot_y: Fixed,
    pub eye_world: [Fixed; 3],
    pub yaw_rad: Fixed,
    pub sin_yaw: Fixed,
    pub cos_yaw: Fixed,
    pub far_depth: Fixed,
    pub horizon_y: Fixed,
    pub mode: CameraMode,
}

impl RoadCamera {
    pub fn from_sim(sim: &ContinuumSim, size: FrameSize, banner_mode: bool) -> Self {
        let [w_u16, h_u16] = size.pixels();
        let w = fxi(i32::from(w_u16).max(16));
        let h = fxi(i32::from(h_u16).max(16));
        let car = sim.car;

        let effective_mode = if banner_mode && sim.camera_mode == CameraMode::Chase {
            CameraMode::SideScroll
        } else if sim.camera_mode == CameraMode::Director {
            match ((sim.time_s / 8).to_int().max(0) as usize) % 6 {
                0 => CameraMode::Chase,
                1 => CameraMode::Low,
                2 => CameraMode::Drone,
                3 => CameraMode::Front,
                4 => CameraMode::SideScroll,
                _ => CameraMode::Diorama,
            }
        } else {
            sim.camera_mode
        };

        let fwd_x = sin(car.heading);
        let fwd_z = cos(car.heading);
        let right_x = cos(car.heading);
        let right_z = -sin(car.heading);

        let shake_y = -mul_wide(car.suspension_compress, fx(45, 100))
            + if car.speed_mps > fxi(30) {
                mul_wide(sin(sim.time_s * 38), fx(6, 100))
            } else {
                Fixed::ZERO
            };

        let (eye, yaw, slope, focal, scale_factor, cy_frac, far_depth) = match effective_mode {
            CameraMode::Chase => {
                let back = fx(31, 2);
                let up = fx(54, 10) + shake_y;
                let look_yaw = car.heading + mul_wide(car.steer_angle, fx(14, 100));
                (
                    [
                        car.x - mul_wide(fwd_x, back),
                        car.y + up,
                        car.z - mul_wide(fwd_z, back),
                    ],
                    look_yaw,
                    fx(11, 100),
                    fx(39, 2),
                    fx(72, 1000),
                    fx(46, 100),
                    fxi(225),
                )
            }
            CameraMode::Diorama => {
                let back = fxi(22);
                let side = fxi(14);
                let up = fxi(18);
                (
                    [
                        car.x - mul_wide(fwd_x, back) + mul_wide(right_x, side),
                        car.y + up,
                        car.z - mul_wide(fwd_z, back) + mul_wide(right_z, side),
                    ],
                    car.heading - fx(52, 100),
                    fx(42, 100),
                    fxi(36),
                    fx(62, 1000),
                    fx(48, 100),
                    fxi(210),
                )
            }
            CameraMode::Drone => {
                let phase = mul_wide(sim.time_s, fx(28, 100));
                let orbit = mul_wide(sin(phase), fx(48, 100));
                let back = fxi(32);
                let side = sin(phase) * 24;
                let up = fxi(24);
                (
                    [
                        car.x - mul_wide(fwd_x, back) + mul_wide(right_x, side),
                        car.y + up,
                        car.z - mul_wide(fwd_z, back) + mul_wide(right_z, side),
                    ],
                    car.heading - mul_wide(orbit, fx(65, 100)),
                    fx(46, 100),
                    fxi(44),
                    fx(56, 1000),
                    fx(44, 100),
                    fxi(240),
                )
            }
            CameraMode::SideScroll => {
                let side = fxi(15);
                let fwd_lead = fxi(-6);
                let up = fx(17, 2);
                (
                    [
                        car.x + mul_wide(right_x, side) + mul_wide(fwd_x, fwd_lead),
                        car.y + up,
                        car.z + mul_wide(right_z, side) + mul_wide(fwd_z, fwd_lead),
                    ],
                    car.heading - mul_wide(PI, fx(28, 100)),
                    fx(26, 100),
                    fxi(28),
                    fx(72, 1000),
                    Fixed::HALF,
                    fxi(210),
                )
            }
            CameraMode::Low => {
                // Heroic low-slung asphalt-skimming angle highlighting the wide GT stance & hover discs.
                let back = fx(21, 2);
                let side = fx(-22, 10);
                let up = fx(22, 10) + shake_y / 2;
                (
                    [
                        car.x - mul_wide(fwd_x, back) + mul_wide(right_x, side),
                        car.y + up,
                        car.z - mul_wide(fwd_z, back) + mul_wide(right_z, side),
                    ],
                    car.heading + fx(14, 100),
                    fx(4, 100),
                    fxi(17),
                    fx(76, 1000),
                    fx(52, 100),
                    fxi(225),
                )
            }
            CameraMode::Front => {
                // Forward-mounted reverse commercial angle showcasing the sculpted GT wedge nose & DRLs!
                let ahead = fx(21, 2);
                let side = fx(26, 10);
                let up = fx(27, 10) + shake_y / 2;
                (
                    [
                        car.x + mul_wide(fwd_x, ahead) + mul_wide(right_x, side),
                        car.y + up,
                        car.z + mul_wide(fwd_z, ahead) + mul_wide(right_z, side),
                    ],
                    car.heading + PI - fx(22, 100),
                    fx(8, 100),
                    fxi(18),
                    fx(76, 1000),
                    fx(50, 100),
                    fxi(220),
                )
            }
            CameraMode::Hood => {
                let fwd = fx(14, 10);
                let up = fx(235, 100) + shake_y / 2;
                (
                    [
                        car.x + mul_wide(fwd_x, fwd),
                        car.y + up,
                        car.z + mul_wide(fwd_z, fwd),
                    ],
                    car.heading,
                    fx(6, 100),
                    fx(33, 2),
                    fx(78, 1000),
                    fx(47, 100),
                    fxi(235),
                )
            }
            CameraMode::Surveyor => {
                let back = fxi(36);
                let up = fxi(44);
                (
                    [
                        car.x - mul_wide(fwd_x, back),
                        car.y + up,
                        car.z - mul_wide(fwd_z, back),
                    ],
                    car.heading,
                    fx(66, 100),
                    fxi(58),
                    fx(46, 1000),
                    fx(40, 100),
                    fxi(280),
                )
            }
            CameraMode::Director => unreachable!(),
        };

        let min_dim = w.min(h);
        let scale = mul_wide(min_dim, scale_factor).max(fx(7, 2));
        let center_x = w / 2;
        let center_y = mul_wide(h, cy_frac);
        let perspective = Fixed64::ONE.div_wide(Fixed64::from_fixed(focal));
        let horizon_y = center_y - mul_wide(mul_wide(scale, slope), focal);

        let corner_bank = if effective_mode == CameraMode::Chase {
            clamp(
                -mul_wide(car.steer_angle, fx(8, 100)),
                fx(-8, 100),
                fx(8, 100),
            )
        } else {
            Fixed::ZERO
        };
        let total_roll = car.roll + corner_bank;
        let roll_enabled = total_roll.abs() > fx(1, 128);

        let projection = Projection {
            perspective,
            slope,
            scale,
            center: [center_x, center_y],
        };

        let frame = FrameCamera {
            projection,
            position: eye,
            yaw_rad: yaw,
            pitch_rad: slope,
            roll_rad: total_roll,
        };

        Self {
            frame,
            roll_enabled,
            pivot_y: h / 2,
            eye_world: eye,
            yaw_rad: yaw,
            sin_yaw: sin(yaw),
            cos_yaw: cos(yaw),
            far_depth,
            horizon_y,
            mode: effective_mode,
        }
    }

    pub fn world_camera(&self) -> WorldCamera {
        WorldCamera {
            camera: self.frame,
            pivot: self.pivot_y,
            roll: self.roll_enabled,
        }
    }

    /// Converts world `[x, y, z]` into camera `[right, depth, up]`.
    #[inline]
    pub fn world_to_camera(&self, wx: Fixed, wy: Fixed, wz: Fixed) -> [Fixed; 3] {
        let rx = wx - self.eye_world[0];
        let ry = wy - self.eye_world[1];
        let rz = wz - self.eye_world[2];
        let right = mul_wide(rx, self.cos_yaw) - mul_wide(rz, self.sin_yaw);
        let depth = mul_wide(rx, self.sin_yaw) + mul_wide(rz, self.cos_yaw);
        [right, depth, ry]
    }

    /// Projects camera-space `[right, depth, up]` to screen `[sx, sy, depth]`.
    #[inline]
    pub fn project_camera(&self, [right, depth, up]: [Fixed; 3]) -> Option<[Fixed; 3]> {
        let denom = Fixed::ONE + self.frame.projection.apply_perspective(depth);
        if denom < fx(14, 100) || depth < fxi(-8) {
            return None;
        }
        let sc = div_wide(self.frame.projection.scale, denom);
        let slope = self.frame.projection.slope;
        let [cx, cy] = self.frame.projection.center;
        let sx = cx + mul_wide(sc, right);
        let sy = cy - mul_wide(sc, up + mul_wide(slope, depth));
        Some([sx, sy, depth])
    }

    /// Projects world `[x, y, z]` to screen `[sx, sy, depth]`. Returns `None` behind near plane.
    #[inline]
    pub fn project_world(&self, wx: Fixed, wy: Fixed, wz: Fixed) -> Option<[Fixed; 3]> {
        self.project_camera(self.world_to_camera(wx, wy, wz))
    }

    /// Builds a `StackTransform` for a 3D `SolidStack` at `(pos, yaw, pitch, roll, scale)`.
    pub fn object_transform(
        &self,
        pos: [Fixed; 3],
        yaw: Fixed,
        pitch: Fixed,
        roll: Fixed,
        scale: Fixed,
    ) -> StackTransform {
        let (sy, cy) = (sin(yaw), cos(yaw));
        let (sp, cp) = (sin(pitch), cos(pitch));
        let (sr, cr) = (sin(roll), cos(roll));

        let rotate = |[lx, ly, lz]: [Fixed; 3]| -> [Fixed; 3] {
            let rx = mul_wide(lx, cr) - mul_wide(ly, sr);
            let ry = mul_wide(lx, sr) + mul_wide(ly, cr);
            let rz = lz;
            let px = rx;
            let py = mul_wide(ry, cp) + mul_wide(rz, sp);
            let pz = -mul_wide(ry, sp) + mul_wide(rz, cp);
            [
                mul_wide(px, cy) + mul_wide(pz, sy),
                py,
                -mul_wide(px, sy) + mul_wide(pz, cy),
            ]
        };

        let vec_to_cam = |[vx, vy, vz]: [Fixed; 3]| -> [Fixed; 3] {
            let right = mul_wide(vx, self.cos_yaw) - mul_wide(vz, self.sin_yaw);
            let depth = mul_wide(vx, self.sin_yaw) + mul_wide(vz, self.cos_yaw);
            [right, depth, vy]
        };

        StackTransform {
            origin: self.world_to_camera(pos[0], pos[1], pos[2]),
            axes: [
                vec_to_cam(rotate([Fixed::ONE, Fixed::ZERO, Fixed::ZERO])),
                vec_to_cam(rotate([Fixed::ZERO, Fixed::ZERO, Fixed::ONE])),
                vec_to_cam(rotate([Fixed::ZERO, Fixed::ONE, Fixed::ZERO])),
            ],
            scale,
            layer_spacing: Fixed::ONE,
            depth_radius: Fixed::ZERO,
        }
    }
}
