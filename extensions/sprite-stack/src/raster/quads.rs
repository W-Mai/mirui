//! Depth-tested camera-space quads and ribbon segments.

use super::{DepthSegment, Projection, SceneCanvas, TexturedQuad};
use mirui::types::{Fixed, Fixed64};

type V3 = [Fixed; 3];
type Uv = [Fixed64; 2];

pub(crate) fn draw_quad(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    corners: [V3; 4],
    color: u32,
) {
    if p.perspective == Fixed64::ZERO {
        let [a, b, c, d] = corners.map(|[right, depth, up]| {
            let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale);
            [x, y, depth]
        });
        solid_triangle::<false>(tile, [a, b, c], [1; 3], color);
        solid_triangle::<false>(tile, [a, c, d], [1; 3], color);
        return;
    }
    let mut clipped = [[Fixed::ZERO; 4]; 8];
    let mut dummy = [(); 8];
    let count = clip_near_polygon(
        p,
        corners,
        [(); 4],
        &mut clipped,
        &mut dummy,
        |_, _, _, _, _| (),
    );
    for i in 2..count {
        let points = [clipped[0], clipped[i - 1], clipped[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        solid_triangle::<true>(tile, points.map(|[x, y, z, _]| [x, y, z]), weights, color);
    }
}

pub(crate) fn draw_depth_segment(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    segment: DepthSegment,
) {
    if segment.color >> 24 == 0 {
        return;
    }
    let perspective = !p.perspective.is_zero();
    let Some((sa, sb)) = clip_near_segment(
        p,
        segment.endpoints[0].to_internal(),
        segment.endpoints[1].to_internal(),
    ) else {
        return;
    };
    let hw = segment.width_px.max(Fixed::ONE) / 2;
    let dx = Fixed64::from(sb[0] - sa[0]);
    let dy = Fixed64::from(sb[1] - sa[1]);
    let len_sq = dx.mul_wide(dx) + dy.mul_wide(dy);
    if len_sq <= Fixed64::from_ratio(1, 1024) {
        let depth = sa[2].min(sb[2]);
        let [x, y] = [sa[0], sa[1]];
        let p0 = [x - hw, y - hw, depth];
        let p1 = [x + hw, y - hw, depth];
        let p2 = [x + hw, y + hw, depth];
        let p3 = [x - hw, y + hw, depth];
        blend_triangle::<false>(tile, [p0, p1, p2], [1; 3], segment);
        blend_triangle::<false>(tile, [p0, p2, p3], [1; 3], segment);
        return;
    }
    let len = len_sq.sqrt();
    let nx = (-dy).div_wide(len);
    let ny = dx.div_wide(len);
    let ox = nx.mul_wide(Fixed64::from(hw)).to_fixed();
    let oy = ny.mul_wide(Fixed64::from(hw)).to_fixed();
    let quad = [
        [sa[0] + ox, sa[1] + oy, sa[2], sa[3]],
        [sb[0] + ox, sb[1] + oy, sb[2], sb[3]],
        [sb[0] - ox, sb[1] - oy, sb[2], sb[3]],
        [sa[0] - ox, sa[1] - oy, sa[2], sa[3]],
    ];
    for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
        let verts = tri.map(|[x, y, z, _]| [x, y, z]);
        if perspective {
            let weights = perspective_weights(tri.map(|v| v[3]));
            blend_triangle::<true>(tile, verts, weights, segment);
        } else {
            blend_triangle::<false>(tile, verts, [1; 3], segment);
        }
    }
}

pub(crate) fn draw_textured_quad(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    quad: TexturedQuad,
    mut sampler: impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
    let corners = quad.corners.map(super::CameraPoint::to_internal);
    let uvs = quad.uvs;
    if p.perspective == Fixed64::ZERO {
        let [a, b, c, d] = corners.map(|[right, depth, up]| {
            let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale);
            [x, y, depth]
        });
        textured_triangle::<false>(
            tile,
            [a, b, c],
            [1; 3],
            [uvs[0], uvs[1], uvs[2]],
            &quad,
            &mut sampler,
        );
        textured_triangle::<false>(
            tile,
            [a, c, d],
            [1; 3],
            [uvs[0], uvs[2], uvs[3]],
            &quad,
            &mut sampler,
        );
        return;
    }
    let mut clipped_pos = [[Fixed::ZERO; 4]; 8];
    let mut clipped_uv = [[Fixed64::ZERO; 2]; 8];
    let count = clip_near_polygon(
        p,
        corners,
        uvs,
        &mut clipped_pos,
        &mut clipped_uv,
        interp_uv,
    );
    for i in 2..count {
        let points = [clipped_pos[0], clipped_pos[i - 1], clipped_pos[i]];
        let tri_uvs = [clipped_uv[0], clipped_uv[i - 1], clipped_uv[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        textured_triangle::<true>(
            tile,
            points.map(|[x, y, z, _]| [x, y, z]),
            weights,
            tri_uvs,
            &quad,
            &mut sampler,
        );
    }
}

fn interp_uv(prev: Uv, current: Uv, prev_weight: i128, current_weight: i128, total: i128) -> Uv {
    core::array::from_fn(|i| {
        let a = i128::from(prev[i].to_bits());
        let b = i128::from(current[i].to_bits());
        let sum = a * prev_weight + b * current_weight;
        Fixed64::from_bits(sum.div_euclid(total) as i64)
    })
}

#[derive(Clone, Copy)]
pub(crate) struct ClipVertex<A> {
    pub(crate) pos: V3,
    pub(crate) denom: Fixed,
    pub(crate) attr: A,
}

/// Shared edges arrive from opposite directions on neighbouring faces.
/// Interpolate once in raw fixed-point units using `i128` intermediates so
/// large world coordinates never overflow `i64` and both directions round
/// to exactly the same clipped vertex and attributes.
pub(crate) fn clip_near_vertex<A: Copy>(
    prev: ClipVertex<A>,
    current: ClipVertex<A>,
    near: Fixed,
    interp_attr: impl Fn(A, A, i128, i128, i128) -> A,
) -> (V3, A) {
    let near_units = i128::from(near.to_bits());
    let prev_weight = (i128::from(current.denom.to_bits()) - near_units).abs();
    let current_weight = (i128::from(prev.denom.to_bits()) - near_units).abs();
    let total = prev_weight + current_weight;
    if total == 0 {
        return (prev.pos, prev.attr);
    }
    let pos = core::array::from_fn(|i| {
        let sum = i128::from(prev.pos[i].to_bits()) * prev_weight
            + i128::from(current.pos[i].to_bits()) * current_weight;
        Fixed::from_bits(sum.div_euclid(total) as i32)
    });
    let attr = interp_attr(prev.attr, current.attr, prev_weight, current_weight, total);
    (pos, attr)
}

pub(crate) fn clip_near_point(prev: V3, last: Fixed, current: V3, d: Fixed, near: Fixed) -> V3 {
    clip_near_vertex(
        ClipVertex {
            pos: prev,
            denom: last,
            attr: (),
        },
        ClipVertex {
            pos: current,
            denom: d,
            attr: (),
        },
        near,
        |_, _, _, _, _| (),
    )
    .0
}

fn clip_near_polygon<A: Copy>(
    p: &Projection,
    corners: [V3; 4],
    attrs: [A; 4],
    out_pos: &mut [[Fixed; 4]; 8],
    out_attr: &mut [A; 8],
    interp_attr: impl Fn(A, A, i128, i128, i128) -> A,
) -> usize {
    let mut count = 0;
    let mut prev_pos = corners[3];
    let mut prev_attr = attrs[3];
    let denom = |v: V3| Fixed::ONE + p.apply_perspective(v[1]);
    let mut last = denom(prev_pos);
    let near = Projection::NEAR_DENOMINATOR;
    let mut add = |v: V3, d: Fixed, attr: A| {
        let [right, depth, up] = v;
        let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale / d);
        out_pos[count] = [x, y, depth, d];
        out_attr[count] = attr;
        count += 1;
    };
    for (current_pos, current_attr) in corners.into_iter().zip(attrs) {
        let d = denom(current_pos);
        if (d < near && last > near) || (d > near && last < near) {
            let (edge_pos, edge_attr) = clip_near_vertex(
                ClipVertex {
                    pos: prev_pos,
                    denom: last,
                    attr: prev_attr,
                },
                ClipVertex {
                    pos: current_pos,
                    denom: d,
                    attr: current_attr,
                },
                near,
                &interp_attr,
            );
            add(edge_pos, near, edge_attr);
        }
        if d >= near {
            add(current_pos, d, current_attr);
        }
        prev_pos = current_pos;
        prev_attr = current_attr;
        last = d;
    }
    count
}

/// Clips a camera-space `[right, depth, up]` segment against the near plane and
/// returns projected `[screen_x, screen_y, depth, denominator]` for both endpoints.
pub(crate) fn clip_near_segment(
    p: &Projection,
    mut a: V3,
    mut b: V3,
) -> Option<([Fixed; 4], [Fixed; 4])> {
    let perspective = !p.perspective.is_zero();
    let near = Projection::NEAR_DENOMINATOR;
    let (mut da, mut db) = if perspective {
        (
            Fixed::ONE + p.apply_perspective(a[1]),
            Fixed::ONE + p.apply_perspective(b[1]),
        )
    } else {
        (Fixed::ONE, Fixed::ONE)
    };
    if perspective {
        if da < near && db < near {
            return None;
        }
        if da < near {
            a = clip_near_point(a, da, b, db, near);
            da = near;
        } else if db < near {
            b = clip_near_point(a, da, b, db, near);
            db = near;
        }
    }
    let project = |[right, depth, up]: V3, d: Fixed| {
        let scale = if perspective { p.scale / d } else { p.scale };
        let [x, y] = p.screen_point(right, up + p.slope * depth, scale);
        [x, y, depth, d]
    };
    Some((project(a, da), project(b, db)))
}

/// Multiply by the other two denominators to interpolate camera depth and UVs in perspective.
fn perspective_weights(denoms: [Fixed; 3]) -> [i128; 3] {
    let d = denoms.map(|v| i64::from(v.to_bits()).max(1));
    [
        i128::from(d[1]) * i128::from(d[2]),
        i128::from(d[0]) * i128::from(d[2]),
        i128::from(d[0]) * i128::from(d[1]),
    ]
}

#[inline]
fn edge(p: [i64; 3], q: [i64; 3], x: i64, y: i64) -> i64 {
    (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
}

/// Top-left edge ownership for clockwise (`area > 0`) screen triangles (Y-down).
/// Opposite directions along any shared edge are mutually exclusive.
#[inline]
fn is_top_left(p: [i64; 3], q: [i64; 3]) -> bool {
    q[1] < p[1] || (q[1] == p[1] && q[0] > p[0])
}

/// Shared scan-conversion core for solid, blended, and perspective-textured triangles.
///
/// `TOP_LEFT` selects mutually exclusive top-left edge ownership (preventing
/// double-blending along shared diagonals); when `false`, all three edges are
/// inclusive so adjacent opaque faces stay watertight regardless of winding.
/// `NEED_WEIGHTS` controls whether `(p1, p2, sum)` perspective weights are always
/// computed for attribute interpolation even when the triangle has constant depth.
fn rasterize_triangle<const PERSPECTIVE: bool, const TOP_LEFT: bool, const NEED_WEIGHTS: bool, F>(
    tile: &mut SceneCanvas<'_, '_>,
    mut v: [V3; 3],
    mut weights: [i128; 3],
    make_shade: impl FnOnce(bool) -> F,
) where
    F: FnMut(&mut SceneCanvas<'_, '_>, i32, i32, Fixed, i128, i128, i128),
{
    let [x0, y0, x1, y1] = tile.color.clip;
    let minmax = |axis: usize| {
        let c = v.map(|p| p[axis]);
        [
            c[0].min(c[1]).min(c[2]).to_int(),
            c[0].max(c[1]).max(c[2]).ceil().to_int(),
        ]
    };
    let [l, r] = minmax(0);
    let [t, b] = minmax(1);
    if r <= x0 || l >= x1 || b <= y0 || t >= y1 {
        return;
    }
    let q = |p: V3| p.map(|v| i64::from(v.to_bits()));
    let [a, mut bp, mut c] = v.map(q);
    let mut area = edge(a, bp, c[0], c[1]);
    if area == 0 {
        return;
    }
    let mut flipped = false;
    if area < 0 {
        v.swap(1, 2);
        weights.swap(1, 2);
        core::mem::swap(&mut bp, &mut c);
        area = -area;
        flipped = true;
    }
    let (bias_bc, bias_ca, bias_ab) = if TOP_LEFT {
        (
            if is_top_left(bp, c) { 0 } else { -1 },
            if is_top_left(c, a) { 0 } else { -1 },
            if is_top_left(a, bp) { 0 } else { -1 },
        )
    } else {
        (0, 0, 0)
    };
    let flat = (a[2] == bp[2] && bp[2] == c[2]).then_some(v[0][2]);
    let left = l.max(x0);
    let top = t.max(y0);
    let x_start = i64::from(left) * 256 + 128;
    let y_start = i64::from(top) * 256 + 128;
    let mut row_u = edge(bp, c, x_start, y_start);
    let mut row_v = edge(c, a, x_start, y_start);
    let dx = [(bp[1] - c[1]) * 256, (c[1] - a[1]) * 256];
    let dy = [(c[0] - bp[0]) * 256, (a[0] - c[0]) * 256];
    let dz1 = i128::from(bp[2] - a[2]);
    let dz2 = i128::from(c[2] - a[2]);
    let mut shade = make_shade(flipped);

    for y in top..b.min(y1) {
        let (mut next_u, mut next_v) = (row_u, row_v);
        row_u += dy[0];
        row_v += dy[1];
        for x in left..r.min(x1) {
            let (u_bary, v_bary) = (next_u, next_v);
            next_u += dx[0];
            next_v += dx[1];
            let w_bary = area - u_bary - v_bary;
            if ((u_bary + bias_bc) | (v_bary + bias_ca) | (w_bary + bias_ab)) < 0 {
                continue;
            }
            let compute_weights = || {
                if PERSPECTIVE {
                    let p0 = i128::from(u_bary) * weights[0];
                    let p1 = i128::from(v_bary) * weights[1];
                    let p2 = i128::from(w_bary) * weights[2];
                    (p1, p2, p0 + p1 + p2)
                } else {
                    (i128::from(v_bary), i128::from(w_bary), i128::from(area))
                }
            };
            let (depth, p1, p2, sum) = if NEED_WEIGHTS {
                let (p1, p2, sum) = compute_weights();
                let depth = flat.unwrap_or_else(|| interpolate_depth(a[2], dz1, dz2, p1, p2, sum));
                (depth, p1, p2, sum)
            } else {
                let depth = flat.unwrap_or_else(|| {
                    let (p1, p2, sum) = compute_weights();
                    interpolate_depth(a[2], dz1, dz2, p1, p2, sum)
                });
                (depth, 0, 0, 1)
            };
            shade(tile, x, y, depth, p1, p2, sum);
        }
    }
}

/// Interpolates camera depth from barycentric/perspective weights while downshifting
/// extreme `sum` values so `w1 * dz1 + w2 * dz2` never overflows `i128`.
#[inline]
fn interpolate_depth(a_z: i64, dz1: i128, dz2: i128, p1: i128, p2: i128, sum: i128) -> Fixed {
    let (w1, w2, denom) = if sum > (1_i128 << 93) {
        let shift = (127 - sum.leading_zeros()).saturating_sub(92);
        (p1 >> shift, p2 >> shift, (sum >> shift).max(1))
    } else {
        (p1, p2, sum)
    };
    let z = a_z + ((w1 * dz1 + w2 * dz2) / denom) as i64;
    Fixed::from_bits(z as i32)
}

fn solid_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i128; 3],
    color: u32,
) {
    rasterize_triangle::<PERSPECTIVE, false, false, _>(tile, v, weights, |_| {
        move |tile, x, y, depth, _, _, _| {
            tile.write_visible(x, y, depth, color);
        }
    });
}

fn blend_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i128; 3],
    segment: DepthSegment,
) {
    rasterize_triangle::<PERSPECTIVE, true, false, _>(tile, v, weights, |_| {
        move |tile, x, y, depth, _, _, _| {
            tile.blend_visible(
                x,
                y,
                depth - segment.depth_bias,
                segment.color,
                segment.mode,
                segment.write_depth,
            );
        }
    });
}

fn textured_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i128; 3],
    mut uvs: [Uv; 3],
    quad: &TexturedQuad,
    sampler: &mut impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
    let mode = quad.mode;
    let depth_bias = quad.depth_bias;
    let write_depth = quad.write_depth;
    rasterize_triangle::<PERSPECTIVE, true, true, _>(tile, v, weights, |flipped| {
        if flipped {
            uvs.swap(1, 2);
        }
        let u0 = i128::from(uvs[0][0].to_bits());
        let du1 = i128::from(uvs[1][0].to_bits()) - u0;
        let du2 = i128::from(uvs[2][0].to_bits()) - u0;
        let v0 = i128::from(uvs[0][1].to_bits());
        let dv1 = i128::from(uvs[1][1].to_bits()) - v0;
        let dv2 = i128::from(uvs[2][1].to_bits()) - v0;
        move |tile, x, y, depth, p1, p2, sum| {
            let biased_depth = depth - depth_bias;
            // Early-Z reject before UV interpolation and sampler invocation.
            let index = tile.color.index(x, y);
            if biased_depth >= tile.depth[index] {
                return;
            }
            let (w1, w2, denom) = if sum > (1_i128 << 62) {
                let shift = (127 - sum.leading_zeros()).saturating_sub(61);
                (p1 >> shift, p2 >> shift, (sum >> shift).max(1))
            } else {
                (p1, p2, sum)
            };
            let tex_u = Fixed64::from_bits((u0 + (w1 * du1 + w2 * du2) / denom) as i64);
            let tex_v = Fixed64::from_bits((v0 + (w1 * dv1 + w2 * dv2) / denom) as i64);
            let color = sampler(tex_u, tex_v, depth);
            tile.blend_visible(x, y, biased_depth, color, mode, write_depth);
        }
    });
}

#[cfg(test)]
#[path = "../../tests/unit/raster/quads.rs"]
mod tests;
