//! Centre line used for both the baked twin rails and the moving wheelbase.
//! The two branches differ only by a reflection. One small immutable table
//! in flash maps wheel travel to a point on the curve, in 1/256 pixel units.

pub(super) const RUN: i32 = 82;
pub(super) const RISE: i32 = 89;
const HANDLE: i32 = 40;
const STEPS: i32 = 32;

#[derive(Clone, Copy)]
pub(super) struct Knot {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) distance: i32,
}

const fn coordinate(t: i32, end: i32, handle: i32) -> i32 {
    let u = STEPS - t;
    let n = 3 * u * u * t * handle + 3 * u * t * t * (end - handle) + t * t * t * end;
    (n * 256 + STEPS * STEPS * STEPS / 2) / (STEPS * STEPS * STEPS)
}

const fn trace() -> [Knot; STEPS as usize + 1] {
    let mut points = [Knot {
        x: 0,
        y: 0,
        distance: 0,
    }; STEPS as usize + 1];
    let mut i = 1;
    while i <= STEPS {
        let prev = points[i as usize - 1];
        let x = coordinate(i, RUN, HANDLE);
        let y = coordinate(i, RISE, 0);
        let dx = x - prev.x;
        let dy = y - prev.y;
        points[i as usize] = Knot {
            x,
            y,
            distance: prev.distance + (dx * dx + dy * dy).isqrt(),
        };
        i += 1;
    }
    points
}

pub(super) const POINTS: [Knot; STEPS as usize + 1] = trace();
pub(super) const LENGTH: i32 = POINTS[STEPS as usize].distance;
