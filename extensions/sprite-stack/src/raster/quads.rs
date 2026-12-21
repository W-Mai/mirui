//! Depth-tested camera-space quads and ribbon segments.

use super::{BlendMode, Projection, SceneCanvas};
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
        triangle::<false>(tile, [a, b, c], [1; 3], color);
        triangle::<false>(tile, [a, c, d], [1; 3], color);
        return;
    }
    let mut clipped = [[Fixed::ZERO; 4]; 8];
    let mut count = 0;
    let mut prev = corners[3];
    let denom = |v: V3| Fixed::ONE + p.apply_perspective(v[1]);
    let mut last = denom(prev);
    let near = Projection::NEAR_DENOMINATOR;
    let mut add = |v: V3, d: Fixed| {
        let [right, depth, up] = v;
        let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale / d);
        clipped[count] = [x, y, depth, d];
        count += 1;
    };
    for current in corners {
        let d = denom(current);
        if (d < near && last > near) || (d > near && last < near) {
            let (edge, _) = clip_near_vertex(
                prev,
                last,
                [Fixed64::ZERO; 2],
                current,
                d,
                [Fixed64::ZERO; 2],
                near,
            );
            add(edge, near);
        }
        if d >= near {
            add(current, d);
        }
        prev = current;
        last = d;
    }
    for i in 2..count {
        let points = [clipped[0], clipped[i - 1], clipped[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        triangle::<true>(tile, points.map(|[x, y, z, _]| [x, y, z]), weights, color);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_depth_segment(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    mut a: V3,
    mut b: V3,
    width_px: Fixed,
    color: u32,
    mode: BlendMode,
    depth_bias: Fixed,
    write_depth: bool,
) {
    if color >> 24 == 0 {
        return;
    }
    let perspective = p.perspective != Fixed64::ZERO;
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
            return;
        }
        if da < near {
            let (edge, _) =
                clip_near_vertex(a, da, [Fixed64::ZERO; 2], b, db, [Fixed64::ZERO; 2], near);
            a = edge;
            da = near;
        } else if db < near {
            let (edge, _) =
                clip_near_vertex(a, da, [Fixed64::ZERO; 2], b, db, [Fixed64::ZERO; 2], near);
            b = edge;
            db = near;
        }
    }
    let project = |[right, depth, up]: V3, d: Fixed| {
        let scale = if perspective { p.scale / d } else { p.scale };
        let [x, y] = p.screen_point(right, up + p.slope * depth, scale);
        [x, y, depth, d]
    };
    let sa = project(a, da);
    let sb = project(b, db);
    let hw = width_px.max(Fixed::ONE) / 2;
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
        blend_triangle::<false>(
            tile,
            [p0, p1, p2],
            [1; 3],
            color,
            mode,
            depth_bias,
            write_depth,
        );
        blend_triangle::<false>(
            tile,
            [p0, p2, p3],
            [1; 3],
            color,
            mode,
            depth_bias,
            write_depth,
        );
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
            blend_triangle::<true>(tile, verts, weights, color, mode, depth_bias, write_depth);
        } else {
            blend_triangle::<false>(tile, verts, [1; 3], color, mode, depth_bias, write_depth);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_textured_quad(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    corners: [V3; 4],
    uvs: [Uv; 4],
    mode: BlendMode,
    depth_bias: Fixed,
    write_depth: bool,
    mut sampler: impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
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
            mode,
            depth_bias,
            write_depth,
            &mut sampler,
        );
        textured_triangle::<false>(
            tile,
            [a, c, d],
            [1; 3],
            [uvs[0], uvs[2], uvs[3]],
            mode,
            depth_bias,
            write_depth,
            &mut sampler,
        );
        return;
    }
    let mut clipped_pos = [[Fixed::ZERO; 4]; 8];
    let mut clipped_uv = [[Fixed64::ZERO; 2]; 8];
    let mut count = 0;
    let mut prev_pos = corners[3];
    let mut prev_uv = uvs[3];
    let denom = |v: V3| Fixed::ONE + p.apply_perspective(v[1]);
    let mut last = denom(prev_pos);
    let near = Projection::NEAR_DENOMINATOR;
    let mut add = |v: V3, d: Fixed, uv: Uv| {
        let [right, depth, up] = v;
        let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale / d);
        clipped_pos[count] = [x, y, depth, d];
        clipped_uv[count] = uv;
        count += 1;
    };
    for (current_pos, current_uv) in corners.into_iter().zip(uvs) {
        let d = denom(current_pos);
        if (d < near && last > near) || (d > near && last < near) {
            let (edge_pos, edge_uv) =
                clip_near_vertex(prev_pos, last, prev_uv, current_pos, d, current_uv, near);
            add(edge_pos, near, edge_uv);
        }
        if d >= near {
            add(current_pos, d, current_uv);
        }
        prev_pos = current_pos;
        prev_uv = current_uv;
        last = d;
    }
    for i in 2..count {
        let points = [clipped_pos[0], clipped_pos[i - 1], clipped_pos[i]];
        let tri_uvs = [clipped_uv[0], clipped_uv[i - 1], clipped_uv[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        textured_triangle::<true>(
            tile,
            points.map(|[x, y, z, _]| [x, y, z]),
            weights,
            tri_uvs,
            mode,
            depth_bias,
            write_depth,
            &mut sampler,
        );
    }
}

/// Shared edges arrive from opposite directions on neighbouring faces.
/// Interpolate once in raw fixed-point units so both directions round
/// to exactly the same clipped vertex and UV.
fn clip_near_vertex(
    prev: V3,
    last: Fixed,
    prev_uv: Uv,
    current: V3,
    d: Fixed,
    current_uv: Uv,
    near: Fixed,
) -> (V3, Uv) {
    let units = |v| (Fixed64::from(v) * 256).to_int();
    let near_units = units(near);
    let prev_weight = (units(d) - near_units).abs();
    let current_weight = (units(last) - near_units).abs();
    let total = prev_weight + current_weight;
    let pos = core::array::from_fn(|i| {
        let sum = units(prev[i]) * prev_weight + units(current[i]) * current_weight;
        Fixed::from_ratio(sum.div_euclid(total) as i32, 256)
    });
    let uv = core::array::from_fn(|i| {
        let a = i128::from(prev_uv[i].to_bits());
        let b = i128::from(current_uv[i].to_bits());
        let sum = a * i128::from(prev_weight) + b * i128::from(current_weight);
        Fixed64::from_bits(sum.div_euclid(i128::from(total)) as i64)
    });
    (pos, uv)
}

/// Multiply by the other two denominators to interpolate camera depth and UVs in perspective.
fn perspective_weights(denoms: [Fixed; 3]) -> [i128; 3] {
    let d = denoms.map(|v| (Fixed64::from(v) * 256).to_int().max(1));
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

fn triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i128; 3],
    color: u32,
) {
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
    let q = |p: V3| p.map(|v| (Fixed64::from(v) * 256).to_int());
    let [a, bp, c] = v.map(q);
    let area = edge(a, bp, c[0], c[1]);
    if area == 0 {
        return;
    }
    let flat = (a[2] == bp[2] && bp[2] == c[2]).then_some(v[0][2]);
    let left = l.max(x0);
    let top = t.max(y0);
    let x = i64::from(left) * 256 + 128;
    let y = i64::from(top) * 256 + 128;
    let mut row_u = edge(bp, c, x, y);
    let mut row_v = edge(c, a, x, y);
    let dx = [(bp[1] - c[1]) * 256, (c[1] - a[1]) * 256];
    let dy = [(c[0] - bp[0]) * 256, (a[0] - c[0]) * 256];
    for y in top..b.min(y1) {
        let (mut next_u, mut next_v) = (row_u, row_v);
        row_u += dy[0];
        row_v += dy[1];
        for x in left..r.min(x1) {
            let (u, v) = (next_u, next_v);
            next_u += dx[0];
            next_v += dx[1];
            let w = area - u - v;
            if (area > 0 && u.min(v).min(w) < 0) || (area < 0 && u.max(v).max(w) > 0) {
                continue;
            }
            let depth = flat.unwrap_or_else(|| {
                let (v, w, sum) = if PERSPECTIVE {
                    let [u, v, w] = [
                        i128::from(u) * weights[0],
                        i128::from(v) * weights[1],
                        i128::from(w) * weights[2],
                    ];
                    (v, w, u + v + w)
                } else {
                    (i128::from(v), i128::from(w), i128::from(area))
                };
                let z = a[2]
                    + ((v * i128::from(bp[2] - a[2]) + w * i128::from(c[2] - a[2])) / sum) as i64;
                (Fixed64::from_int(z) / 256).to_fixed()
            });
            tile.write_visible(x, y, depth, color);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blend_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    mut v: [V3; 3],
    mut weights: [i128; 3],
    color: u32,
    mode: BlendMode,
    depth_bias: Fixed,
    write_depth: bool,
) {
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
    let q = |p: V3| p.map(|v| (Fixed64::from(v) * 256).to_int());
    let [a, mut bp, mut c] = v.map(q);
    let mut area = edge(a, bp, c[0], c[1]);
    if area == 0 {
        return;
    }
    if area < 0 {
        v.swap(1, 2);
        weights.swap(1, 2);
        core::mem::swap(&mut bp, &mut c);
        area = -area;
    }
    let bias_bc = if is_top_left(bp, c) { 0 } else { -1 };
    let bias_ca = if is_top_left(c, a) { 0 } else { -1 };
    let bias_ab = if is_top_left(a, bp) { 0 } else { -1 };
    let flat = (a[2] == bp[2] && bp[2] == c[2]).then_some(v[0][2]);
    let left = l.max(x0);
    let top = t.max(y0);
    let x = i64::from(left) * 256 + 128;
    let y = i64::from(top) * 256 + 128;
    let mut row_u = edge(bp, c, x, y);
    let mut row_v = edge(c, a, x, y);
    let dx = [(bp[1] - c[1]) * 256, (c[1] - a[1]) * 256];
    let dy = [(c[0] - bp[0]) * 256, (a[0] - c[0]) * 256];
    for y in top..b.min(y1) {
        let (mut next_u, mut next_v) = (row_u, row_v);
        row_u += dy[0];
        row_v += dy[1];
        for x in left..r.min(x1) {
            let (u, v_bary) = (next_u, next_v);
            next_u += dx[0];
            next_v += dx[1];
            let w = area - u - v_bary;
            if ((u + bias_bc) | (v_bary + bias_ca) | (w + bias_ab)) < 0 {
                continue;
            }
            let depth = flat.unwrap_or_else(|| {
                let (p1, p2, sum) = if PERSPECTIVE {
                    let p0 = i128::from(u) * weights[0];
                    let p1 = i128::from(v_bary) * weights[1];
                    let p2 = i128::from(w) * weights[2];
                    (p1, p2, p0 + p1 + p2)
                } else {
                    (i128::from(v_bary), i128::from(w), i128::from(area))
                };
                let z = a[2]
                    + ((p1 * i128::from(bp[2] - a[2]) + p2 * i128::from(c[2] - a[2])) / sum) as i64;
                (Fixed64::from_int(z) / 256).to_fixed()
            });
            tile.blend_visible(x, y, depth - depth_bias, color, mode, write_depth);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn textured_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    mut v: [V3; 3],
    mut weights: [i128; 3],
    mut uvs: [Uv; 3],
    mode: BlendMode,
    depth_bias: Fixed,
    write_depth: bool,
    sampler: &mut impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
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
    let q = |p: V3| p.map(|v| (Fixed64::from(v) * 256).to_int());
    let [a, mut bp, mut c] = v.map(q);
    let mut area = edge(a, bp, c[0], c[1]);
    if area == 0 {
        return;
    }
    if area < 0 {
        v.swap(1, 2);
        weights.swap(1, 2);
        uvs.swap(1, 2);
        core::mem::swap(&mut bp, &mut c);
        area = -area;
    }
    let bias_bc = if is_top_left(bp, c) { 0 } else { -1 };
    let bias_ca = if is_top_left(c, a) { 0 } else { -1 };
    let bias_ab = if is_top_left(a, bp) { 0 } else { -1 };
    let flat = (a[2] == bp[2] && bp[2] == c[2]).then_some(v[0][2]);
    let u0 = i128::from(uvs[0][0].to_bits());
    let du1 = i128::from(uvs[1][0].to_bits()) - u0;
    let du2 = i128::from(uvs[2][0].to_bits()) - u0;
    let v0 = i128::from(uvs[0][1].to_bits());
    let dv1 = i128::from(uvs[1][1].to_bits()) - v0;
    let dv2 = i128::from(uvs[2][1].to_bits()) - v0;
    let left = l.max(x0);
    let top = t.max(y0);
    let x = i64::from(left) * 256 + 128;
    let y = i64::from(top) * 256 + 128;
    let mut row_u = edge(bp, c, x, y);
    let mut row_v = edge(c, a, x, y);
    let dx = [(bp[1] - c[1]) * 256, (c[1] - a[1]) * 256];
    let dy = [(c[0] - bp[0]) * 256, (a[0] - c[0]) * 256];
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
            let (p1, p2, sum) = if PERSPECTIVE {
                let p0 = i128::from(u_bary) * weights[0];
                let p1 = i128::from(v_bary) * weights[1];
                let p2 = i128::from(w_bary) * weights[2];
                (p1, p2, p0 + p1 + p2)
            } else {
                (i128::from(v_bary), i128::from(w_bary), i128::from(area))
            };
            let depth = flat.unwrap_or_else(|| {
                let z = a[2]
                    + ((p1 * i128::from(bp[2] - a[2]) + p2 * i128::from(c[2] - a[2])) / sum) as i64;
                (Fixed64::from_int(z) / 256).to_fixed()
            });
            let biased_depth = depth - depth_bias;
            // Early-Z reject before UV interpolation and sampler invocation.
            let index = tile.color.index(x, y);
            if biased_depth >= tile.depth[index] {
                continue;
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
    }
}

#[cfg(test)]
#[path = "../../tests/unit/raster/quads.rs"]
mod tests;
