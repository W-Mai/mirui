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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplodeDragMode {
    Orbit,
    Pan,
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
    pub(crate) ortho: bool,
    pub(crate) wireframe: bool,
    pub(crate) hovered_entity: Option<u32>,
    pub(crate) selected_entity: Option<u32>,
    pub(crate) drag_mode: Option<ExplodeDragMode>,
    pub(crate) last_x: f32,
    pub(crate) last_y: f32,
    pub(crate) moved_dist: f32,
    pub(crate) view_rect: Rect,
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
            ortho: false,
            wireframe: false,
            hovered_entity: None,
            selected_entity: None,
            drag_mode: None,
            last_x: 0.0,
            last_y: 0.0,
            moved_dist: 0.0,
            view_rect: Rect::ZERO,
            projected_scratch: Vec::with_capacity(64),
        }
    }
}

impl Explode3DState {
    pub(crate) fn reset_camera(&mut self) {
        self.rot_x = DEFAULT_ROT_X_DEG;
        self.rot_y = DEFAULT_ROT_Y_DEG;
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.spread = DEFAULT_SPREAD;
    }

    pub(crate) fn step_spread(&mut self, delta: i16) {
        self.spread = (self.spread + f32::from(delta)).clamp(0.0, 42.0);
    }

    pub(crate) fn zoom_by(&mut self, factor: f32) {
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
        let fit = ((view_w * 0.62) / lw)
            .min((view_h * 0.56) / lh)
            .clamp(0.45, 2.2);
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

fn draw_quad_outline(paint: &mut PaintCtx<'_>, q: [Point; 4], color: Color, width: Fixed, opa: u8) {
    let transform = paint.transform();
    for i in 0..4 {
        let p1 = q[i];
        let p2 = q[(i + 1) % 4];
        paint.draw(&DrawCommand::Line {
            p1,
            p2,
            transform,
            color,
            width,
            opa,
        });
    }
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

    // 1. Subtle Z-axis corner guide rails connecting Z=0 to top depth plane.
    let top_z = f32::from(max_d) * st.explode3d.spread;
    if top_z > 1.0 {
        let rail_color = theme.resolve(BORDER);
        let lw_f = f32::from(lw);
        let lh_f = f32::from(lh);
        for (cx, cy) in [(0.0, 0.0), (lw_f, 0.0), (lw_f, lh_f), (0.0, lh_f)] {
            if let (Some((p0, _)), Some((p1, _))) = (
                cam.project_point(cx, cy, 0.0),
                cam.project_point(cx, cy, top_z),
            ) {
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
                    opa: if is_dark { 112 } else { 124 },
                });
            }
        }
    }

    // 2. Project Z=0 base plane and all widget layers, then painter-sort back-to-front
    //    with zero per-frame heap allocation (`sort_unstable_by` on reused scratch).
    let base_proj = cam.project_rect(0.0, 0.0, f32::from(lw), f32::from(lh), 0.0);
    let base_cam_z = base_proj.map_or(f32::NEG_INFINITY, |(_, z)| z);
    let safe_insets = st.session.effective_safe_insets();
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

    let paint_layer = |paint: &mut PaintCtx<'_>, layer: &ProjectedLayer, nodes: &[InspectNode]| {
        let node = &nodes[layer.node_idx];
        let base_color =
            DEPTH_PALETTE[(usize::from(node.depth.saturating_sub(1))) % DEPTH_PALETTE.len()];
        let is_selected = selected_id == Some(node.entity_id);
        let is_hovered = hovered_id == Some(node.entity_id);

        if !wireframe || is_selected || is_hovered {
            let fill_opa = if is_selected {
                84
            } else if is_hovered {
                64
            } else if is_dark {
                28
            } else {
                22
            };
            paint.draw(&DrawCommand::Fill {
                area: quad_bounds(layer.quad),
                transform,
                quad: Some(layer.quad),
                color: if is_selected { primary } else { base_color },
                radius: Fixed::ZERO,
                opa: fill_opa,
            });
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
                    165,
                );
            }
        }

        let (edge_color, edge_w, edge_opa) = if is_selected {
            (ink, Fixed::from_f32(1.8), 245)
        } else if is_hovered {
            (sky, Fixed::from_f32(1.6), 240)
        } else {
            (base_color, Fixed::ONE, if wireframe { 215 } else { 155 })
        };
        draw_quad_outline(paint, layer.quad, edge_color, edge_w, edge_opa);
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
        let shadow_q = offset_quad(base_q, Fixed::ZERO, Fixed::from_int(8));
        paint.draw(&DrawCommand::Fill {
            area: quad_bounds(shadow_q),
            transform,
            quad: Some(shadow_q),
            color: Color::rgb(4, 6, 10),
            radius: Fixed::ZERO,
            opa: if is_dark { 110 } else { 36 },
        });
        if (!is_live_mirror || st.session.has_live_framebuffer())
            && let Some(frame) = st.frame.as_ref()
        {
            paint.draw(&DrawCommand::Blit {
                pos: Point {
                    x: base_area.x,
                    y: base_area.y,
                },
                size: Point {
                    x: base_area.w,
                    y: base_area.h,
                },
                transform,
                quad: Some(base_q),
                texture: frame.texture(),
                src_rect: None,
                opa: if wireframe { 96 } else { 235 },
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: base_area,
                transform,
                quad: Some(base_q),
                color: Color::rgb(10, 12, 16),
                radius: Fixed::ZERO,
                opa: 235,
            });
        }
        draw_quad_outline(
            paint,
            base_q,
            if is_live_mirror { ok } else { rule },
            Fixed::from_f32(1.25),
            190,
        );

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
                    draw_quad_outline(paint, offset_quad(sq, ox, oy), ok, Fixed::ONE, 180);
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
