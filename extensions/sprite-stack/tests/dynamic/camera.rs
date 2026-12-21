//! Camera and resolution values a game builds from a dynamic module.

use core::num::NonZeroU16;
use mirui::types::{Fixed, Fixed64};
use mirui_sprite_stack::raster::{CameraPoint, Projection};
use mirui_sprite_stack::{Camera, Pose, Resolution, TerrainGrid};

pub fn resolution() -> Resolution {
    Resolution::Integer {
        limit: [NonZeroU16::new(640).unwrap(), NonZeroU16::new(360).unwrap()],
        minimum: [320, 180],
        scale: NonZeroU16::new(2).unwrap(),
    }
}

pub fn camera(center: [Fixed; 3]) -> Camera {
    Camera {
        center,
        yaw_deg: Fixed::ZERO,
        pitch_deg: Fixed::from_int(55),
        roll_deg: Fixed::ZERO,
        scale: Fixed::ONE,
        focal_distance: None,
        range: Fixed::from_int(460),
    }
}

/// A world point in frame pixels, as a game places overlays over the scene.
pub fn project(camera: Camera, pixels: [u16; 2], world: [Fixed; 3]) -> Option<[Fixed; 2]> {
    let projection = Projection {
        perspective: Fixed64::ZERO,
        slope: Fixed::ZERO,
        scale: camera.scale,
        center: [Fixed::from(pixels[0]) / 2, Fixed::from(pixels[1]) / 2],
    };
    let x = world[0] - camera.center[0];
    let y = world[1] - camera.center[1];
    let z = world[2] - camera.center[2];
    let (s, c) = (
        Fixed::sin_deg(camera.yaw_deg),
        Fixed::cos_deg(camera.yaw_deg),
    );
    let (sp, cp) = (
        Fixed::sin_deg(camera.pitch_deg),
        Fixed::cos_deg(camera.pitch_deg),
    );
    let forward = x * s + z * c;
    let right = x * c - z * s;
    let depth = forward * cp - y * sp;
    let up = y * cp + forward * sp;
    let [fx, fy, _, _] = projection.project_camera(CameraPoint::new(right, up, depth))?;
    Some([fx, fy])
}

pub fn probe() -> i32 {
    let at = project(
        camera([Fixed::ZERO; 3]),
        [640, 360],
        [Fixed::from_int(40), Fixed::ZERO, Fixed::from_int(20)],
    );
    let placed = match at {
        Some([x, y]) => x.to_int() * 1000 + y.to_int(),
        None => -1,
    };
    let c = camera([Fixed::from_int(3), Fixed::ZERO, Fixed::ONE]);
    let o = Camera::overhead();
    let d = Camera::default();
    let r = match resolution() {
        Resolution::Integer {
            scale,
            limit,
            minimum,
        } => i32::from(scale.get()) * 1000 + i32::from(limit[1].get()) + i32::from(minimum[0]),
        Resolution::Native => -1,
    };
    let native = if Resolution::default() == Resolution::Native {
        1
    } else {
        0
    };
    let focal = match o.focal_distance {
        Some(f) => f.to_int(),
        None => 7,
    };
    let pose = Pose::at(1, 2, 3);
    let fitted = resolution().fit([640, 360]);
    let fit_bonus = i32::from(fitted.pixels()[0]) + i32::from(fitted.pixels()[1]);
    let grid_cell = match TerrainGrid::finite([8, 8], Fixed::from_int(4)) {
        Ok(grid) => match grid.cell_at(Fixed::from_int(9), Fixed::from_int(5)) {
            Some([cx, cz]) => i32::from(cx) * 10 + i32::from(cz),
            None => -1,
        },
        Err(_) => -2,
    };
    c.pitch_deg.to_int() * 10_000_000
        + o.pitch_deg.to_int() * 100_000
        + c.center[0].to_int() * 10_000
        + r
        + native
        + focal * 10
        + i32::from(d.focal_distance.is_none())
        + pose.position[2].to_int()
        + placed * 0x100
        + fit_bonus
        + grid_cell
}
