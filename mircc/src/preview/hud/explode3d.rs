//! Native 3D Exploded View (`Explode3DView`) for `mircc preview`, supporting both
//! local Guest widget trees and live `--device` hardware `QueryLayout` hierarchies.
//!
//! Renders the live Z=0 base plane (perspective-warped Guest framebuffer or live
//! hardware surface) and depth-separated widget quads using `mirui`'s projective
//! `SwRendererFactory::projective()`, with zero per-frame heap allocations during
//! camera orbit, pan, zoom, and hover picking.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::Theme;
use mirui::ui::view::PaintCtx;

use super::state::SharedHostState;
use super::style::{BORDER, CANVAS, INFO, INK, OK, PRIMARY, RULE};
use crate::preview::device_sync::InspectNode;

const DEPTH_PALETTE: [Color; 7] = [
    Color::rgb(99, 102, 241), // indigo
    Color::rgb(56, 189, 248), // sky
    Color::rgb(16, 185, 129), // emerald
    Color::rgb(245, 158, 11), // amber
    Color::rgb(236, 72, 153), // pink
    Color::rgb(168, 85, 247), // purple
    Color::rgb(20, 184, 166), // teal
];

pub(crate) const DEFAULT_ROT_X_DEG: f32 = 18.0;
pub(crate) const DEFAULT_ROT_Y_DEG: f32 = 24.0;
pub(crate) const DEFAULT_SPREAD: f32 = 20.0;

const ENTER_DURATION_NS: u64 = 380_000_000;
const EXIT_DURATION_NS: u64 = 280_000_000;
const RESET_DURATION_NS: u64 = 320_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplodeDragMode {
    Orbit,
    Pan,
}

#[derive(Clone, Copy, Debug)]
struct CameraPose {
    rot_x: f32,
    rot_y: f32,
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
    spread: f32,
    layer_alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExplodeAnimKind {
    Enter,
    Exit { enter_xray: bool },
    Reset,
}

#[derive(Clone, Copy, Debug)]
struct ExplodeAnim {
    from: CameraPose,
    to: CameraPose,
    elapsed_ns: u64,
    duration_ns: u64,
    kind: ExplodeAnimKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplodeTick {
    Idle,
    Updated,
    FinishedExit { enter_xray: bool },
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn fit_scale(view_w: f32, view_h: f32, logical_w: u16, logical_h: u16) -> f32 {
    let lw = f32::from(logical_w.max(1));
    let lh = f32::from(logical_h.max(1));
    ((view_w * 0.62) / lw)
        .min((view_h * 0.56) / lh)
        .clamp(0.45, 2.2)
}

#[derive(Clone, Copy, Debug)]
struct ProjectedLayer {
    node_idx: usize,
    quad: [Point; 4],
    cam_z: f32,
    depth: u16,
}

/// Persistent camera & interaction state for the 3D Exploded View.
#[derive(Clone, Debug)]
pub(crate) struct Explode3DState {
    pub(crate) rot_x: f32,
    pub(crate) rot_y: f32,
    pub(crate) zoom: f32,
    pub(crate) pan_x: f32,
    pub(crate) pan_y: f32,
    pub(crate) spread: f32,
    pub(crate) target_spread: f32,
    pub(crate) layer_alpha: f32,
    pub(crate) ortho: bool,
    pub(crate) wireframe: bool,
    pub(crate) hovered_entity: Option<u32>,
    pub(crate) selected_entity: Option<u32>,
    pub(crate) drag_mode: Option<ExplodeDragMode>,
    pub(crate) last_x: f32,
    pub(crate) last_y: f32,
    pub(crate) moved_dist: f32,
    pub(crate) view_rect: Rect,
    pub(crate) last_painted_bounds: Option<Rect>,
    anim: Option<ExplodeAnim>,
    last_clock_ns: Option<u64>,
    // Reused scratch buffer for sorted projected quads (zero alloc during drag).
    projected_scratch: Vec<ProjectedLayer>,
}

impl Default for Explode3DState {
    fn default() -> Self {
        Self {
            rot_x: DEFAULT_ROT_X_DEG,
            rot_y: DEFAULT_ROT_Y_DEG,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            spread: DEFAULT_SPREAD,
            target_spread: DEFAULT_SPREAD,
            layer_alpha: 1.0,
            ortho: false,
            wireframe: false,
            hovered_entity: None,
            selected_entity: None,
            drag_mode: None,
            last_x: 0.0,
            last_y: 0.0,
            moved_dist: 0.0,
            view_rect: Rect::ZERO,
            last_painted_bounds: None,
            anim: None,
            last_clock_ns: None,
            projected_scratch: Vec::with_capacity(64),
        }
    }
}

impl Explode3DState {
    fn current_pose(&self) -> CameraPose {
        CameraPose {
            rot_x: self.rot_x,
            rot_y: self.rot_y,
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            spread: self.spread,
            layer_alpha: self.layer_alpha,
        }
    }

    fn apply_pose(&mut self, pose: CameraPose) {
        self.rot_x = pose.rot_x;
        self.rot_y = pose.rot_y;
        self.zoom = pose.zoom;
        self.pan_x = pose.pan_x;
        self.pan_y = pose.pan_y;
        self.spread = pose.spread;
        self.layer_alpha = pose.layer_alpha;
    }

    fn flat_2d_pose(
        stage_w: f32,
        stage_h: f32,
        logical_w: u16,
        logical_h: u16,
        rect_2d: Rect,
        layer_alpha: f32,
    ) -> CameraPose {
        let lw = f32::from(logical_w.max(1));
        let lh = f32::from(logical_h.max(1));
        let fit = fit_scale(stage_w.max(1.0), stage_h.max(1.0), logical_w, logical_h);
        let (zoom, pan_x, pan_y) = if rect_2d.w > Fixed::ZERO && rect_2d.h > Fixed::ZERO {
            let scale_2d = (rect_2d.w.to_f32() / lw)
                .min(rect_2d.h.to_f32() / lh)
                .max(0.1);
            let cx = rect_2d.x.to_f32() + rect_2d.w.to_f32() * 0.5;
            let cy = rect_2d.y.to_f32() + rect_2d.h.to_f32() * 0.5;
            (
                (scale_2d / fit).clamp(0.2, 6.0),
                cx - stage_w.max(1.0) * 0.5,
                cy - stage_h.max(1.0) * 0.49,
            )
        } else {
            (1.0, 0.0, 0.0)
        };
        CameraPose {
            rot_x: 0.0,
            rot_y: 0.0,
            zoom,
            pan_x,
            pan_y,
            spread: 0.0,
            layer_alpha,
        }
    }

    /// Start a smooth 2D -> 3D entrance transition starting from the exact flat 2D viewport rect.
    pub(crate) fn begin_enter_from_2d(
        &mut self,
        stage_w: f32,
        stage_h: f32,
        logical_w: u16,
        logical_h: u16,
        rect_2d: Rect,
        from_xray: bool,
    ) {
        let start = Self::flat_2d_pose(
            stage_w,
            stage_h,
            logical_w,
            logical_h,
            rect_2d,
            if from_xray { 1.0 } else { 0.0 },
        );
        self.apply_pose(start);
        self.last_clock_ns = None;
        self.anim = Some(ExplodeAnim {
            from: start,
            to: CameraPose {
                rot_x: DEFAULT_ROT_X_DEG,
                rot_y: DEFAULT_ROT_Y_DEG,
                zoom: 1.0,
                pan_x: 0.0,
                pan_y: 0.0,
                spread: self.target_spread,
                layer_alpha: 1.0,
            },
            elapsed_ns: 0,
            duration_ns: ENTER_DURATION_NS,
            kind: ExplodeAnimKind::Enter,
        });
    }

    /// Smoothly reverse an in-progress exit transition back into the exploded 3D pose.
    pub(crate) fn begin_enter_from_current(&mut self) {
        let from = self.current_pose();
        self.last_clock_ns = None;
        self.anim = Some(ExplodeAnim {
            from,
            to: CameraPose {
                rot_x: DEFAULT_ROT_X_DEG,
                rot_y: DEFAULT_ROT_Y_DEG,
                zoom: 1.0,
                pan_x: 0.0,
                pan_y: 0.0,
                spread: self.target_spread,
                layer_alpha: 1.0,
            },
            elapsed_ns: 0,
            duration_ns: RESET_DURATION_NS,
            kind: ExplodeAnimKind::Enter,
        });
    }

    /// Start a smooth 3D -> 2D exit transition collapsing back onto the exact flat 2D viewport rect.
    pub(crate) fn begin_exit_to_2d(
        &mut self,
        stage_w: f32,
        stage_h: f32,
        logical_w: u16,
        logical_h: u16,
        rect_2d: Rect,
        enter_xray: bool,
    ) {
        let from = self.current_pose();
        let to = Self::flat_2d_pose(
            stage_w,
            stage_h,
            logical_w,
            logical_h,
            rect_2d,
            if enter_xray { 1.0 } else { 0.0 },
        );
        self.drag_mode = None;
        self.hovered_entity = None;
        self.last_clock_ns = None;
        self.anim = Some(ExplodeAnim {
            from,
            to,
            elapsed_ns: 0,
            duration_ns: EXIT_DURATION_NS,
            kind: ExplodeAnimKind::Exit { enter_xray },
        });
    }

    /// Smoothly animate the camera back to the default exploded 3D pose.
    pub(crate) fn animate_reset_camera(&mut self) {
        let from = self.current_pose();
        self.target_spread = DEFAULT_SPREAD;
        self.last_clock_ns = None;
        self.anim = Some(ExplodeAnim {
            from,
            to: CameraPose {
                rot_x: DEFAULT_ROT_X_DEG,
                rot_y: DEFAULT_ROT_Y_DEG,
                zoom: 1.0,
                pan_x: 0.0,
                pan_y: 0.0,
                spread: DEFAULT_SPREAD,
                layer_alpha: 1.0,
            },
            elapsed_ns: 0,
            duration_ns: RESET_DURATION_NS,
            kind: ExplodeAnimKind::Reset,
        });
    }

    pub(crate) fn cancel_animation(&mut self) {
        if self.anim.take().is_some() {
            self.layer_alpha = 1.0;
            self.last_clock_ns = None;
        }
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.anim.is_some()
    }

    #[inline]
    pub(crate) fn is_exiting(&self) -> bool {
        matches!(
            self.anim,
            Some(ExplodeAnim {
                kind: ExplodeAnimKind::Exit { .. },
                ..
            })
        )
    }

    #[inline]
    pub(crate) fn is_exiting_to_xray(&self) -> bool {
        matches!(
            self.anim,
            Some(ExplodeAnim {
                kind: ExplodeAnimKind::Exit { enter_xray: true },
                ..
            })
        )
    }

    /// Tight local-space dirty bounds of the projected 3D stack (base plane + drop shadow +
    /// Z rails + all depth layers) clamped to `view_w × view_h`, with zero heap allocations.
    pub(crate) fn compute_local_bounds(
        &self,
        nodes: &[InspectNode],
        view_w: f32,
        view_h: f32,
        logical_w: u16,
        logical_h: u16,
    ) -> Rect {
        let vw = view_w.max(1.0);
        let vh = view_h.max(1.0);
        let max_d = max_depth(nodes);
        let cam = Camera::from_state(self, vw, vh, logical_w, logical_h, max_d);
        let mut acc = BoundsAcc::empty();
        let lw_f = f32::from(logical_w);
        let lh_f = f32::from(logical_h);

        if let Some((base_q, _)) = cam.project_rect(0.0, 0.0, lw_f, lh_f, 0.0) {
            acc.include_quad(&base_q);
            let tilt_alpha = ((self.rot_x.abs() + self.rot_y.abs()) / 18.0).clamp(0.0, 1.0);
            if tilt_alpha > 0.0 {
                let dy = Fixed::from_f32(8.0 * tilt_alpha);
                for p in &base_q {
                    acc.include_point(p.x, p.y + dy);
                }
            }
        }
        let top_z = f32::from(max_d) * self.spread;
        if top_z > 1.0 {
            for (cx, cy) in [(0.0, 0.0), (lw_f, 0.0), (lw_f, lh_f), (0.0, lh_f)] {
                if let Some((p, _)) = cam.project_point(cx, cy, top_z) {
                    acc.include_point(p.x, p.y);
                }
            }
        }
        if self.layer_alpha > 0.01 {
            for node in nodes {
                let z = f32::from(node.depth) * self.spread;
                if let Some((q, _)) = cam.project_rect(
                    f32::from(node.x),
                    f32::from(node.y),
                    f32::from(node.w),
                    f32::from(node.h),
                    z,
                ) {
                    acc.include_quad(&q);
                }
            }
        }
        acc.finish_clamped(vw, vh, 6.0)
    }

    /// Tight local-space bounds of the Z=0 base plane only (used when an animated Guest
    /// updates pixels while the 3D camera itself is stationary).
    pub(crate) fn compute_base_local_bounds(
        &self,
        nodes: &[InspectNode],
        view_w: f32,
        view_h: f32,
        logical_w: u16,
        logical_h: u16,
    ) -> Option<Rect> {
        let vw = view_w.max(1.0);
        let vh = view_h.max(1.0);
        let cam = Camera::from_state(self, vw, vh, logical_w, logical_h, max_depth(nodes));
        let (base_q, _) =
            cam.project_rect(0.0, 0.0, f32::from(logical_w), f32::from(logical_h), 0.0)?;
        let mut acc = BoundsAcc::empty();
        acc.include_quad(&base_q);
        Some(acc.finish_clamped(vw, vh, 4.0))
    }

    /// Advance any active 2D <-> 3D camera transition using the monotonic frame clock.
    pub(crate) fn tick_clock_ns(&mut self, now_ns: u64) -> ExplodeTick {
        let Some(mut anim) = self.anim else {
            self.last_clock_ns = None;
            return ExplodeTick::Idle;
        };
        let dt = match self.last_clock_ns {
            Some(prev) => now_ns.saturating_sub(prev),
            None => {
                self.last_clock_ns = Some(now_ns);
                return ExplodeTick::Idle;
            }
        };
        if dt == 0 {
            return ExplodeTick::Idle;
        }
        self.last_clock_ns = Some(now_ns);
        anim.elapsed_ns = anim.elapsed_ns.saturating_add(dt);
        let raw_t = if anim.duration_ns == 0 {
            1.0
        } else {
            (anim.elapsed_ns as f32 / anim.duration_ns as f32).clamp(0.0, 1.0)
        };
        let t = ease_out_cubic(raw_t);
        self.apply_pose(CameraPose {
            rot_x: lerp_f32(anim.from.rot_x, anim.to.rot_x, t),
            rot_y: lerp_f32(anim.from.rot_y, anim.to.rot_y, t),
            zoom: lerp_f32(anim.from.zoom, anim.to.zoom, t),
            pan_x: lerp_f32(anim.from.pan_x, anim.to.pan_x, t),
            pan_y: lerp_f32(anim.from.pan_y, anim.to.pan_y, t),
            spread: lerp_f32(anim.from.spread, anim.to.spread, t),
            layer_alpha: lerp_f32(anim.from.layer_alpha, anim.to.layer_alpha, t),
        });
        if raw_t >= 1.0 {
            self.anim = None;
            self.last_clock_ns = None;
            match anim.kind {
                ExplodeAnimKind::Exit { enter_xray } => ExplodeTick::FinishedExit { enter_xray },
                ExplodeAnimKind::Enter | ExplodeAnimKind::Reset => ExplodeTick::Updated,
            }
        } else {
            self.anim = Some(anim);
            ExplodeTick::Updated
        }
    }

    pub(crate) fn step_spread(&mut self, delta: i16) {
        self.cancel_animation();
        self.target_spread = (self.target_spread + f32::from(delta)).clamp(0.0, 42.0);
        self.spread = self.target_spread;
    }

    pub(crate) fn zoom_by(&mut self, factor: f32) {
        self.cancel_animation();
        self.zoom = (self.zoom * factor).clamp(0.35, 3.2);
    }

    pub(crate) fn pick_entity_at(
        &self,
        nodes: &[InspectNode],
        logical_w: u16,
        logical_h: u16,
        local_x: f32,
        local_y: f32,
    ) -> Option<u32> {
        let vw = self.view_rect.w.to_f32().max(1.0);
        let vh = self.view_rect.h.to_f32().max(1.0);
        let cam = Camera::from_state(self, vw, vh, logical_w, logical_h, max_depth(nodes));
        let pt = (local_x, local_y);
        let mut best: Option<(f32, u16, u32)> = None;
        for node in nodes {
            let Some((quad, cam_z)) = cam.project_rect(
                f32::from(node.x),
                f32::from(node.y),
                f32::from(node.w),
                f32::from(node.h),
                f32::from(node.depth) * self.spread,
            ) else {
                continue;
            };
            if point_in_quad(pt, quad) {
                let better = match best {
                    None => true,
                    Some((bz, bd, _)) => {
                        cam_z > bz + 0.01 || ((cam_z - bz).abs() <= 0.01 && node.depth >= bd)
                    }
                };
                if better {
                    best = Some((cam_z, node.depth, node.entity_id));
                }
            }
        }
        best.map(|(_, _, id)| id)
    }
}

#[derive(Clone, Copy)]
struct Camera {
    cx: f32,
    cy: f32,
    base_scale: f32,
    half_w: f32,
    half_h: f32,
    z_center: f32,
    sin_x: f32,
    cos_x: f32,
    sin_y: f32,
    cos_y: f32,
    ortho: bool,
    persp_dist: f32,
}

impl Camera {
    fn from_state(
        st: &Explode3DState,
        view_w: f32,
        view_h: f32,
        logical_w: u16,
        logical_h: u16,
        max_d: u16,
    ) -> Self {
        let lw = f32::from(logical_w.max(1));
        let lh = f32::from(logical_h.max(1));
        let fit = fit_scale(view_w, view_h, logical_w, logical_h);
        let rx = st.rot_x.to_radians();
        let ry = st.rot_y.to_radians();
        Self {
            cx: view_w * 0.5 + st.pan_x,
            cy: view_h * 0.49 + st.pan_y,
            base_scale: fit * st.zoom,
            half_w: lw * 0.5,
            half_h: lh * 0.5,
            z_center: f32::from(max_d) * st.spread * 0.5,
            sin_x: rx.sin(),
            cos_x: rx.cos(),
            sin_y: ry.sin(),
            cos_y: ry.cos(),
            ortho: st.ortho,
            persp_dist: 1100.0,
        }
    }

    fn project_point(&self, lx: f32, ly: f32, lz: f32) -> Option<(Point, f32)> {
        let x0 = lx - self.half_w;
        let y0 = ly - self.half_h;
        let z0 = lz - self.z_center;

        // Rotate around Y (yaw), then around X (pitch), matching CSS rotateX * rotateY.
        let x1 = x0 * self.cos_y + z0 * self.sin_y;
        let z1 = -x0 * self.sin_y + z0 * self.cos_y;

        let y2 = y0 * self.cos_x - z1 * self.sin_x;
        let z2 = y0 * self.sin_x + z1 * self.cos_x;

        let persp = if self.ortho {
            1.0
        } else {
            let denom = self.persp_dist - z2 * self.base_scale;
            if denom <= 60.0 {
                return None;
            }
            self.persp_dist / denom
        };
        let sx = self.cx + x1 * self.base_scale * persp;
        let sy = self.cy + y2 * self.base_scale * persp;
        Some((
            Point {
                x: Fixed::from_f32(sx),
                y: Fixed::from_f32(sy),
            },
            z2,
        ))
    }

    fn project_rect(&self, x: f32, y: f32, w: f32, h: f32, z: f32) -> Option<([Point; 4], f32)> {
        let (p0, z0) = self.project_point(x, y, z)?;
        let (p1, z1) = self.project_point(x + w, y, z)?;
        let (p2, z2) = self.project_point(x + w, y + h, z)?;
        let (p3, z3) = self.project_point(x, y + h, z)?;
        Some(([p0, p1, p2, p3], (z0 + z1 + z2 + z3) * 0.25))
    }
}

fn max_depth(nodes: &[InspectNode]) -> u16 {
    nodes.iter().map(|n| n.depth).max().unwrap_or(1).max(1)
}

fn offset_quad(quad: [Point; 4], ox: Fixed, oy: Fixed) -> [Point; 4] {
    [
        Point {
            x: quad[0].x + ox,
            y: quad[0].y + oy,
        },
        Point {
            x: quad[1].x + ox,
            y: quad[1].y + oy,
        },
        Point {
            x: quad[2].x + ox,
            y: quad[2].y + oy,
        },
        Point {
            x: quad[3].x + ox,
            y: quad[3].y + oy,
        },
    ]
}

fn quad_bounds(quad: [Point; 4]) -> Rect {
    Rect::bounding_quad(&quad)
}

pub(crate) fn union_local_rect(a: Rect, b: Rect) -> Rect {
    if a.w <= Fixed::ZERO || a.h <= Fixed::ZERO {
        return b;
    }
    if b.w <= Fixed::ZERO || b.h <= Fixed::ZERO {
        return a;
    }
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect::new(
        x0,
        y0,
        (x1 - x0).max(Fixed::ZERO),
        (y1 - y0).max(Fixed::ZERO),
    )
}

#[derive(Clone, Copy)]
struct BoundsAcc {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    any: bool,
}

impl BoundsAcc {
    const fn empty() -> Self {
        Self {
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
            any: false,
        }
    }

    #[inline]
    fn include_point(&mut self, x: Fixed, y: Fixed) {
        let xf = x.to_f32();
        let yf = y.to_f32();
        if xf < self.min_x {
            self.min_x = xf;
        }
        if yf < self.min_y {
            self.min_y = yf;
        }
        if xf > self.max_x {
            self.max_x = xf;
        }
        if yf > self.max_y {
            self.max_y = yf;
        }
        self.any = true;
    }

    #[inline]
    fn include_quad(&mut self, q: &[Point; 4]) {
        for p in q {
            self.include_point(p.x, p.y);
        }
    }

    fn finish_clamped(self, view_w: f32, view_h: f32, pad: f32) -> Rect {
        if !self.any {
            return Rect::ZERO;
        }
        let x0 = (self.min_x - pad).floor().clamp(0.0, view_w);
        let y0 = (self.min_y - pad).floor().clamp(0.0, view_h);
        let x1 = (self.max_x + pad).ceil().clamp(x0, view_w);
        let y1 = (self.max_y + pad).ceil().clamp(y0, view_h);
        Rect::new(
            Fixed::from_f32(x0),
            Fixed::from_f32(y0),
            Fixed::from_f32(x1 - x0),
            Fixed::from_f32(y1 - y0),
        )
    }
}

fn point_in_quad(pt: (f32, f32), q: [Point; 4]) -> bool {
    let mut pos = 0u8;
    let mut neg = 0u8;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x.to_f32() - a.x.to_f32()) * (pt.1 - a.y.to_f32())
            - (b.y.to_f32() - a.y.to_f32()) * (pt.0 - a.x.to_f32());
        if cross > 0.0 {
            pos += 1;
        } else if cross < 0.0 {
            neg += 1;
        }
    }
    (pos > 0 || neg > 0) && (pos == 0 || neg == 0)
}

fn draw_quad_outline(
    paint: &mut PaintCtx<'_>,
    q: [Point; 4],
    color: Color,
    width: Fixed,
    radius: Fixed,
    opa: u8,
) {
    paint.draw(&DrawCommand::Border {
        area: quad_bounds(q),
        transform: paint.transform(),
        quad: Some(q),
        color,
        width,
        radius,
        opa,
    });
}

/// Interactive 3D Exploded View canvas component mounted over the Studio stage.
#[mirui::component]
#[derive(Clone, Default)]
pub(crate) struct Explode3DView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    #[property]
    pub(crate) rev: u64,
}

#[mirui::view(component = Explode3DView, name = "Explode3DView", priority = 50)]
pub(crate) fn explode_3d_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }

    let mut st = shared.borrow_mut();
    st.explode3d.view_rect = rect;
    let (lw, lh) = st.session.logical_size();
    let max_d = max_depth(st.session.inspect_nodes());
    let cam = Camera::from_state(
        &st.explode3d,
        rect.w.to_f32(),
        rect.h.to_f32(),
        lw,
        lh,
        max_d,
    );
    let ox = rect.x;
    let oy = rect.y;
    let transform = paint.transform();
    let is_dark = theme.resolve(CANVAS).r < 128;
    let layer_alpha = st.explode3d.layer_alpha.clamp(0.0, 1.0);
    let tilt_alpha = ((st.explode3d.rot_x.abs() + st.explode3d.rot_y.abs()) / 18.0).clamp(0.0, 1.0);
    let scale_opa = |base: u8, factor: f32| -> u8 {
        ((f32::from(base) * factor).round().clamp(0.0, 255.0)) as u8
    };

    let mut painted_local_acc = BoundsAcc::empty();
    // 1. Subtle Z-axis corner guide rails connecting Z=0 to top depth plane.
    let top_z = f32::from(max_d) * st.explode3d.spread;
    let rail_opa = scale_opa(if is_dark { 112 } else { 124 }, layer_alpha * tilt_alpha);
    if top_z > 1.0 && rail_opa > 0 {
        let rail_color = theme.resolve(BORDER);
        let lw_f = f32::from(lw);
        let lh_f = f32::from(lh);
        for (cx, cy) in [(0.0, 0.0), (lw_f, 0.0), (lw_f, lh_f), (0.0, lh_f)] {
            if let (Some((p0, _)), Some((p1, _))) = (
                cam.project_point(cx, cy, 0.0),
                cam.project_point(cx, cy, top_z),
            ) {
                painted_local_acc.include_point(p0.x, p0.y);
                painted_local_acc.include_point(p1.x, p1.y);
                paint.draw(&DrawCommand::Line {
                    p1: Point {
                        x: p0.x + ox,
                        y: p0.y + oy,
                    },
                    p2: Point {
                        x: p1.x + ox,
                        y: p1.y + oy,
                    },
                    transform,
                    color: rail_color,
                    width: Fixed::ONE,
                    opa: rail_opa,
                });
            }
        }
    }

    // 2. Project Z=0 base plane and all widget layers, then painter-sort back-to-front
    //    with zero per-frame heap allocation (`sort_unstable_by` on reused scratch).
    let base_proj = cam.project_rect(0.0, 0.0, f32::from(lw), f32::from(lh), 0.0);
    if let Some((base_local, _)) = base_proj {
        painted_local_acc.include_quad(&base_local);
        if tilt_alpha > 0.0 {
            let dy = Fixed::from_f32(8.0 * tilt_alpha);
            for p in &base_local {
                painted_local_acc.include_point(p.x, p.y + dy);
            }
        }
    }
    let base_cam_z = base_proj.map_or(f32::NEG_INFINITY, |(_, z)| z);
    let safe_insets = st.session.effective_safe_insets();
    let phys_screen_radius = st.session.physical().screen_radius;
    let phys_radius = Fixed::from_int(i32::from(phys_screen_radius));
    let base_visual_radius = Fixed::from_f32(
        (f32::from(phys_screen_radius) * cam.base_scale)
            .clamp(0.0, f32::from(lw.min(lh)) * cam.base_scale * 0.5),
    );
    let show_safe_area = st.show_safe_area;
    let is_live_mirror = st.session.is_live_device_mirror();
    let spread = st.explode3d.spread;
    let wireframe = st.explode3d.wireframe;
    let hovered_id = st.explode3d.hovered_entity;
    let selected_id = st.explode3d.selected_entity;
    let primary = theme.resolve(PRIMARY);
    let sky = theme.resolve(INFO);
    let ink = theme.resolve(INK);
    let ok = theme.resolve(OK);
    let rule = theme.resolve(RULE);

    {
        let SharedHostState {
            session, explode3d, ..
        } = &mut *st;
        let nodes = session.inspect_nodes();
        explode3d.projected_scratch.clear();
        for (node_idx, node) in nodes.iter().enumerate() {
            let z = f32::from(node.depth) * spread;
            if let Some((local_q, cam_z)) = cam.project_rect(
                f32::from(node.x),
                f32::from(node.y),
                f32::from(node.w),
                f32::from(node.h),
                z,
            ) {
                if layer_alpha > 0.01 {
                    painted_local_acc.include_quad(&local_q);
                }
                explode3d.projected_scratch.push(ProjectedLayer {
                    node_idx,
                    quad: offset_quad(local_q, ox, oy),
                    cam_z,
                    depth: node.depth,
                });
            }
        }
        explode3d.projected_scratch.sort_unstable_by(|a, b| {
            a.cam_z
                .total_cmp(&b.cam_z)
                .then_with(|| a.depth.cmp(&b.depth))
                .then_with(|| a.node_idx.cmp(&b.node_idx))
        });
    }
    st.explode3d.last_painted_bounds =
        Some(painted_local_acc.finish_clamped(rect.w.to_f32(), rect.h.to_f32(), 6.0));

    let paint_layer = |paint: &mut PaintCtx<'_>, layer: &ProjectedLayer, nodes: &[InspectNode]| {
        if layer_alpha <= 0.01 {
            return;
        }
        let node = &nodes[layer.node_idx];
        let base_color =
            DEPTH_PALETTE[(usize::from(node.depth.saturating_sub(1))) % DEPTH_PALETTE.len()];
        let is_selected = selected_id == Some(node.entity_id);
        let is_hovered = hovered_id == Some(node.entity_id);

        if !wireframe || is_selected || is_hovered {
            let fill_opa = scale_opa(
                if is_selected {
                    84
                } else if is_hovered {
                    64
                } else if is_dark {
                    28
                } else {
                    22
                },
                layer_alpha,
            );
            if fill_opa > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: quad_bounds(layer.quad),
                    transform,
                    quad: Some(layer.quad),
                    color: if is_selected { primary } else { base_color },
                    radius: Fixed::ZERO,
                    opa: fill_opa,
                });
            }
        }

        if (is_selected || is_hovered) && node.pad.iter().any(|&p| p > 0) {
            let iw = f32::from(node.w) - f32::from(node.pad[1]) - f32::from(node.pad[3]);
            let ih = f32::from(node.h) - f32::from(node.pad[0]) - f32::from(node.pad[2]);
            if iw > 1.0
                && ih > 1.0
                && let Some((inner_local, _)) = cam.project_rect(
                    f32::from(node.x) + f32::from(node.pad[3]),
                    f32::from(node.y) + f32::from(node.pad[0]),
                    iw,
                    ih,
                    f32::from(node.depth) * spread,
                )
            {
                draw_quad_outline(
                    paint,
                    offset_quad(inner_local, ox, oy),
                    sky,
                    Fixed::ONE,
                    Fixed::ZERO,
                    scale_opa(165, layer_alpha),
                );
            }
        }

        let (edge_color, edge_w, edge_opa) = if is_selected {
            (ink, Fixed::from_f32(1.8), scale_opa(245, layer_alpha))
        } else if is_hovered {
            (sky, Fixed::from_f32(1.6), scale_opa(240, layer_alpha))
        } else {
            (
                base_color,
                Fixed::ONE,
                scale_opa(if wireframe { 215 } else { 155 }, layer_alpha),
            )
        };
        if edge_opa > 0 {
            draw_quad_outline(paint, layer.quad, edge_color, edge_w, Fixed::ZERO, edge_opa);
        }
    };

    let nodes = st.session.inspect_nodes();
    let split = st
        .explode3d
        .projected_scratch
        .partition_point(|l| l.cam_z <= base_cam_z);
    for layer in &st.explode3d.projected_scratch[..split] {
        paint_layer(paint, layer, nodes);
    }

    // Z=0 Base Plane inserted at its exact camera-depth rank (accurate across full 360° orbit).
    if let Some((base_local, _)) = base_proj {
        let base_q = offset_quad(base_local, ox, oy);
        let base_area = quad_bounds(base_q);
        let logical_w_f = Fixed::from_int(i32::from(lw));
        let logical_h_f = Fixed::from_int(i32::from(lh));
        let shadow_opa = scale_opa(if is_dark { 110 } else { 36 }, tilt_alpha);
        if shadow_opa > 0 {
            let shadow_q = offset_quad(base_q, Fixed::ZERO, Fixed::from_f32(8.0 * tilt_alpha));
            let shadow_area = quad_bounds(shadow_q);
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(shadow_area.x, shadow_area.y, logical_w_f, logical_h_f),
                transform,
                quad: Some(shadow_q),
                color: Color::rgb(4, 6, 10),
                radius: phys_radius,
                opa: shadow_opa,
            });
        }
        let base_opa = if wireframe {
            96
        } else {
            lerp_f32(255.0, 235.0, tilt_alpha).round() as u8
        };
        if (!is_live_mirror || st.session.has_live_framebuffer())
            && let Some(frame) = st.frame.as_ref()
        {
            paint.draw(&DrawCommand::Blit {
                pos: Point {
                    x: base_area.x,
                    y: base_area.y,
                },
                size: Point {
                    x: logical_w_f,
                    y: logical_h_f,
                },
                transform,
                quad: Some(base_q),
                texture: frame.texture(),
                src_rect: None,
                opa: base_opa,
                radius: phys_radius,
                composite: CompositeMode::SourceOver,
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(base_area.x, base_area.y, logical_w_f, logical_h_f),
                transform,
                quad: Some(base_q),
                color: Color::rgb(10, 12, 16),
                radius: phys_radius,
                opa: base_opa,
            });
        }
        let outline_opa = scale_opa(190, tilt_alpha.max(layer_alpha));
        if outline_opa > 0 {
            draw_quad_outline(
                paint,
                base_q,
                if is_live_mirror { ok } else { rule },
                Fixed::from_f32(1.25),
                base_visual_radius,
                outline_opa,
            );
        }

        if show_safe_area {
            let [st_t, st_r, st_b, st_l] = safe_insets;
            if (st_t | st_r | st_b | st_l) > 0 {
                let sw =
                    f32::from(lw).saturating_sub_f32((u32::from(st_l) + u32::from(st_r)) as f32);
                let sh =
                    f32::from(lh).saturating_sub_f32((u32::from(st_t) + u32::from(st_b)) as f32);
                if sw > 1.0
                    && sh > 1.0
                    && let Some((sq, _)) =
                        cam.project_rect(f32::from(st_l), f32::from(st_t), sw, sh, 0.5)
                {
                    draw_quad_outline(
                        paint,
                        offset_quad(sq, ox, oy),
                        ok,
                        Fixed::ONE,
                        Fixed::ZERO,
                        180,
                    );
                }
            }
        }
    }

    for layer in &st.explode3d.projected_scratch[split..] {
        paint_layer(paint, layer, nodes);
    }
}

trait SaturatingSubF32 {
    fn saturating_sub_f32(self, rhs: f32) -> f32;
}

impl SaturatingSubF32 for f32 {
    #[inline]
    fn saturating_sub_f32(self, rhs: f32) -> f32 {
        (self - rhs).max(0.0)
    }
}
