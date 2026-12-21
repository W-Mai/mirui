use crate::types::{Color, Fixed, Fixed64, Point, Rect};

use crate::render::command::CompositeMode;
use crate::render::texture::{TexturePixels, TexturePixelsMut};

#[cfg(feature = "perf")]
use super::perf::quad_perf;

pub fn quad_bbox(q: &[Point; 4]) -> Rect {
    Rect::bounding_quad(q)
}

#[allow(clippy::too_many_arguments)]
pub fn blit_quad(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    src_rect: Rect,
    q: &[Point; 4],
    phys_clip: Rect,
    local_size: Point,
    radius: Fixed,
    opa: u8,
    composite: CompositeMode,
    clip_mask: Option<&[u8]>,
) {
    if opa == 0 || local_size.x <= Fixed::ZERO || local_size.y <= Fixed::ZERO {
        return;
    }
    use super::quad_aa::{
        EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row, shoelace_signed_area2,
    };
    use crate::types::Transform3D;
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let radius = radius
        .max(Fixed::ZERO)
        .min(local_size.x / 2)
        .min(local_size.y / 2);
    let (raw_sx0, raw_sy0, raw_sx1, raw_sy1) = src_rect.pixel_bounds();
    let sx0 = raw_sx0.max(0);
    let sy0 = raw_sy0.max(0);
    let sx1 = raw_sx1.min(src.width() as i32);
    let sy1 = raw_sy1.min(src.height() as i32);
    let sw = sx1 - sx0;
    let sh = sy1 - sy0;
    if sw <= 0 || sh <= 0 {
        return;
    }
    let unit_src = Rect::new(0, 0, sw, sh);
    let Some(forward) = Transform3D::from_quad(unit_src, q) else {
        return;
    };
    let Some(inverse) = forward.inverse() else {
        return;
    };
    let bbox = quad_bbox(q);
    let fractional_axis_rect = (!bbox.is_aligned()
        && ((q[0].y == q[1].y && q[1].x == q[2].x && q[2].y == q[3].y && q[3].x == q[0].x)
            || (q[0].x == q[1].x && q[1].y == q[2].y && q[2].x == q[3].x && q[3].y == q[0].y)))
        .then_some(bbox);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(0, 0, dst.width(), dst.height());
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();
    let local_scale_x = Fixed64::from_fixed(local_size.x) / Fixed64::from_int(i64::from(sw));
    let local_scale_y = Fixed64::from_fixed(local_size.y) / Fixed64::from_int(i64::from(sh));
    let half = Fixed64::from_ratio(1, 2);
    for py in px_y0..px_y1 {
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let span = fractional_axis_rect
            .map(|rect| (rect.x, rect.x + rect.w))
            .or_else(|| quad_row_span(q, py_f));
        let Some((x_l, x_r)) = span else {
            continue;
        };
        let x_l_px = x_l.to_int().max(px_x0);
        let x_r_px = x_r.ceil().to_int().min(px_x1);
        if x_r_px <= x_l_px {
            continue;
        }
        let x0_f = Fixed64::from_fixed(Fixed::from_int(x_l_px)) + half;
        let y0_f = Fixed64::from_fixed(py_f);
        let mut big_x = inverse.m00 * x0_f + inverse.m01 * y0_f + inverse.m02;
        let mut big_y = inverse.m10 * x0_f + inverse.m11 * y0_f + inverse.m12;
        let mut w = inverse.m20 * x0_f + inverse.m21 * y0_f + inverse.m22;
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::BLIT_PIXELS_SCANNED += (x_r_px - x_l_px) as u64;
        }
        let mut cx = Fixed::from_int(x_l_px) + Fixed::HALF;
        let one = Fixed::ONE;
        let mut row = EdgeRowState::new(&edges, cx, py_f);
        for px in x_l_px..x_r_px {
            let edge_cx = cx;
            cx += one;
            if w.is_positive() {
                let edge_cov = if let Some(rect) = fractional_axis_rect {
                    super::rect_fill::rect_pixel_coverage(rect, px, py)
                } else {
                    quad_pixel_coverage_row(&edges, None, edge_cx, py_f, &row)
                };
                if edge_cov != Fixed::ZERO {
                    let inv_w = Fixed64::ONE / w;
                    let source_x = big_x * inv_w;
                    let source_y = big_y * inv_w;
                    let mut sx = source_x.to_fixed().to_int();
                    let mut sy = source_y.to_fixed().to_int();
                    if fractional_axis_rect.is_some() {
                        sx = sx.clamp(0, sw - 1);
                        sy = sy.clamp(0, sh - 1);
                    }
                    if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                        let corner_cov = if radius > Fixed::ZERO {
                            super::rect_fill::rounded_rect_coverage(
                                (source_x * local_scale_x).to_fixed() - Fixed::HALF,
                                (source_y * local_scale_y).to_fixed() - Fixed::HALF,
                                local_size.x,
                                local_size.y,
                                radius,
                            )
                        } else {
                            Fixed::ONE
                        };
                        let coverage = edge_cov * corner_cov;
                        if coverage != Fixed::ZERO {
                            let c = src.get_pixel(sx0 + sx, sy0 + sy);
                            if c.a != 0 {
                                #[cfg(feature = "perf")]
                                unsafe {
                                    quad_perf::BLIT_PIXELS_DRAWN += 1;
                                }
                                let alpha = if opa == 255 {
                                    c.a
                                } else {
                                    ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                                };
                                let src_alpha = if coverage == Fixed::ONE {
                                    alpha
                                } else {
                                    (Fixed::from_int(i32::from(alpha)) * coverage).to_int() as u8
                                };
                                let src_alpha =
                                    masked_opacity(src_alpha, clip_mask, dst.width(), px, py);
                                if src_alpha > 0 {
                                    dst.composite_pixel_int(px, py, &c, src_alpha, composite);
                                }
                            }
                        }
                    }
                }
            }
            row.step(&edges);
            big_x += inverse.m00;
            big_y += inverse.m10;
            w += inverse.m20;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn fill_rect_quad(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    radius: Fixed,
    local_w: Fixed,
    local_h: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    let effective_opa = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
    if effective_opa == 0 {
        return;
    }
    let bbox = quad_bbox(q);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(0, 0, dst.width(), dst.height());
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();

    if radius == Fixed::ZERO {
        fill_rect_quad_no_corner(
            dst,
            px_x0,
            px_y0,
            px_x1,
            px_y1,
            q,
            color,
            effective_opa,
            clip_mask,
        );
        return;
    }

    use super::quad_aa::{
        EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row, shoelace_signed_area2,
    };
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let corners = prepare_corners(q, radius, local_w, local_h);
    let one = Fixed::ONE;
    for py in px_y0..px_y1 {
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_l, x_r)) = quad_row_span(q, py_f) else {
            continue;
        };
        let x_l_px = x_l.to_int().max(px_x0);
        let x_r_px = x_r.ceil().to_int().min(px_x1);
        if x_r_px <= x_l_px {
            continue;
        }
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::FILL_PIXELS_SCANNED += (x_r_px - x_l_px) as u64;
        }
        let mut cx = Fixed::from_int(x_l_px) + Fixed::HALF;
        let mut row = EdgeRowState::new(&edges, cx, py_f);
        for px in x_l_px..x_r_px {
            let cov = quad_pixel_coverage_row(&edges, Some(&corners), cx, py_f, &row);
            row.step(&edges);
            cx += one;
            if cov == Fixed::ZERO {
                continue;
            }
            let base_opa = if cov == Fixed::ONE {
                effective_opa
            } else {
                let c = (cov * Fixed::from_int(effective_opa as i32)).to_int() as u8;
                if c == 0 {
                    continue;
                }
                c
            };
            let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), px, py);
            if final_opa == 0 {
                continue;
            }
            #[cfg(feature = "perf")]
            unsafe {
                quad_perf::FILL_PIXELS_DRAWN += 1;
            }
            if final_opa == 255 {
                dst.set_pixel(px, py, color);
            } else {
                dst.blend_pixel_int(px, py, color, final_opa);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_rect_quad(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    width: Fixed,
    radius: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    let effective_opa = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
    if width <= Fixed::ZERO || effective_opa == 0 {
        return;
    }
    let bbox = quad_bbox(q);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(0, 0, dst.width(), dst.height());
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();

    use super::quad_aa::{
        EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row, shoelace_signed_area2,
    };
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw_outer = area2 > 0;
    let outer_edges = prepare_quad_edges(q, cw_outer);
    let inner_radius = (radius - width).max(Fixed::ZERO);
    let shapes = build_corner_shapes(q);
    let mut inner = [Point::ZERO; 4];
    let outer_corners: [super::quad_aa::PreparedCorner; 4] = core::array::from_fn(|i| {
        let clamped_r = radius
            .max(Fixed::ZERO)
            .min(shapes[i].len_a / 2)
            .min(shapes[i].len_b / 2);
        super::quad_aa::PreparedCorner {
            center: shapes[i].inset_center(clamped_r),
            ua: shapes[i].ua,
            ub: shapes[i].ub,
            radius: clamped_r,
        }
    });
    let inner_corners: [super::quad_aa::PreparedCorner; 4] = core::array::from_fn(|i| {
        inner[i] = shapes[i].inset_center(width);
        let max_inner_r = ((shapes[i].len_a - width * 2).max(Fixed::ZERO) / 2)
            .min((shapes[i].len_b - width * 2).max(Fixed::ZERO) / 2);
        let clamped_inner_r = inner_radius.min(max_inner_r);
        super::quad_aa::PreparedCorner {
            center: shapes[i].inset_center(width + clamped_inner_r),
            ua: shapes[i].ua,
            ub: shapes[i].ub,
            radius: clamped_inner_r,
        }
    });
    let degenerate_inner = inner_quad_is_degenerate(&inner);
    let inner_edges = if degenerate_inner {
        None
    } else {
        Some(prepare_quad_edges(&inner, cw_outer))
    };

    for py in px_y0..px_y1 {
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_lo, x_ro)) = quad_row_span(q, py_f) else {
            continue;
        };
        let xlo_px = x_lo.to_int().max(px_x0);
        let xro_px = x_ro.ceil().to_int().min(px_x1);
        if xro_px <= xlo_px {
            continue;
        }
        let mut cx = Fixed::from_int(xlo_px) + Fixed::HALF;
        let one = Fixed::ONE;
        let mut outer_row = EdgeRowState::new(&outer_edges, cx, py_f);
        let mut inner_row = inner_edges
            .as_ref()
            .map(|ie| EdgeRowState::new(ie, cx, py_f));
        for px in xlo_px..xro_px {
            let edge_cx = cx;
            cx += one;
            let outer_cov = quad_pixel_coverage_row(
                &outer_edges,
                Some(&outer_corners),
                edge_cx,
                py_f,
                &outer_row,
            );
            outer_row.step(&outer_edges);
            if outer_cov == Fixed::ZERO {
                if let (Some(ie), Some(ir)) = (inner_edges.as_ref(), inner_row.as_mut()) {
                    ir.step(ie);
                }
                continue;
            }
            let inner_cov = if let (Some(ie), Some(ir)) = (inner_edges.as_ref(), inner_row.as_mut())
            {
                let cov = quad_pixel_coverage_row(ie, Some(&inner_corners), edge_cx, py_f, ir);
                ir.step(ie);
                cov
            } else {
                Fixed::ZERO
            };
            let stroke_cov = (outer_cov - inner_cov).max(Fixed::ZERO);
            if stroke_cov == Fixed::ZERO {
                continue;
            }
            let base_opa = if stroke_cov == Fixed::ONE {
                effective_opa
            } else {
                let c = (stroke_cov * Fixed::from_int(effective_opa as i32)).to_int() as u8;
                if c == 0 {
                    continue;
                }
                c
            };
            let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), px, py);
            if final_opa == 0 {
                continue;
            }
            if final_opa == 255 {
                dst.set_pixel(px, py, color);
            } else {
                dst.blend_pixel_int(px, py, color, final_opa);
            }
        }
    }
}

fn inner_quad_is_degenerate(inner: &[Point; 4]) -> bool {
    // Detect width >= half-extent: opposite inner vertices cross over,
    // collapsing both diagonals. Compute in i128 Q.16 raw units so large quads
    // (diagonal >= 2896 px) never wrap negative.
    let d1x = i64::from(inner[2].x.to_bits()) - i64::from(inner[0].x.to_bits());
    let d1y = i64::from(inner[2].y.to_bits()) - i64::from(inner[0].y.to_bits());
    let d2x = i64::from(inner[3].x.to_bits()) - i64::from(inner[1].x.to_bits());
    let d2y = i64::from(inner[3].y.to_bits()) - i64::from(inner[1].y.to_bits());
    let d1_sq = i128::from(d1x) * i128::from(d1x) + i128::from(d1y) * i128::from(d1y);
    let d2_sq = i128::from(d2x) * i128::from(d2x) + i128::from(d2y) * i128::from(d2y);
    const ONE_SQ_Q16: i128 = 65_536;
    d1_sq < ONE_SQ_Q16 || d2_sq < ONE_SQ_Q16
}

/// Shape of the quad's four corners: vertex, two inward unit vectors, and
/// incident edge lengths. Depends only on the quad geometry, not the inset
/// radius, so can be reused to derive multiple CornerInfo sets (outer, inner).
struct CornerShape {
    vertex: Point,
    ua: Point,
    ub: Point,
    len_a: Fixed,
    len_b: Fixed,
}

impl CornerShape {
    /// Inset center: where a rounded corner of radius `r` has its
    /// circle center, measured as `vertex + r·ua + r·ub`.
    fn inset_center(&self, r: Fixed) -> Point {
        Point {
            x: self.vertex.x + self.ua.x * r + self.ub.x * r,
            y: self.vertex.y + self.ua.y * r + self.ub.y * r,
        }
    }
}

fn build_corner_shapes(q: &[Point; 4]) -> [CornerShape; 4] {
    core::array::from_fn(|i| {
        let vertex = q[i];
        let next = q[(i + 1) % 4];
        let prev = q[(i + 3) % 4];
        let (ua, len_a) = unit_vec_and_len(next.x - vertex.x, next.y - vertex.y);
        let (ub, len_b) = unit_vec_and_len(prev.x - vertex.x, prev.y - vertex.y);
        CornerShape {
            vertex,
            ua,
            ub,
            len_a,
            len_b,
        }
    })
}

fn unit_vec_and_len(dx: Fixed, dy: Fixed) -> (Point, Fixed) {
    let dx_b = i128::from(dx.to_bits());
    let dy_b = i128::from(dy.to_bits());
    let len_sq_q16 =
        dx_b.unsigned_abs() * dx_b.unsigned_abs() + dy_b.unsigned_abs() * dy_b.unsigned_abs();
    let len_q16 = (len_sq_q16 << 16).isqrt() as i128;
    if len_q16 > 0 {
        let ux = Fixed::from_bits(((dx_b << 16) / len_q16) as i32);
        let uy = Fixed::from_bits(((dy_b << 16) / len_q16) as i32);
        let len = Fixed::from_bits((len_q16 >> 8).min(i128::from(i32::MAX)) as i32);
        (Point { x: ux, y: uy }, len)
    } else {
        (Point::ZERO, Fixed::ZERO)
    }
}

/// Bundle each corner's shape + scaled, clamped radius into the form
/// `quad_pixel_coverage_row` expects. Scales `radius` from local
/// `(local_w, local_h)` coordinates into quad screen space and clamps each
/// corner to half its shorter incident edge so adjacent corner disks never
/// cross over each other.
fn prepare_corners(
    q: &[Point; 4],
    radius: Fixed,
    local_w: Fixed,
    local_h: Fixed,
) -> [super::quad_aa::PreparedCorner; 4] {
    let shapes = build_corner_shapes(q);
    let has_local = local_w > Fixed::ZERO && local_h > Fixed::ZERO;
    let clamped_local_r = if has_local {
        radius.max(Fixed::ZERO).min(local_w / 2).min(local_h / 2)
    } else {
        radius.max(Fixed::ZERO)
    };
    core::array::from_fn(|i| {
        let shape = &shapes[i];
        let scaled_r = if has_local {
            // Even vertices (0=TL, 2=BR): edge_a is horizontal (local_w), edge_b is vertical (local_h).
            // Odd vertices (1=TR, 3=BL): edge_a is vertical (local_h), edge_b is horizontal (local_w).
            let (loc_a, loc_b) = if i & 1 == 0 {
                (local_w, local_h)
            } else {
                (local_h, local_w)
            };
            let sa = Fixed64::from_fixed(shape.len_a) / Fixed64::from_fixed(loc_a);
            let sb = Fixed64::from_fixed(shape.len_b) / Fixed64::from_fixed(loc_b);
            (Fixed64::from_fixed(clamped_local_r) * sa.min(sb)).to_fixed()
        } else {
            clamped_local_r
        };
        let r = scaled_r
            .max(Fixed::ZERO)
            .min(shape.len_a / 2)
            .min(shape.len_b / 2);
        super::quad_aa::PreparedCorner {
            center: shape.inset_center(r),
            ua: shape.ua,
            ub: shape.ub,
            radius: r,
        }
    })
}

/// Fill a quad with no rounded corners. Each pixel covered by the quad
/// gets analytic coverage from the 4 edges (see `quad_aa`) so sub-pixel
/// translation produces smoothly varying alpha, not step aliasing.
///
/// Hot path: rows entirely outside the quad return None from
/// `quad_row_span` and skip; inside-a-row cost is one `quad_pixel_coverage`
/// call per pixel (4 × `edge_clip_area`).
#[allow(clippy::too_many_arguments)]
fn fill_rect_quad_no_corner(
    dst: &mut TexturePixelsMut<'_>,
    px_x0: i32,
    px_y0: i32,
    px_x1: i32,
    px_y1: i32,
    q: &[Point; 4],
    color: &Color,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    use super::quad_aa::{
        EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row, shoelace_signed_area2,
    };
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let one = Fixed::ONE;
    for py in px_y0..px_y1 {
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_l, x_r)) = quad_row_span(q, py_f) else {
            continue;
        };
        let xlo_px = x_l.to_int().max(px_x0);
        let xhi_px = x_r.ceil().to_int().min(px_x1);
        if xhi_px <= xlo_px {
            continue;
        }
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::FILL_PIXELS_SCANNED += (xhi_px - xlo_px) as u64;
        }
        let mut cx = Fixed::from_int(xlo_px) + Fixed::HALF;
        let mut row = EdgeRowState::new(&edges, cx, py_f);
        for px in xlo_px..xhi_px {
            let edge_cx = cx;
            cx += one;
            let cov = quad_pixel_coverage_row(&edges, None, edge_cx, py_f, &row);
            row.step(&edges);
            if cov == Fixed::ZERO {
                continue;
            }
            let base_opa = if cov == Fixed::ONE {
                opa
            } else {
                // cov is in [0, 1] Q24.8; map to 0..=255 and combine with opa.
                let c = (cov * Fixed::from_int(opa as i32)).to_int() as u8;
                if c == 0 {
                    continue;
                }
                c
            };
            let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), px, py);
            if final_opa == 0 {
                continue;
            }
            if final_opa == 255 {
                dst.set_pixel(px, py, color);
            } else {
                dst.blend_pixel_int(px, py, color, final_opa);
            }
        }
    }
}

#[inline]
fn masked_opacity(opacity: u8, clip_mask: Option<&[u8]>, target_width: u16, x: i32, y: i32) -> u8 {
    let Some(mask) = clip_mask else {
        return opacity;
    };
    let alpha = mask[y as usize * target_width as usize + x as usize];
    ((u16::from(opacity) * u16::from(alpha) + 127) / 255) as u8
}

/// Intersect horizontal line y=py with convex quad q; return leftmost and
/// rightmost x of the two intersections. None if row is fully outside.
fn quad_row_span(q: &[Point; 4], py: Fixed) -> Option<(Fixed, Fixed)> {
    let mut x_l = Fixed::MAX;
    let mut x_r = Fixed::MIN;
    let mut hit = false;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let dy = b.y - a.y;
        if dy.is_zero() {
            continue;
        }
        let (y0, y1) = if dy.is_positive() {
            (a.y, b.y)
        } else {
            (b.y, a.y)
        };
        if py < y0 || py >= y1 {
            continue;
        }
        // Linear interp: x = a.x + (py - a.y) * (b.x - a.x) / (b.y - a.y).
        // i128 intermediates avoid both Q24.8 and Fixed64 i64 overflow on large quads.
        let dx = i128::from(b.x.to_bits()) - i128::from(a.x.to_bits());
        let t_num = i128::from(py.to_bits()) - i128::from(a.y.to_bits());
        let t_den = i128::from(b.y.to_bits()) - i128::from(a.y.to_bits());
        let x_bits = i128::from(a.x.to_bits()) + (t_num * dx) / t_den;
        let x = Fixed::from_bits(x_bits.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32);
        if x < x_l {
            x_l = x;
        }
        if x > x_r {
            x_r = x;
        }
        hit = true;
    }
    if hit { Some((x_l, x_r)) } else { None }
}
