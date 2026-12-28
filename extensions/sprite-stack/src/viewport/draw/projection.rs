use crate::{
    Camera, FrameSize, Pose,
    geometry::trig,
    raster::{CameraPoint, FrameCamera, Projection, SceneCanvas, sprites::StackTransform},
};
use mirui::types::{Fixed, Fixed64, Point, Rect};

pub(super) type V3 = [Fixed; 3];

/// Result of projecting a 3D world point into frame or viewport coordinates.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectedPoint {
    pub point: Point,
    pub scale: Fixed,
    pub depth: Fixed,
}

/// World-space picking ray parameterized by camera depth `t`:
/// `point(t) = origin + direction * t`. Y is up.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorldRay {
    pub origin: [Fixed64; 3],
    pub direction: [Fixed64; 3],
}

#[mirui::native]
impl WorldRay {
    /// Evaluates `origin + direction * t` in world coordinates.
    pub fn at(&self, t: Fixed64) -> [Fixed64; 3] {
        let [ox, oy, oz] = self.origin;
        let [dx, dy, dz] = self.direction;
        [
            ox + t.mul_wide(dx),
            oy + t.mul_wide(dy),
            oz + t.mul_wide(dz),
        ]
    }
}

/// Maps world X/Y/Z to a screen projection. Y is up.
pub struct ViewProjection {
    pub(super) projection: Projection,
    pub(super) origin: V3,
    pub(super) yaw: (Fixed, Fixed),
    pub(super) pitch: (Fixed, Fixed),
    pub(super) roll: (Fixed, Fixed),
    pub(super) radius: Fixed,
}

fn inverse_trig(v: (Fixed, Fixed)) -> (Fixed64, Fixed64) {
    let (s, c) = (Fixed64::from(v.0), Fixed64::from(v.1));
    let norm = s * s + c * c;
    if norm.is_zero() {
        (Fixed64::ZERO, Fixed64::ZERO)
    } else {
        (s / norm, c / norm)
    }
}

fn rotate_inverse(a: Fixed64, b: Fixed64, (s, c): (Fixed64, Fixed64)) -> (Fixed64, Fixed64) {
    (c * a + s * b, c * b - s * a)
}

fn fixed_in_range(value: Fixed64) -> bool {
    value >= Fixed64::from(Fixed::MIN) && value <= Fixed64::from(Fixed::MAX)
}

impl ViewProjection {
    pub(in crate::viewport) fn from_frame(camera: FrameCamera, range: Fixed) -> Self {
        let sin_cos = |radians| (Fixed::sin_rad(radians), Fixed::cos_rad(radians));
        // `FrameCamera.roll_rad` is already handled by 2D `RollMapping` on the output sheet.
        // Keep 3D camera-space roll at zero here so content viewports never double-roll.
        Self {
            projection: camera.projection,
            origin: camera.position,
            yaw: sin_cos(camera.yaw_rad),
            pitch: sin_cos(camera.pitch_rad),
            roll: (Fixed::ZERO, Fixed::ONE),
            radius: range,
        }
    }

    /// Maps a scene camera with a resolved target to a viewport in pixels.
    pub fn from_camera(
        camera: Camera,
        size: [usize; 2],
    ) -> Result<Self, mirui::render::RenderError> {
        Ok(Self::from_plane(camera, Self::camera_plane(camera, size)?))
    }

    pub(super) fn camera_plane(
        camera: Camera,
        [w, h]: [usize; 2],
    ) -> Result<Projection, mirui::render::RenderError> {
        let invalid = mirui::render::RenderError::InvalidGeometry;
        if !camera.scale.is_positive() {
            return Err(invalid);
        }
        let perspective = match camera.focal_distance {
            Some(distance) if distance.is_positive() => Fixed64::ONE / Fixed64::from(distance),
            Some(_) => return Err(invalid),
            None => Fixed64::ZERO,
        };
        Ok(Projection {
            perspective,
            slope: Fixed::ZERO,
            scale: camera.scale,
            center: [Fixed::from_int(w as i32) / 2, Fixed::from_int(h as i32) / 2],
        })
    }

    pub(super) fn from_plane(camera: Camera, projection: Projection) -> Self {
        Self {
            projection,
            origin: camera.center,
            yaw: trig(camera.yaw_deg),
            pitch: trig(camera.pitch_deg),
            roll: trig(camera.roll_deg),
            radius: camera.range,
        }
    }

    /// Uses a camera-space projection and its unit forward direction in world X/Z.
    pub fn horizontal(
        projection: Projection,
        origin: V3,
        forward: [Fixed; 2],
        range: Fixed,
    ) -> Self {
        Self {
            projection,
            origin,
            yaw: (forward[0], forward[1]),
            pitch: (Fixed::ZERO, Fixed::ONE),
            roll: (Fixed::ZERO, Fixed::ONE),
            radius: range,
        }
    }

    /// Returns the underlying camera-space projection.
    pub const fn projection(&self) -> Projection {
        self.projection
    }

    /// Transforms a world point into camera-aligned `(right, up, depth)` coordinates.
    pub fn world_to_camera(&self, world: [Fixed; 3]) -> CameraPoint {
        CameraPoint::from_internal(self.camera_point(world))
    }

    /// Projects a world point into frame pixel coordinates, scale, and camera depth.
    pub fn project_world(&self, world: [Fixed; 3]) -> Option<ProjectedPoint> {
        let [x, y, scale, depth] = self
            .projection
            .project_camera(self.world_to_camera(world))?;
        Some(ProjectedPoint {
            point: Point::new(x, y),
            scale,
            depth,
        })
    }

    /// Projects a world point directly into layout viewport coordinates for the given
    /// `viewport` rectangle and `frame_size` placement.
    pub fn project_to_viewport(
        &self,
        world: [Fixed; 3],
        viewport: Rect,
        frame_size: FrameSize,
    ) -> Option<ProjectedPoint> {
        let pixels = frame_size.pixels();
        if !viewport.w.is_positive() || !viewport.h.is_positive() || pixels.contains(&0) {
            return None;
        }
        let projected = self.project_world(world)?;
        let rect = frame_size.placed(viewport);
        let [sx, sy] = if let Some(scale) = frame_size.integer_scale() {
            [Fixed::from(scale.get()); 2]
        } else {
            [
                rect.w / Fixed::from(pixels[0]),
                rect.h / Fixed::from(pixels[1]),
            ]
        };
        if !sx.is_positive() || !sy.is_positive() {
            return None;
        }
        Some(ProjectedPoint {
            point: Point::new(
                rect.x + projected.point.x * sx,
                rect.y + projected.point.y * sy,
            ),
            scale: projected.scale * sx.min(sy),
            depth: projected.depth,
        })
    }

    /// Projects a 3D world segment into frame pixels, clipping against the near plane
    /// when perspective projection is active.
    pub fn project_segment(&self, a: [Fixed; 3], b: [Fixed; 3]) -> Option<[ProjectedPoint; 2]> {
        let ca = self.camera_point(a);
        let cb = self.camera_point(b);
        let (sa, sb) = crate::raster::quads::clip_near_segment(&self.projection, ca, cb)?;
        let perspective = !self.projection.perspective.is_zero();
        let into_projected = |[x, y, depth, d]: [Fixed; 4]| ProjectedPoint {
            point: Point::new(x, y),
            scale: if perspective {
                self.projection.scale / d
            } else {
                self.projection.scale
            },
            depth,
        };
        Some([into_projected(sa), into_projected(sb)])
    }

    /// World-space eye position for perspective views, or `None` for orthographic views.
    pub fn eye_position(&self) -> Option<[Fixed; 3]> {
        if self.projection.perspective.is_zero() {
            return None;
        }
        let inv_p = Fixed64::ONE.div_wide(self.projection.perspective);
        let offset = self.camera_to_world([
            Fixed64::ZERO,
            -inv_p,
            Fixed64::from(self.projection.slope).mul_wide(inv_p),
        ]);
        let world = core::array::from_fn(|i| Fixed64::from(self.origin[i]) + offset[i]);
        if world.iter().all(|&v| fixed_in_range(v)) {
            Some(world.map(Fixed64::to_fixed))
        } else {
            None
        }
    }

    /// Unprojects a frame pixel point into a world-space [`WorldRay`]
    /// parameterized by camera depth `t` (`point(t) = origin + direction * t`).
    pub fn unproject_ray(&self, frame_point: Point) -> Option<WorldRay> {
        if !self.projection.scale.is_positive() {
            return None;
        }
        let inv_scale = Fixed64::ONE.div_wide(Fixed64::from(self.projection.scale));
        let dx = (Fixed64::from(frame_point.x) - Fixed64::from(self.projection.center[0]))
            .mul_wide(inv_scale);
        let dy = (Fixed64::from(self.projection.center[1]) - Fixed64::from(frame_point.y))
            .mul_wide(inv_scale);
        let offset = self.camera_to_world([dx, Fixed64::ZERO, dy]);
        let forward = self.camera_to_world([
            Fixed64::ZERO,
            Fixed64::ONE,
            -Fixed64::from(self.projection.slope),
        ]);
        let origin = core::array::from_fn(|i| Fixed64::from(self.origin[i]) + offset[i]);
        let direction =
            core::array::from_fn(|i| forward[i] + offset[i].mul_wide(self.projection.perspective));
        Some(WorldRay { origin, direction })
    }

    /// Unprojects a layout viewport point into a world-space [`WorldRay`] using
    /// `viewport` and `frame_size` placement.
    pub fn unproject_viewport_ray(
        &self,
        viewport_point: Point,
        viewport: Rect,
        frame_size: FrameSize,
    ) -> Option<WorldRay> {
        let frame_point = frame_size.frame_point(viewport, viewport_point)?;
        self.unproject_ray(frame_point)
    }

    /// Intersects the unprojected ray through `frame_point` with the horizontal plane `y = plane_y`.
    ///
    /// Returns `None` when the ray is parallel to the plane, hits behind the near plane,
    /// or lies outside representable `Fixed` world coordinates.
    pub fn unproject_horizontal_plane(
        &self,
        frame_point: Point,
        plane_y: Fixed,
    ) -> Option<[Fixed; 3]> {
        let ray = self.unproject_ray(frame_point)?;
        self.intersect_horizontal_plane(ray, plane_y)
    }

    /// Unprojects a layout viewport point onto the horizontal world plane `y = plane_y`.
    ///
    /// Returns `None` when the viewport or frame size is invalid, the ray is parallel
    /// to the plane, hits behind the near plane, or lies outside representable `Fixed`
    /// world coordinates.
    pub fn unproject_viewport_plane(
        &self,
        viewport_point: Point,
        viewport: Rect,
        frame_size: FrameSize,
        plane_y: Fixed,
    ) -> Option<[Fixed; 3]> {
        let ray = self.unproject_viewport_ray(viewport_point, viewport, frame_size)?;
        self.intersect_horizontal_plane(ray, plane_y)
    }

    fn intersect_horizontal_plane(&self, ray: WorldRay, plane_y: Fixed) -> Option<[Fixed; 3]> {
        if ray.direction[1].is_zero() {
            return None;
        }
        let t = (Fixed64::from(plane_y) - ray.origin[1]).div_wide(ray.direction[1]);
        let max_t = Fixed64::from_int(1 << 25);
        if t.abs() > max_t {
            return None;
        }
        if !self.projection.perspective.is_zero() {
            let denom = Fixed64::ONE + self.projection.perspective.mul_wide(t);
            if denom < Fixed64::from(Projection::NEAR_DENOMINATOR) {
                return None;
            }
        }
        let wx = ray.origin[0] + t.mul_wide(ray.direction[0]);
        let wz = ray.origin[2] + t.mul_wide(ray.direction[2]);
        if fixed_in_range(wx) && fixed_in_range(wz) {
            Some([wx.to_fixed(), plane_y, wz.to_fixed()])
        } else {
            None
        }
    }

    /// Frame pixel Y coordinate of the horizontal vanishing line.
    ///
    /// Returns `None` for orthographic views, overhead/inverted views (`cos(pitch) <= 0`),
    /// or rolled cameras (where the horizon is tilted rather than a single Y coordinate).
    pub fn horizon_y(&self) -> Option<Fixed> {
        if self.projection.perspective.is_zero()
            || self.roll != (Fixed::ZERO, Fixed::ONE)
            || !self.pitch.1.is_positive()
        {
            return None;
        }
        let tan_pitch = Fixed64::from(self.pitch.0).div_wide(Fixed64::from(self.pitch.1));
        let slope_total = tan_pitch + Fixed64::from(self.projection.slope);
        let delta = Fixed64::from(self.projection.scale)
            .mul_wide(slope_total)
            .div_wide(self.projection.perspective);
        let y = Fixed64::from(self.projection.center[1]) - delta;
        fixed_in_range(y).then(|| y.to_fixed())
    }

    fn camera_to_world(&self, [right, depth, up]: [Fixed64; 3]) -> [Fixed64; 3] {
        let (right, up) = rotate_inverse(right, up, inverse_trig(self.roll));
        let (forward, y) = rotate_inverse(depth, up, inverse_trig(self.pitch));
        let (x, z) = rotate_inverse(right, forward, inverse_trig(self.yaw));
        [x, y, z]
    }

    fn camera_point(&self, point: V3) -> V3 {
        self.vector(core::array::from_fn(|i| point[i] - self.origin[i]))
    }

    fn vector(&self, [x, y, z]: V3) -> V3 {
        let (s, c) = self.yaw;
        let (sp, cp) = self.pitch;
        let forward = x * s + z * c;
        let right = x * c - z * s;
        let depth = forward * cp - y * sp;
        let up = y * cp + forward * sp;
        let (sr, cr) = self.roll;
        if sr.is_zero() && cr == Fixed::ONE {
            [right, depth, up]
        } else {
            [right * cr - up * sr, depth, right * sr + up * cr]
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct InstancePose {
    pub(super) position: V3,
    pub(super) yaw: (Fixed, Fixed),
    pub(super) pitch: (Fixed, Fixed),
    pub(super) roll: (Fixed, Fixed),
    pub(super) scale: V3,
}
impl InstancePose {
    pub(super) fn new(pose: Pose) -> Self {
        Self {
            position: pose.position,
            yaw: trig(pose.yaw),
            pitch: trig(pose.pitch),
            roll: trig(pose.roll),
            scale: pose.scale,
        }
    }
}
pub(super) struct ObjectProjection<'a> {
    pub(super) camera: &'a ViewProjection,
    pub(super) instance: InstancePose,
}

/// Object-local rays parameterized by camera depth. The screen plane and the eye direction
/// use the same projection, including its depth-dependent vertical offset.
pub(super) struct FieldRays {
    origin: [Fixed64; 3],
    right: [Fixed64; 3],
    up: [Fixed64; 3],
    forward: [Fixed64; 3],
    pub(super) depth: [Fixed64; 2],
    perspective: Fixed64,
    center: [Fixed; 2],
}

impl FieldRays {
    pub(super) fn through(&self, x: i32, y: i32) -> ([Fixed64; 3], [Fixed64; 3]) {
        let x = Fixed64::from(Fixed::from_int(x) + Fixed::HALF - self.center[0]);
        let y = Fixed64::from(self.center[1] - Fixed::from_int(y) - Fixed::HALF);
        let offset: [_; 3] = core::array::from_fn(|i| self.right[i] * x + self.up[i] * y);
        (
            core::array::from_fn(|i| self.origin[i] + offset[i]),
            core::array::from_fn(|i| self.forward[i] + offset[i] * self.perspective),
        )
    }
}

impl core::ops::Deref for ObjectProjection<'_> {
    type Target = InstancePose;
    fn deref(&self) -> &InstancePose {
        &self.instance
    }
}
impl<'a> ObjectProjection<'a> {
    pub(super) fn field_rays(&self) -> FieldRays {
        // Rounded sine and cosine need not have exactly unit norm.
        let (s, c) = self.yaw;
        let yaw = inverse_trig((-s, c));
        let roll = inverse_trig(self.roll);
        let (s, c) = self.pitch;
        let pitch = inverse_trig((-s, c));
        let inv_scale = self.scale.map(|s| Fixed64::ONE / Fixed64::from(s));
        let local = |[x, y, z]: [Fixed64; 3]| {
            let (x, z) = rotate_inverse(x, z, yaw);
            let (x, y) = rotate_inverse(x, y, roll);
            let (y, z) = rotate_inverse(y, z, pitch);
            [
                x.mul_wide(inv_scale[0]),
                y.mul_wide(inv_scale[1]),
                z.mul_wide(inv_scale[2]),
            ]
        };
        let camera_roll = inverse_trig(self.camera.roll);
        let camera_pitch = inverse_trig(self.camera.pitch);
        let camera_yaw = inverse_trig(self.camera.yaw);
        let axis = |x, depth, up| {
            let (x, up) = rotate_inverse(x, up, camera_roll);
            let (f, y) = rotate_inverse(depth, up, camera_pitch);
            let (x, z) = rotate_inverse(x, f, camera_yaw);
            local([x, y, z])
        };
        let p = self.camera.projection;
        let [zero, one] = [Fixed64::ZERO, Fixed64::ONE];
        let scale = one / Fixed64::from(p.scale);
        let mut depth = [Fixed::MIN.into(), Fixed::MAX.into()];
        if !p.perspective.is_zero() {
            depth[usize::from(p.perspective.is_negative())] =
                (Fixed64::from(Projection::NEAR_DENOMINATOR) - one) / p.perspective;
        }
        FieldRays {
            origin: local(core::array::from_fn(|i| {
                Fixed64::from(self.camera.origin[i]) - Fixed64::from(self.position[i])
            })),
            right: axis(scale, zero, zero),
            up: axis(zero, zero, scale),
            forward: axis(zero, one, -Fixed64::from(p.slope)),
            perspective: p.perspective,
            center: p.center,
            depth,
        }
    }

    fn vector(&self, [x, y, z]: V3) -> V3 {
        let [x, y, z] = [x * self.scale[0], y * self.scale[1], z * self.scale[2]];
        let (sr, cr) = self.roll;
        let (sp, cp) = self.pitch;
        let (sy, cy) = self.yaw;
        let (y, z) = (y * cp + z * sp, -y * sp + z * cp);
        let (x, y) = (x * cr - y * sr, x * sr + y * cr);
        [x * cy + z * sy, y, z * cy - x * sy]
    }
    pub(super) fn camera_point(&self, local: V3) -> V3 {
        let v = self.vector(local);
        self.camera
            .camera_point(core::array::from_fn(|i| self.position[i] + v[i]))
    }
    /// Precompute camera-space affine basis `(origin, axis_x, axis_y, axis_z)` in `f32`
    /// so every grid cell or voxel projects with 3 FMAs instead of 24 fixed-point multiplies.
    pub(super) fn camera_basis_f32(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let to_f32 = |v: V3| [v[0].to_f32(), v[1].to_f32(), v[2].to_f32()];
        let o = to_f32(self.camera_point([Fixed::ZERO; 3]));
        let ax = to_f32(self.camera_point([Fixed::ONE, Fixed::ZERO, Fixed::ZERO]));
        let ay = to_f32(self.camera_point([Fixed::ZERO, Fixed::ONE, Fixed::ZERO]));
        let az = to_f32(self.camera_point([Fixed::ZERO, Fixed::ZERO, Fixed::ONE]));
        (
            o,
            [ax[0] - o[0], ax[1] - o[1], ax[2] - o[2]],
            [ay[0] - o[0], ay[1] - o[1], ay[2] - o[2]],
            [az[0] - o[0], az[1] - o[1], az[2] - o[2]],
        )
    }
    pub(super) fn point(&self, local: V3) -> V3 {
        let [right, depth, up] = self.camera_point(local);
        let [x, y] = self.camera.projection.screen_point(
            right,
            up + self.camera.projection.slope * depth,
            self.camera.projection.scale,
        );
        [x, y, depth]
    }
    pub(super) fn stack(&self, layer_spacing: Fixed) -> StackTransform {
        let offset = core::array::from_fn(|i| self.position[i] - self.camera.origin[i]);
        let axes = [0, 2, 1].map(|axis| {
            let mut local = [Fixed::ZERO; 3];
            local[axis] = Fixed::ONE;
            self.vector(local)
        });
        StackTransform {
            layer_spacing,
            ..StackTransform::from_basis(offset, axes, |v| self.camera.vector(v))
        }
    }
    pub(super) fn quad(&self, tile: &mut SceneCanvas<'_, '_>, corners: [V3; 4], color: u32) {
        crate::raster::quads::draw_quad(
            tile,
            &self.camera.projection,
            corners.map(|v| self.camera_point(v)),
            color,
        );
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/viewport/draw/projection.rs"]
mod tests;
