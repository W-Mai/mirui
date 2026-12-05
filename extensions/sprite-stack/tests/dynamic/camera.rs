//! Camera and resolution values a game builds from a dynamic module.

use core::num::NonZeroU16;
use mirui::types::Fixed;
use mirui_sprite_stack::{Camera, Pose, Resolution};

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
        yaw: Fixed::ZERO,
        pitch: Fixed::from_int(55),
        scale: Fixed::ONE,
        focal_distance: None,
        range: Fixed::from_int(460),
    }
}

pub fn probe() -> i32 {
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
    c.pitch.to_int() * 10_000_000
        + o.pitch.to_int() * 100_000
        + c.center[0].to_int() * 10_000
        + r
        + native
        + focal * 10
        + i32::from(d.focal_distance.is_none())
        + pose.position[2].to_int()
}
