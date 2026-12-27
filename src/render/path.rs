use crate::types::{Fixed, Point, Rect};
use alloc::borrow::Cow;
use alloc::vec::Vec;

pub(crate) mod store;

pub(crate) use store::PathSubscription;
pub use store::{PathId, PathRevision, PathStore, PathStoreError};

#[mirui::native]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathCmd {
    MoveTo(Point),
    LineTo(Point),
    QuadTo {
        ctrl: Point,
        end: Point,
    },
    CubicTo {
        ctrl1: Point,
        ctrl2: Point,
        end: Point,
    },
    Close,
}

#[mirui::native(opaque)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Path {
    pub(crate) cmds: Cow<'static, [PathCmd]>,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathCapacityError {
    Overflow,
    Allocation,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathCommandError {
    pub index: usize,
    pub len: usize,
}

impl Path {
    /// The path of the commands `cmds`, borrowed for the life of the
    /// program; `path!` builds one from its literal.
    pub const fn from_static(cmds: &'static [PathCmd]) -> Self {
        Self {
            cmds: Cow::Borrowed(cmds),
        }
    }
}

/// `Path::from_static` for typed code, described by hand: a path of a
/// constant is kept with the constant, as a native constant path costs
/// nothing to build, so building it each frame allocates nothing.
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_Path(());

impl __native_impl_Path {
    fn from_static<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        crate::api::__check_slots!(A, args => 2, out => 1);
        let cmds = A::static_slice::<PathCmd>(cx, args, 0)?;
        let key = (cmds.as_ptr() as usize, cmds.len());
        out[0] = A::put_kept_handle(cx, key, || Path::from_static(cmds))?;
        Ok(())
    }
}

impl crate::api::NativeFragment for __native_impl_Path {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <Path as crate::api::ApiType>::TY,
        trait_name: None,
        consts: &[],
        fns: &[crate::api::FnDesc {
            name: "from_static",
            receiver: crate::api::Receiver::None,
            params: &[crate::api::ParamDesc {
                name: "cmds",
                ty: <&'static [PathCmd] as crate::api::ApiType>::TY,
            }],
            ret: <Path as crate::api::ApiType>::TY,
            caps: crate::api::Caps::PURE,
            is_const: true,
            erased: &[],
        }],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A> for __native_impl_Path {
    const THUNKS: &'static [crate::api::Thunk<A>] =
        &[Self::from_static::<A> as crate::api::Thunk<A>];
}

#[mirui::native(name = "Path_methods")]
impl Path {
    pub fn new() -> Self {
        Self {
            cmds: Cow::Owned(Vec::new()),
        }
    }

    pub fn from_owned(cmds: Vec<PathCmd>) -> Self {
        Self {
            cmds: Cow::Owned(cmds),
        }
    }

    pub fn try_with_capacity(capacity: usize) -> Result<Self, PathCapacityError> {
        let mut cmds = Vec::new();
        cmds.try_reserve_exact(capacity)
            .map_err(|_| PathCapacityError::Allocation)?;
        Ok(Self {
            cmds: Cow::Owned(cmds),
        })
    }

    pub fn commands(&self) -> &[PathCmd] {
        &self.cmds
    }

    pub fn is_borrowed(&self) -> bool {
        matches!(self.cmds, Cow::Borrowed(_))
    }

    pub fn command_capacity(&self) -> usize {
        match &self.cmds {
            Cow::Borrowed(cmds) => cmds.len(),
            Cow::Owned(cmds) => cmds.capacity(),
        }
    }

    pub fn try_reserve_commands(&mut self, additional: usize) -> Result<(), PathCapacityError> {
        match &mut self.cmds {
            Cow::Owned(cmds) => cmds
                .try_reserve_exact(additional)
                .map_err(|_| PathCapacityError::Allocation),
            Cow::Borrowed(cmds) => {
                let capacity = cmds
                    .len()
                    .checked_add(additional)
                    .ok_or(PathCapacityError::Overflow)?;
                let mut owned = Vec::new();
                owned
                    .try_reserve_exact(capacity)
                    .map_err(|_| PathCapacityError::Allocation)?;
                owned.extend_from_slice(cmds);
                self.cmds = Cow::Owned(owned);
                Ok(())
            }
        }
    }

    #[native(skip)]
    pub fn clear(&mut self) -> &mut Self {
        match &mut self.cmds {
            Cow::Owned(cmds) => cmds.clear(),
            Cow::Borrowed(_) => self.cmds = Cow::Owned(Vec::new()),
        }
        self
    }

    #[native(skip)]
    pub fn set_command(
        &mut self,
        index: usize,
        command: PathCmd,
    ) -> Result<&mut Self, PathCommandError> {
        let len = self.cmds.len();
        let Some(target) = self.cmds.to_mut().get_mut(index) else {
            return Err(PathCommandError { index, len });
        };
        *target = command;
        Ok(self)
    }

    #[native(skip)]
    pub fn move_to(&mut self, p: Point) -> &mut Self {
        self.cmds.to_mut().push(PathCmd::MoveTo(p));
        self
    }

    #[native(skip)]
    pub fn line_to(&mut self, p: Point) -> &mut Self {
        self.cmds.to_mut().push(PathCmd::LineTo(p));
        self
    }

    #[native(skip)]
    pub fn quad_to(&mut self, ctrl: Point, end: Point) -> &mut Self {
        self.cmds.to_mut().push(PathCmd::QuadTo { ctrl, end });
        self
    }

    #[native(skip)]
    pub fn cubic_to(&mut self, ctrl1: Point, ctrl2: Point, end: Point) -> &mut Self {
        self.cmds
            .to_mut()
            .push(PathCmd::CubicTo { ctrl1, ctrl2, end });
        self
    }

    #[native(skip)]
    pub fn close(&mut self) -> &mut Self {
        self.cmds.to_mut().push(PathCmd::Close);
        self
    }

    pub fn rect(x: Fixed, y: Fixed, w: Fixed, h: Fixed) -> Self {
        let mut p = Self::new();
        let tl = Point { x, y };
        let tr = Point { x: x + w, y };
        let br = Point { x: x + w, y: y + h };
        let bl = Point { x, y: y + h };
        p.move_to(tl).line_to(tr).line_to(br).line_to(bl).close();
        p
    }

    /// Polygonal outline of an arbitrary quad `q[0..4]` with its four
    /// corners rounded by radius `r`. Corners use the same cubic-bezier
    /// approximation of a 90° arc as `rounded_rect` (k = 4/3 · tan(22.5°)).
    ///
    /// Vertices may be either winding; the produced path matches the
    /// input order and the corners face "inward" geometrically (each
    /// arc sits inside the polygon).
    ///
    /// If `r == 0` or an edge is shorter than `2r`, the path degrades
    /// gracefully: the radius is clamped to half the shortest edge, so
    /// adjacent arcs meet at the edge midpoint rather than overlapping.
    pub fn rounded_quad(q: &[Point; 4], r: Fixed) -> Self {
        Self::from_owned(rounded_quad_commands(q, r).commands().to_vec())
    }

    pub fn rounded_rect(x: Fixed, y: Fixed, w: Fixed, h: Fixed, r: Fixed) -> Self {
        Self::from_owned(rounded_rect_commands(x, y, w, h, r).commands().to_vec())
    }

    /// Conservative bounding box (includes Bezier control points, not the
    /// true curve extrema). Returns None for empty paths.
    pub fn bbox(&self) -> Option<Rect> {
        bbox_of_cmds(&self.cmds)
    }
}

pub(crate) struct PrimitivePath {
    commands: [PathCmd; 10],
    len: usize,
}

impl PrimitivePath {
    pub fn commands(&self) -> &[PathCmd] {
        &self.commands[..self.len]
    }
}

fn polygon_commands(q: &[Point; 4]) -> PrimitivePath {
    PrimitivePath {
        commands: [
            PathCmd::MoveTo(q[0]),
            PathCmd::LineTo(q[1]),
            PathCmd::LineTo(q[2]),
            PathCmd::LineTo(q[3]),
            PathCmd::Close,
            PathCmd::Close,
            PathCmd::Close,
            PathCmd::Close,
            PathCmd::Close,
            PathCmd::Close,
        ],
        len: 5,
    }
}

pub(crate) fn rounded_quad_commands(q: &[Point; 4], r: Fixed) -> PrimitivePath {
    // Clamp radius to half the shortest edge so rounded corners
    // from adjacent edges never overlap.
    let mut min_edge = Fixed::MAX;
    let edges: [(Point, Point); 4] = [(q[0], q[1]), (q[1], q[2]), (q[2], q[3]), (q[3], q[0])];
    let mut edge_lens = [Fixed::ZERO; 4];
    let mut edge_dirs = [Point::ZERO; 4];
    for i in 0..4 {
        let (a, b) = edges[i];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = (dx * dx + dy * dy).sqrt();
        edge_lens[i] = len;
        if len > Fixed::ZERO {
            edge_dirs[i] = Point {
                x: dx / len,
                y: dy / len,
            };
        }
        if len < min_edge {
            min_edge = len;
        }
    }
    let r = r.min(min_edge / 2).max(Fixed::ZERO);

    if r == Fixed::ZERO {
        return polygon_commands(q);
    }

    // k: bezier control offset for a 90° arc (~0.03% radius error).
    let k = r * Fixed::from_f32(0.552_284_8);

    // Per-edge start/end points, offset r from the corners.
    let mut seg_start = [Point::ZERO; 4];
    let mut seg_end = [Point::ZERO; 4];
    for i in 0..4 {
        let (a, b) = edges[i];
        let ue = edge_dirs[i];
        seg_start[i] = Point {
            x: a.x + ue.x * r,
            y: a.y + ue.y * r,
        };
        seg_end[i] = Point {
            x: b.x - ue.x * r,
            y: b.y - ue.y * r,
        };
    }

    PrimitivePath {
        commands: core::array::from_fn(|index| match index {
            0 => PathCmd::MoveTo(seg_start[0]),
            9 => PathCmd::Close,
            index if index % 2 == 1 => PathCmd::LineTo(seg_end[(index - 1) / 2]),
            index => {
                let i = (index - 2) / 2;
                let j = (i + 1) & 3;
                PathCmd::CubicTo {
                    ctrl1: Point {
                        x: seg_end[i].x + edge_dirs[i].x * k,
                        y: seg_end[i].y + edge_dirs[i].y * k,
                    },
                    ctrl2: Point {
                        x: seg_start[j].x - edge_dirs[j].x * k,
                        y: seg_start[j].y - edge_dirs[j].y * k,
                    },
                    end: seg_start[j],
                }
            }
        }),
        len: 10,
    }
}

pub(crate) fn rounded_rect_commands(
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
    r: Fixed,
) -> PrimitivePath {
    if r == Fixed::ZERO {
        return polygon_commands(&[
            Point { x, y },
            Point { x: x + w, y },
            Point { x: x + w, y: y + h },
            Point { x, y: y + h },
        ]);
    }
    let r = r.min(w / 2).min(h / 2);
    const BEZIER_KAPPA: Fixed = Fixed::from_f32(0.552_284_8);
    let k = r * BEZIER_KAPPA;
    let x1 = x + r;
    let x2 = x + w - r;
    let y1 = y + r;
    let y2 = y + h - r;
    PrimitivePath {
        commands: [
            PathCmd::MoveTo(Point { x: x1, y }),
            PathCmd::LineTo(Point { x: x2, y }),
            PathCmd::CubicTo {
                ctrl1: Point { x: x2 + k, y },
                ctrl2: Point {
                    x: x + w,
                    y: y1 - k,
                },
                end: Point { x: x + w, y: y1 },
            },
            PathCmd::LineTo(Point { x: x + w, y: y2 }),
            PathCmd::CubicTo {
                ctrl1: Point {
                    x: x + w,
                    y: y2 + k,
                },
                ctrl2: Point {
                    x: x2 + k,
                    y: y + h,
                },
                end: Point { x: x2, y: y + h },
            },
            PathCmd::LineTo(Point { x: x1, y: y + h }),
            PathCmd::CubicTo {
                ctrl1: Point {
                    x: x1 - k,
                    y: y + h,
                },
                ctrl2: Point { x, y: y2 + k },
                end: Point { x, y: y2 },
            },
            PathCmd::LineTo(Point { x, y: y1 }),
            PathCmd::CubicTo {
                ctrl1: Point { x, y: y1 - k },
                ctrl2: Point { x: x1 - k, y },
                end: Point { x: x1, y },
            },
            PathCmd::Close,
        ],
        len: 10,
    }
}

/// Stack-allocated even-odd border ring (outer contour + optional inner hole), max 20 commands.
pub(crate) struct BorderRingPath {
    commands: [PathCmd; 20],
    len: usize,
}

impl BorderRingPath {
    #[inline]
    pub(crate) fn commands(&self) -> &[PathCmd] {
        &self.commands[..self.len]
    }
}

/// Build an exact strictly-inward rounded-rect border ring (`[0, width]` inside `area`)
/// for `FillRule::EvenOdd` rendering without heap allocation.
///
/// Returns `None` when `width <= 0` or `area` is empty. When `width * 2 >= min(w, h)`,
/// emits only the outer rounded rectangle (solid fill).
pub(crate) fn inward_border_ring_commands(
    area: Rect,
    width: Fixed,
    radius: Fixed,
) -> Option<BorderRingPath> {
    if width <= Fixed::ZERO || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
        return None;
    }
    let r_out = radius.max(Fixed::ZERO).min(area.w / 2).min(area.h / 2);
    let outer = rounded_rect_commands(area.x, area.y, area.w, area.h, r_out);
    let mut commands = [const { PathCmd::Close }; 20];
    let outer_cmds = outer.commands();
    commands[..outer_cmds.len()].clone_from_slice(outer_cmds);
    let mut len = outer_cmds.len();

    let w2 = width * Fixed::from_int(2);
    if w2 < area.w && w2 < area.h {
        let inner_r = (r_out - width).max(Fixed::ZERO);
        let inner = rounded_rect_commands(
            area.x + width,
            area.y + width,
            area.w - w2,
            area.h - w2,
            inner_r,
        );
        let inner_cmds = inner.commands();
        commands[len..len + inner_cmds.len()].clone_from_slice(inner_cmds);
        len += inner_cmds.len();
    }
    Some(BorderRingPath { commands, len })
}

#[cfg_attr(
    not(any(
        feature = "sdl-gpu",
        all(feature = "web-canvas", target_arch = "wasm32"),
        test
    )),
    allow(dead_code)
)]
#[inline]
fn quad_signed_area2(q: &[Point; 4]) -> i128 {
    let mut sum = 0i128;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) & 3];
        sum += i128::from(a.x.to_bits()) * i128::from(b.y.to_bits())
            - i128::from(b.x.to_bits()) * i128::from(a.y.to_bits());
    }
    sum
}

/// Build an exact strictly-inward quad border ring for `FillRule::EvenOdd` rendering
/// without heap allocation.
#[cfg_attr(
    not(any(
        feature = "sdl-gpu",
        all(feature = "web-canvas", target_arch = "wasm32"),
        test
    )),
    allow(dead_code)
)]
pub(crate) fn inward_quad_border_ring_commands(
    q: &[Point; 4],
    width: Fixed,
    radius: Fixed,
) -> Option<BorderRingPath> {
    if width <= Fixed::ZERO {
        return None;
    }
    let outer_area2 = quad_signed_area2(q);
    if outer_area2 == 0 {
        return None;
    }
    let r_out = radius.max(Fixed::ZERO);
    let outer = rounded_quad_commands(q, r_out);
    let mut commands = [const { PathCmd::Close }; 20];
    let outer_cmds = outer.commands();
    commands[..outer_cmds.len()].clone_from_slice(outer_cmds);
    let mut len = outer_cmds.len();

    let w2 = width * Fixed::from_int(2);
    let mut inner = [Point::ZERO; 4];
    let mut has_inner = true;
    for i in 0..4 {
        let v = q[i];
        let next = q[(i + 1) & 3];
        let prev = q[(i + 3) & 3];
        let dx_a = next.x - v.x;
        let dy_a = next.y - v.y;
        let dx_b = prev.x - v.x;
        let dy_b = prev.y - v.y;
        let len_a = (dx_a * dx_a + dy_a * dy_a).sqrt();
        let len_b = (dx_b * dx_b + dy_b * dy_b).sqrt();
        if len_a <= w2 || len_b <= w2 {
            has_inner = false;
            break;
        }
        let ua_x = dx_a / len_a;
        let ua_y = dy_a / len_a;
        let ub_x = dx_b / len_b;
        let ub_y = dy_b / len_b;
        let sin_theta = (ua_x * ub_y - ua_y * ub_x).abs();
        if sin_theta <= Fixed::from_bits(1) {
            has_inner = false;
            break;
        }
        let step = width / sin_theta;
        inner[i] = Point {
            x: v.x + (ua_x + ub_x) * step,
            y: v.y + (ua_y + ub_y) * step,
        };
    }

    if has_inner {
        let inner_area2 = quad_signed_area2(&inner);
        if inner_area2 != 0 && (inner_area2 > 0) == (outer_area2 > 0) {
            let inner_r = (r_out - width).max(Fixed::ZERO);
            let inner_path = rounded_quad_commands(&inner, inner_r);
            let inner_cmds = inner_path.commands();
            commands[len..len + inner_cmds.len()].clone_from_slice(inner_cmds);
            len += inner_cmds.len();
        }
    }

    Some(BorderRingPath { commands, len })
}

pub fn bbox_of_cmds(cmds: &[PathCmd]) -> Option<Rect> {
    bbox_of_cmds_transformed(cmds, None)
}

pub fn bbox_of_cmds_transformed(
    cmds: &[PathCmd],
    transform: Option<&crate::types::Transform>,
) -> Option<Rect> {
    let mut xmin = Fixed::MAX;
    let mut ymin = Fixed::MAX;
    let mut xmax = Fixed::MIN;
    let mut ymax = Fixed::MIN;
    let mut seen = false;

    let mut visit = |p: Point| {
        let p = match transform {
            Some(tf) => tf.apply_point(p),
            None => p,
        };
        seen = true;
        if p.x < xmin {
            xmin = p.x;
        }
        if p.x > xmax {
            xmax = p.x;
        }
        if p.y < ymin {
            ymin = p.y;
        }
        if p.y > ymax {
            ymax = p.y;
        }
    };

    for cmd in cmds {
        match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => visit(*p),
            PathCmd::QuadTo { ctrl, end } => {
                visit(*ctrl);
                visit(*end);
            }
            PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                visit(*ctrl1);
                visit(*ctrl2);
                visit(*end);
            }
            PathCmd::Close => {}
        }
    }

    if !seen {
        return None;
    }
    Some(Rect {
        x: xmin,
        y: ymin,
        w: xmax - xmin,
        h: ymax - ymin,
    })
}

impl Path {
    /// Construct a stroked arc path on the circle (center, radius) sweeping
    /// from start_angle to end_angle. Angles are in degrees, CCW from +X axis.
    /// Emits one cubic Bezier per ≤90° segment using k = 4/3 · tan(θ/4).
    pub fn arc(center: Point, radius: Fixed, start_angle: Fixed, end_angle: Fixed) -> Self {
        let mut p = Self::new();
        p.set_arc(center, radius, start_angle, end_angle);
        p
    }

    pub(crate) fn set_arc(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
    ) {
        self.clear();
        if radius <= Fixed::ZERO {
            return;
        }

        let sweep = end_angle - start_angle;
        if sweep == Fixed::ZERO {
            return;
        }

        let on_circle = |angle_deg: Fixed| -> Point {
            Point {
                x: center.x + Fixed::cos_deg(angle_deg) * radius,
                y: center.y + Fixed::sin_deg(angle_deg) * radius,
            }
        };

        self.move_to(on_circle(start_angle));

        let ninety = Fixed::from_int(90);
        let dir = if sweep > Fixed::ZERO {
            Fixed::ONE
        } else {
            -Fixed::ONE
        };
        let remaining_init = sweep.abs();
        let mut a = start_angle;
        let mut remaining = remaining_init;

        while remaining > Fixed::ZERO {
            let step = remaining.min(ninety) * dir;
            let a_next = a + step;

            // k = 4/3 · tan(step_rad / 4). For arbitrary step θ, tan(θ/4) is
            // approximated by sin(θ/4)/cos(θ/4) — both via Fixed::*_deg.
            let quarter = step / 4;
            let k = Fixed::sin_deg(quarter) / Fixed::cos_deg(quarter) * Fixed::from_int(4) / 3;

            let t0 = tangent_on_circle(a);
            let t1 = tangent_on_circle(a_next);

            let p0 = on_circle(a);
            let p3 = on_circle(a_next);
            let p1 = Point {
                x: p0.x + t0.x * k * radius,
                y: p0.y + t0.y * k * radius,
            };
            let p2 = Point {
                x: p3.x - t1.x * k * radius,
                y: p3.y - t1.y * k * radius,
            };

            self.cubic_to(p1, p2, p3);

            a = a_next;
            remaining -= ninety;
        }
    }
}

/// Unit tangent vector to the circle at angle (degrees), CCW direction.
fn tangent_on_circle(angle_deg: Fixed) -> Point {
    Point {
        x: -Fixed::sin_deg(angle_deg),
        y: Fixed::cos_deg(angle_deg),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/render/path.rs"]
mod tests;
