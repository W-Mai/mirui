use crate::{
    app::FluxRun,
    gameplay::PassageFrame,
    world::{Harbor, INITIAL_EXTENT, Location},
};
use mirui::{
    anim::Tween,
    types::{Fixed, Fixed64},
};
use mirui_sprite_stack::{
    Camera, FrameSize,
    raster::{CameraPoint, Projection, sprites::StackTransform},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Viewpoint {
    Northwest,
    North,
    Northeast,
    West,
    Overhead,
    East,
    Southwest,
    South,
    Southeast,
    Follow,
}

impl Viewpoint {
    pub(crate) const COMPASS: [[Self; 3]; 3] = [
        [Self::Northwest, Self::North, Self::Northeast],
        [Self::West, Self::Overhead, Self::East],
        [Self::Southwest, Self::South, Self::Southeast],
    ];

    pub(crate) fn next_compact(self) -> Self {
        match self {
            Self::Northeast => Self::Follow,
            Self::Follow => Self::Overhead,
            Self::Overhead => Self::Northwest,
            Self::Northwest => Self::North,
            Self::North => Self::East,
            Self::East => Self::Southeast,
            Self::Southeast => Self::South,
            Self::South => Self::Southwest,
            Self::Southwest => Self::West,
            Self::West => Self::Northeast,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Northwest => "NW",
            Self::North => "N",
            Self::Northeast => "NE",
            Self::West => "W",
            Self::Overhead => "TOP",
            Self::East => "E",
            Self::Southwest => "SW",
            Self::South => "S",
            Self::Southeast => "SE",
            Self::Follow => "FOLLOW",
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Northeast => Self::Follow,
            Self::Follow => Self::Overhead,
            _ => Self::Northeast,
        }
    }

    fn frame(self, ship: Location, harbor: &Harbor) -> CameraFrame {
        let extent = harbor.extent();
        let middle = Fixed::from_int(extent / 2);
        let center = [middle, Fixed::ONE, middle];
        let fit = Fixed::from_ratio(INITIAL_EXTENT, extent);
        let (yaw, pitch) = match self {
            Self::Northwest => (-45, 41),
            Self::North => (0, 41),
            Self::Northeast => (45, 41),
            Self::West => (-90, 41),
            Self::Overhead => (0, 90),
            Self::East => (90, 41),
            Self::Southwest => (-135, 41),
            Self::South => (180, 41),
            Self::Southeast => (135, 41),
            Self::Follow => (-26, 25),
        };
        let (center, scale) = match self {
            Self::Follow => (
                [
                    ship.point[0],
                    harbor.height(ship) + Fixed::from_int(2),
                    ship.point[1],
                ],
                Fixed::from_ratio(165, 100),
            ),
            Self::Overhead => (center, fit * Fixed::from_ratio(92, 100)),
            _ => (center, fit * Fixed::from_ratio(112, 100)),
        };
        CameraFrame {
            center,
            yaw: Fixed::from_int(yaw),
            pitch: Fixed::from_int(pitch),
            scale,
            extent,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct CameraFrame {
    pub(crate) center: [Fixed; 3],
    pub(crate) yaw: Fixed,
    pub(crate) pitch: Fixed,
    pub(crate) scale: Fixed,
    pub(crate) extent: i32,
}

impl CameraFrame {
    fn interpolate(self, next: Self, progress: Fixed) -> Self {
        let between = |a, b| a + (b - a) * progress;
        let half = Fixed::from_int(180);
        let full = Fixed::from_int(360);
        let yaw = next.yaw - self.yaw;
        let yaw = if yaw > half {
            yaw - full
        } else if yaw < -half {
            yaw + full
        } else {
            yaw
        };
        Self {
            center: core::array::from_fn(|i| between(self.center[i], next.center[i])),
            yaw: self.yaw + yaw * progress,
            pitch: between(self.pitch, next.pitch),
            scale: between(self.scale, next.scale),
            extent: next.extent,
        }
    }

    pub(crate) fn camera(
        self,
        base_scale: Fixed,
        compact: bool,
        passage: Option<PassageFrame>,
    ) -> Camera {
        let mut camera = Camera {
            center: self.center,
            yaw_deg: self.yaw,
            pitch_deg: self.pitch,
            roll_deg: Fixed::ZERO,
            scale: base_scale * self.scale,
            range: Fixed::from_int(self.extent * 10 / 9),
            focal_distance: if compact {
                None
            } else {
                Some(Fixed::from_int(200 * self.extent / INITIAL_EXTENT))
            },
        };
        if let Some(passage) = passage {
            let focus = passage.focus * Fixed::from_ratio(3, 4);
            camera.center[0] += (passage.center[0] - camera.center[0]) * focus;
            camera.center[2] += (passage.center[1] - camera.center[2]) * focus;
            camera.scale = camera.scale * (Fixed::ONE + focus);
        }
        camera
    }
}

pub(crate) struct CameraRig {
    origin: CameraFrame,
    viewpoint: Viewpoint,
    transition: Tween,
}

impl CameraRig {
    pub(crate) fn new(ship: Location, harbor: &Harbor) -> Self {
        Self {
            origin: Viewpoint::Northeast.frame(ship, harbor),
            viewpoint: Viewpoint::Northeast,
            transition: Tween::ease_to(Fixed::ONE, Fixed::ONE, 0),
        }
    }

    pub(crate) fn viewpoint(&self) -> Viewpoint {
        self.viewpoint
    }

    pub(crate) fn frame(&self, ship: Location, harbor: &Harbor) -> CameraFrame {
        let target = self.viewpoint.frame(ship, harbor);
        if self.transition.is_finished() {
            target
        } else {
            self.origin.interpolate(target, self.transition.value())
        }
    }

    pub(crate) fn snap(&mut self, viewpoint: Viewpoint) {
        self.viewpoint = viewpoint;
        self.transition = Tween::ease_to(Fixed::ONE, Fixed::ONE, 0);
    }

    pub(crate) fn select(&mut self, viewpoint: Viewpoint, ship: Location, harbor: &Harbor) {
        if self.viewpoint == viewpoint {
            return;
        }
        self.origin = self.frame(ship, harbor);
        let half = Fixed::from_int(180);
        let full = Fixed::from_int(360);
        if self.origin.yaw > half {
            self.origin.yaw -= full;
        } else if self.origin.yaw < -half {
            self.origin.yaw += full;
        }
        self.viewpoint = viewpoint;
        self.transition = Tween::ease_to(Fixed::ZERO, Fixed::ONE, 280);
    }

    pub(crate) fn tick(&mut self, delta: u16) {
        self.transition.tick(delta);
    }
}

/// Resolved per-frame camera basis shared by `TerrainView`, `SolidStack`, and 3D VFX.
#[derive(Clone, Copy)]
pub(crate) struct HarborCamera {
    pub projection: Projection,
    pub origin: [Fixed; 3],
    pub yaw_sc: (Fixed, Fixed),
    pub extent: i32,
}

impl HarborCamera {
    pub(crate) fn from_model(model: &FluxRun, size: FrameSize, compact: bool) -> Self {
        let [w, h] = size.pixels().map(|v| Fixed::from_int(i32::from(v)));
        let frame = model.camera_frame;
        let extent = frame.extent.max(INITIAL_EXTENT);

        let min_side = w.min(h);
        let base_scale = if model.exhibition {
            min_side / Fixed::from_int(92)
        } else if compact {
            min_side / Fixed::from_int(104)
        } else {
            (w / Fixed::from_int(106)).min(h / Fixed::from_int(88))
        }
        .max(Fixed::from_ratio(1, 2));

        let mut center = frame.center;
        let mut scale = base_scale * frame.scale;

        if let Some(passage) = model.passage {
            let focus = passage.focus * Fixed::from_ratio(3, 4);
            center[0] += (passage.center[0] - center[0]) * focus;
            center[2] += (passage.center[1] - center[2]) * focus;
            scale = scale * (Fixed::ONE + focus * Fixed::from_ratio(85, 100));
        }

        let pitch = frame.pitch.clamp(Fixed::from_int(20), Fixed::from_int(90));
        let (slope, perspective, cy_frac) = if pitch >= Fixed::from_int(84) {
            (Fixed::ONE, Fixed64::ZERO, Fixed::HALF)
        } else if pitch <= Fixed::from_int(30) {
            let t =
                ((pitch - Fixed::from_int(25)) / Fixed::from_int(5)).clamp(Fixed::ZERO, Fixed::ONE);
            let slope = Fixed::from_ratio(32, 100) + t * Fixed::from_ratio(14, 100);
            let focal = if compact {
                Fixed64::ZERO
            } else {
                Fixed64::ONE / Fixed64::from(Fixed::from_int(96))
            };
            (
                slope,
                focal,
                Fixed::from_ratio(58, 100) - t * Fixed::from_ratio(4, 100),
            )
        } else {
            let t = ((pitch - Fixed::from_int(30)) / Fixed::from_int(54))
                .clamp(Fixed::ZERO, Fixed::ONE);
            let slope = Fixed::from_ratio(46, 100) + t * Fixed::from_ratio(54, 100);
            let persp = if compact {
                Fixed64::ZERO
            } else {
                let weight =
                    (Fixed::ONE - t * Fixed::from_ratio(115, 100)).clamp(Fixed::ZERO, Fixed::ONE);
                let dist = Fixed::from_int(175 * extent / INITIAL_EXTENT);
                Fixed64::from(weight) / Fixed64::from(dist)
            };
            (
                slope,
                persp,
                Fixed::from_ratio(54, 100) - t * Fixed::from_ratio(4, 100),
            )
        };

        let shake = i32::from(model.game.fx.shake);
        let (sx, sy) = if shake > 0 {
            let tick = model.game.result.ticks as i32;
            let mag = (shake + 1) / 3;
            let ox = if tick % 2 == 0 { mag } else { -mag };
            let oy = if (tick / 2) % 2 == 0 { mag } else { -mag };
            (Fixed::from_int(ox), Fixed::from_int(oy))
        } else {
            (Fixed::ZERO, Fixed::ZERO)
        };

        Self {
            projection: Projection {
                perspective,
                slope,
                scale,
                center: [w * Fixed::HALF + sx, h * cy_frac + sy],
            },
            origin: center,
            yaw_sc: (Fixed::sin_deg(frame.yaw), Fixed::cos_deg(frame.yaw)),
            extent,
        }
    }

    pub(crate) fn world_to_camera(&self, [wx, wy, wz]: [Fixed; 3]) -> [Fixed; 3] {
        let rx = wx - self.origin[0];
        let ry = wy - self.origin[1];
        let rz = wz - self.origin[2];
        let (s, c) = self.yaw_sc;
        [rx * c - rz * s, rx * s + rz * c, ry]
    }

    pub(crate) fn project_world(&self, world: [Fixed; 3]) -> Option<[Fixed; 4]> {
        let [right, depth, up] = self.world_to_camera(world);
        self.projection
            .project_camera(CameraPoint::new(right, up, depth))
    }

    pub(crate) fn object_transform(
        &self,
        pos: [Fixed; 3],
        yaw_deg: Fixed,
        bank_deg: Fixed,
        scale: Fixed,
    ) -> StackTransform {
        let (cs, cc) = self.yaw_sc;
        let (os, oc) = (Fixed::sin_deg(yaw_deg), Fixed::cos_deg(yaw_deg));
        let (bs, bc) = if bank_deg.is_zero() {
            (Fixed::ZERO, Fixed::ONE)
        } else {
            (Fixed::sin_deg(bank_deg), Fixed::cos_deg(bank_deg))
        };
        let to_cam = |vx: Fixed, vy: Fixed, vz: Fixed| -> [Fixed; 3] {
            [vx * cc - vz * cs, vx * cs + vz * cc, vy]
        };
        let right = to_cam(oc * bc, bs, -os * bc);
        let forward = to_cam(os, Fixed::ZERO, oc);
        let up = to_cam(-oc * bs, bc, os * bs);
        StackTransform {
            origin: self.world_to_camera(pos),
            axes: [right, forward, up],
            scale,
            layer_spacing: Fixed::ONE,
            depth_radius: Fixed::ZERO,
        }
    }
}

pub(crate) fn steer_on_screen(right: i8, up: i8, yaw: Fixed) -> [Fixed; 2] {
    if right == 0 && up == 0 {
        return [Fixed::ZERO; 2];
    }
    let sin = Fixed::sin_deg(yaw);
    let cos = Fixed::cos_deg(yaw);
    let (right, up) = (i32::from(right), i32::from(up));
    [cos * right + sin * up, cos * up - sin * right]
}
