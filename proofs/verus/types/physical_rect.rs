use vstd::prelude::*;

use super::PhysicalRect;

verus! {

pub open(super) spec fn spec_x(r: PhysicalRect) -> u16 {
    r.x
}

pub open(super) spec fn spec_y(r: PhysicalRect) -> u16 {
    r.y
}

pub open(super) spec fn spec_w(r: PhysicalRect) -> u16 {
    r.width
}

pub open(super) spec fn spec_h(r: PhysicalRect) -> u16 {
    r.height
}

pub open spec fn spec_valid(r: PhysicalRect) -> bool {
    (spec_x(r) as int) + (spec_w(r) as int) <= u16::MAX as int
        && (spec_y(r) as int) + (spec_h(r) as int) <= u16::MAX as int
}

pub open spec fn spec_empty(r: PhysicalRect) -> bool {
    spec_w(r) == 0 || spec_h(r) == 0
}

pub open spec fn spec_contains(r: PhysicalRect, px: int, py: int) -> bool {
    !spec_empty(r)
        && (spec_x(r) as int) <= px && px < (spec_x(r) as int) + (spec_w(r) as int)
        && (spec_y(r) as int) <= py && py < (spec_y(r) as int) + (spec_h(r) as int)
}

pub proof fn lemma_intersection_pixel_exact(a: PhysicalRect, b: PhysicalRect, px: int, py: int)
    requires
        spec_valid(a),
        spec_valid(b),
    ensures
        ({
            let left = if spec_x(a) >= spec_x(b) { spec_x(a) as int } else { spec_x(b) as int };
            let top = if spec_y(a) >= spec_y(b) { spec_y(a) as int } else { spec_y(b) as int };
            let ra = (spec_x(a) as int) + (spec_w(a) as int);
            let rb = (spec_x(b) as int) + (spec_w(b) as int);
            let ba = (spec_y(a) as int) + (spec_h(a) as int);
            let bb = (spec_y(b) as int) + (spec_h(b) as int);
            let right = if ra <= rb { ra } else { rb };
            let bottom = if ba <= bb { ba } else { bb };
            let in_inter = left < right && top < bottom && left <= px && px < right && top <= py && py < bottom;
            in_inter == (spec_contains(a, px, py) && spec_contains(b, px, py))
        }),
{
}

} // verus!
