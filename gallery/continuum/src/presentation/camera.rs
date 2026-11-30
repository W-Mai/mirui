use crate::math::{PI, clamp, cos, sin, to_fixed};
use crate::sim::{CameraMode, ContinuumSim};
use mirui::types::{Fixed, Fixed64};
use mirui_sprite_stack::raster::{FrameCamera, Projection, sprites::StackTransform};
use mirui_sprite_stack::{FrameSize, WorldCamera};

/// Resolved per-frame 3D camera basis shared by terrain marching, 3D highway ribbon,
/// `SolidStack` models, ground VFX, and `WorldCamera` roll mapping.
#[derive(Clone, Copy)]
pub struct RoadCamera {
    pub frame: FrameCamera,
    pub roll_enabled: bool,
    pub pivot_y: Fixed,
    pub eye_world: [f32; 3],
    pub yaw_rad: f32,
    pub sin_yaw: f32,
    pub cos_yaw: f32,
    pub far_depth: f32,
    pub horizon_y: f32,
    pub mode: CameraMode,
}

impl RoadCamera {
    pub fn from_sim(sim: &ContinuumSim, size: FrameSize, banner_mode: bool) -> Self {
        let [w_u16, h_u16] = size.pixels();
        let w = f32::from(w_u16).max(16.0);
        let h = f32::from(h_u16).max(16.0);
        let car = sim.car;

        // Ultra-wide narrow windows automatically adopt side-scrolling landscape banner mode!
        let effective_mode = if banner_mode && sim.camera_mode == CameraMode::Chase {
            CameraMode::SideScroll
        } else if sim.camera_mode == CameraMode::Director {
            // Director cycles gracefully every 9 seconds between cinematic angles.
            match ((sim.time_s / 9.0) as usize) % 5 {
                0 => CameraMode::Chase,
                1 => CameraMode::Diorama,
                2 => CameraMode::Drone,
                3 => CameraMode::SideScroll,
                _ => CameraMode::Chase,
            }
        } else {
            sim.camera_mode
        };

        let fwd_x = sin(car.heading);
        let fwd_z = cos(car.heading);
        let right_x = cos(car.heading);
        let right_z = -sin(car.heading);

        // Landing dip & subtle high-speed vibration.
        let shake_y = -car.suspension_compress * 0.45
            + if car.speed_mps > 30.0 {
                sin(sim.time_s * 38.0) * 0.06
            } else {
                0.0
            };

        let (eye, yaw, slope, focal, scale_factor, cy_frac, far_depth) = match effective_mode {
            CameraMode::Chase => {
                // Cinematic low chase: car sits in lower third, sweeping 220 m vista ahead!
                let back = 15.5;
                let up = 5.4 + shake_y;
                let look_yaw = car.heading + car.steer_angle * 0.14;
                (
                    [car.x - fwd_x * back, car.y + up, car.z - fwd_z * back],
                    look_yaw,
                    0.11,
                    19.5,
                    0.072,
                    0.46,
                    225.0,
                )
            }
            CameraMode::Diorama => {
                // High 3/4 miniature SpriteStack diorama angle — showcases voxel relief!
                let back = 22.0;
                let side = 14.0;
                let up = 18.0;
                (
                    [
                        car.x - fwd_x * back + right_x * side,
                        car.y + up,
                        car.z - fwd_z * back + right_z * side,
                    ],
                    car.heading - 0.52,
                    0.42,
                    36.0,
                    0.062,
                    0.48,
                    210.0,
                )
            }
            CameraMode::Drone => {
                // Sweeping elevated aerial view orbiting gently above the road.
                let orbit = sin(sim.time_s * 0.28) * 0.48;
                let back = 32.0;
                let side = sin(sim.time_s * 0.28) * 24.0;
                let up = 24.0;
                (
                    [
                        car.x - fwd_x * back + right_x * side,
                        car.y + up,
                        car.z - fwd_z * back + right_z * side,
                    ],
                    car.heading - orbit * 0.65,
                    0.46,
                    44.0,
                    0.056,
                    0.44,
                    240.0,
                )
            }
            CameraMode::SideScroll => {
                // 《千里江山图》 scrolling panoramic side-3/4 banner camera!
                let side = 15.0;
                let fwd_lead = -6.0;
                let up = 8.5;
                (
                    [
                        car.x + right_x * side + fwd_x * fwd_lead,
                        car.y + up,
                        car.z + right_z * side + fwd_z * fwd_lead,
                    ],
                    car.heading - PI * 0.28,
                    0.26,
                    28.0,
                    0.072,
                    0.50,
                    210.0,
                )
            }
            CameraMode::Hood => {
                // Low windscreen / hood view — raw speed sensation!
                let fwd = 1.4;
                let up = 2.35 + shake_y * 0.5;
                (
                    [car.x + fwd_x * fwd, car.y + up, car.z + fwd_z * fwd],
                    car.heading,
                    0.06,
                    16.5,
                    0.078,
                    0.47,
                    235.0,
                )
            }
            CameraMode::Surveyor => {
                // High civil-engineering surveyor vantage showing 300 m of corridor & bridges!
                let back = 36.0;
                let up = 44.0;
                (
                    [car.x - fwd_x * back, car.y + up, car.z - fwd_z * back],
                    car.heading,
                    0.66,
                    58.0,
                    0.046,
                    0.40,
                    280.0,
                )
            }
            CameraMode::Director => unreachable!(),
        };

        let min_dim = w.min(h);
        let scale = (min_dim * scale_factor).max(3.5);
        let center_x = w * 0.5;
        let center_y = h * cy_frac;
        let perspective = Fixed64::from_f32(1.0 / focal);
        let horizon_y = center_y - scale * slope * focal;

        // True corkscrew roll + subtle cornering bank!
        let corner_bank = if effective_mode == CameraMode::Chase {
            clamp(-car.steer_angle * 0.08, -0.08, 0.08)
        } else {
            0.0
        };
        let total_roll = car.roll + corner_bank;
        let roll_enabled = total_roll.abs() > 0.005;

        let projection = Projection {
            perspective,
            slope: to_fixed(slope),
            scale: to_fixed(scale),
            center: [to_fixed(center_x), to_fixed(center_y)],
        };

        let frame = FrameCamera {
            projection,
            position: [to_fixed(eye[0]), to_fixed(eye[1]), to_fixed(eye[2])],
            yaw: to_fixed(yaw),
            pitch: to_fixed(slope),
            roll: to_fixed(total_roll),
        };

        Self {
            frame,
            roll_enabled,
            pivot_y: to_fixed(h * 0.5),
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
    pub fn world_to_camera_f32(&self, wx: f32, wy: f32, wz: f32) -> [f32; 3] {
        let rx = wx - self.eye_world[0];
        let ry = wy - self.eye_world[1];
        let rz = wz - self.eye_world[2];
        let right = rx * self.cos_yaw - rz * self.sin_yaw;
        let depth = rx * self.sin_yaw + rz * self.cos_yaw;
        [right, depth, ry]
    }

    /// Projects world `[x, y, z]` to screen `[sx, sy, depth]`. Returns `None` behind near plane.
    #[inline]
    pub fn project_world_f32(&self, wx: f32, wy: f32, wz: f32) -> Option<[f32; 3]> {
        let [right, depth, up] = self.world_to_camera_f32(wx, wy, wz);
        let persp = self.frame.projection.perspective.to_f32();
        let denom = 1.0 + persp * depth;
        if denom < 0.14 || depth < -8.0 {
            return None;
        }
        let sc = self.frame.projection.scale.to_f32() / denom;
        let slope = self.frame.projection.slope.to_f32();
        let cx = self.frame.projection.center[0].to_f32();
        let cy = self.frame.projection.center[1].to_f32();
        let sx = cx + sc * right;
        let sy = cy - sc * (up + slope * depth);
        Some([sx, sy, depth])
    }

    /// Builds a `StackTransform` for a 3D `SolidStack` at `(pos, yaw, pitch, roll, scale)`.
    pub fn object_transform(
        &self,
        pos: [f32; 3],
        yaw: f32,
        pitch: f32,
        roll: f32,
        scale: f32,
    ) -> StackTransform {
        let (sy, cy) = (sin(yaw), cos(yaw));
        let (sp, cp) = (sin(pitch), cos(pitch));
        let (sr, cr) = (sin(roll), cos(roll));

        let rotate = |[lx, ly, lz]: [f32; 3]| -> [f32; 3] {
            let rx = lx * cr - ly * sr;
            let ry = lx * sr + ly * cr;
            let rz = lz;
            let px = rx;
            let py = ry * cp - rz * sp;
            let pz = ry * sp + rz * cp;
            [px * cy + pz * sy, py, -px * sy + pz * cy]
        };

        let vec_to_cam = |[vx, vy, vz]: [f32; 3]| -> [Fixed; 3] {
            let right = vx * self.cos_yaw - vz * self.sin_yaw;
            let depth = vx * self.sin_yaw + vz * self.cos_yaw;
            [to_fixed(right), to_fixed(depth), to_fixed(vy)]
        };

        let origin_f = self.world_to_camera_f32(pos[0], pos[1], pos[2]);
        StackTransform {
            origin: [
                to_fixed(origin_f[0]),
                to_fixed(origin_f[1]),
                to_fixed(origin_f[2]),
            ],
            axes: [
                vec_to_cam(rotate([1.0, 0.0, 0.0])),
                vec_to_cam(rotate([0.0, 0.0, 1.0])),
                vec_to_cam(rotate([0.0, 1.0, 0.0])),
            ],
            scale: to_fixed(scale),
            layer_spacing: Fixed::ONE,
            depth_radius: Fixed::ZERO,
        }
    }
}
