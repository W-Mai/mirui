use alloc::vec::Vec;

use crate::types::{Fixed, Point, Transform, Transform3D};

use super::path::{Path, PathCmd};

/// Stroke line-end cap shape.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

/// Stroke corner join shape.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

/// Cap so a pathological path can't pin tens of KB on a 200 KB MCU heap.
pub const MAX_SEG_CAP: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSeg {
    pub p1: Point,
    pub p2: Point,
}

/// Polygon fill rule.
#[mirui::native]
#[allow(dead_code)] // NonZero is used by the ttf-parser path; tests verify both rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    /// Pixel is inside if a ray from it crosses an odd number of edges.
    /// Default for SVG / rectangles / shapes that don't self-overlap.
    EvenOdd,
    /// Pixel is inside if the signed winding count (downward-going edges
    /// add 1, upward subtract 1) is non-zero. Required for TrueType /
    /// CFF outlines where the same contour can wrap around itself.
    NonZero,
}

/// A range in the caller-owned flattened segment buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubPath {
    pub start: usize,
    pub end: usize,
    pub closed: bool,
}

#[cfg(any(feature = "sdl-gpu", feature = "wgpu", test))]
#[derive(Clone, Copy)]
pub(crate) struct StrokeSpec<'a> {
    pub width: Fixed,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: Fixed,
    pub dash: &'a [Fixed],
    pub dash_scale: Fixed,
}

#[cfg(any(feature = "sdl-gpu", feature = "wgpu", test))]
pub(crate) struct StrokeScratch {
    outline: Path,
    flattened: Vec<LineSeg>,
    subpaths: Vec<SubPath>,
    semantic_joins: Vec<usize>,
    normals: Vec<Point>,
    rail: Vec<Point>,
    left_rail: Vec<Point>,
    arc: Vec<Point>,
    dashed: Vec<LineSeg>,
    dash_subpaths: Vec<SubPath>,
    dashed_semantic_joins: Vec<usize>,
    dash_lengths: Vec<Fixed>,
}

#[cfg(any(feature = "sdl-gpu", feature = "wgpu", test))]
impl StrokeScratch {
    pub fn new() -> Self {
        Self {
            outline: Path::new(),
            flattened: Vec::new(),
            subpaths: Vec::new(),
            semantic_joins: Vec::new(),
            normals: Vec::new(),
            rail: Vec::new(),
            left_rail: Vec::new(),
            arc: Vec::new(),
            dashed: Vec::new(),
            dash_subpaths: Vec::new(),
            dashed_semantic_joins: Vec::new(),
            dash_lengths: Vec::new(),
        }
    }

    pub fn outline(
        &mut self,
        path: &[PathCmd],
        transform: Option<&Transform>,
        spec: StrokeSpec<'_>,
    ) -> &Path {
        self.dash_lengths.clear();
        let dash = if spec.dash_scale == Fixed::ONE {
            spec.dash
        } else {
            self.dash_lengths
                .extend(spec.dash.iter().map(|length| *length * spec.dash_scale));
            &self.dash_lengths
        };
        offset_polygon_into(
            path,
            transform,
            spec.width,
            spec.cap,
            spec.join,
            spec.miter_limit,
            (!dash.is_empty()).then_some(dash),
            &mut self.outline,
            &mut self.flattened,
            &mut self.subpaths,
            &mut self.semantic_joins,
            &mut self.normals,
            &mut self.rail,
            &mut self.left_rail,
            &mut self.arc,
            &mut self.dashed,
            &mut self.dash_subpaths,
            &mut self.dashed_semantic_joins,
        );
        &self.outline
    }
}

/// Subdivision step counts. Chosen to keep a single control-point radius
/// visually smooth on 128×128 screens; larger paths may show facets but UI
/// radii are small.
const QUAD_STEPS: i32 = 8;
const CUBIC_STEPS: i32 = 16;

/// `transform` folds in at emit time so backends can compose
/// `viewport × cmd` once and avoid pre-rebuilding the PathCmd stream.
pub fn flatten_into(cmds: &[PathCmd], transform: Option<&Transform>, out: &mut Vec<LineSeg>) {
    out.clear();
    let mut subpath_start = Point::ZERO;
    let mut current = Point::ZERO;

    let apply = |p: Point| -> Point {
        match transform {
            Some(tf) => tf.apply_point(p),
            None => p,
        }
    };

    for cmd in cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                let p = apply(*p);
                subpath_start = p;
                current = p;
            }
            PathCmd::LineTo(p) => {
                let p = apply(*p);
                out.push(LineSeg { p1: current, p2: p });
                current = p;
            }
            PathCmd::QuadTo { ctrl, end } => {
                let ctrl = apply(*ctrl);
                let end = apply(*end);
                let p0 = current;
                for i in 1..=QUAD_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(QUAD_STEPS);
                    let next = quad_at(p0, ctrl, end, t);
                    out.push(LineSeg {
                        p1: current,
                        p2: next,
                    });
                    current = next;
                }
            }
            PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                let ctrl1 = apply(*ctrl1);
                let ctrl2 = apply(*ctrl2);
                let end = apply(*end);
                let p0 = current;
                for i in 1..=CUBIC_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(CUBIC_STEPS);
                    let next = cubic_at(p0, ctrl1, ctrl2, end, t);
                    out.push(LineSeg {
                        p1: current,
                        p2: next,
                    });
                    current = next;
                }
            }
            PathCmd::Close => {
                if current != subpath_start {
                    out.push(LineSeg {
                        p1: current,
                        p2: subpath_start,
                    });
                }
                current = subpath_start;
            }
        }
    }

    if out.capacity() > MAX_SEG_CAP {
        out.shrink_to(MAX_SEG_CAP);
    }
}

/// Flatten a path after homographic projection into caller-owned segments.
/// Curve samples are projected individually so perspective does not get
/// approximated by an affine transform of the control polygon.
pub(crate) fn flatten_projective_into(
    cmds: &[PathCmd],
    transform: &Transform3D,
    out: &mut Vec<LineSeg>,
) -> Result<(), ()> {
    out.clear();
    let mut subpath_start = Point::ZERO;
    let mut current = Point::ZERO;
    let mut projected_start = Point::ZERO;
    let mut projected_current = Point::ZERO;
    let mut has_current = false;

    for cmd in cmds {
        match cmd {
            PathCmd::MoveTo(point) => {
                let projected = transform.apply_point(*point).ok_or(())?;
                subpath_start = *point;
                current = *point;
                projected_start = projected;
                projected_current = projected;
                has_current = true;
            }
            PathCmd::LineTo(point) if has_current => {
                let projected = transform.apply_point(*point).ok_or(())?;
                out.push(LineSeg {
                    p1: projected_current,
                    p2: projected,
                });
                current = *point;
                projected_current = projected;
            }
            PathCmd::QuadTo { ctrl, end } if has_current => {
                let p0 = current;
                for i in 1..=QUAD_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(QUAD_STEPS);
                    let point = quad_at(p0, *ctrl, *end, t);
                    let projected = transform.apply_point(point).ok_or(())?;
                    out.push(LineSeg {
                        p1: projected_current,
                        p2: projected,
                    });
                    projected_current = projected;
                }
                current = *end;
            }
            PathCmd::CubicTo { ctrl1, ctrl2, end } if has_current => {
                let p0 = current;
                for i in 1..=CUBIC_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(CUBIC_STEPS);
                    let point = cubic_at(p0, *ctrl1, *ctrl2, *end, t);
                    let projected = transform.apply_point(point).ok_or(())?;
                    out.push(LineSeg {
                        p1: projected_current,
                        p2: projected,
                    });
                    projected_current = projected;
                }
                current = *end;
            }
            PathCmd::Close if has_current => {
                if projected_current != projected_start {
                    out.push(LineSeg {
                        p1: projected_current,
                        p2: projected_start,
                    });
                }
                current = subpath_start;
                projected_current = projected_start;
            }
            _ => {}
        }
    }

    if out.capacity() > MAX_SEG_CAP {
        out.shrink_to(MAX_SEG_CAP);
    }
    Ok(())
}

/// Flatten path into per-subpath groups, tracking whether each ended with
/// Close. stroke_path needs this to decide between offset-ring (closed) and
/// butt-capped strip (open) handling.
pub fn flatten_subpaths_into(
    cmds: &[PathCmd],
    transform: Option<&Transform>,
    segments: &mut Vec<LineSeg>,
    out: &mut Vec<SubPath>,
) {
    flatten_subpaths_impl(cmds, transform, segments, out, None);
}

fn flatten_stroke_subpaths_into(
    cmds: &[PathCmd],
    transform: Option<&Transform>,
    segments: &mut Vec<LineSeg>,
    out: &mut Vec<SubPath>,
    semantic_joins: &mut Vec<usize>,
) {
    flatten_subpaths_impl(cmds, transform, segments, out, Some(semantic_joins));
}

fn flatten_subpaths_impl(
    cmds: &[PathCmd],
    transform: Option<&Transform>,
    segments: &mut Vec<LineSeg>,
    out: &mut Vec<SubPath>,
    mut semantic_joins: Option<&mut Vec<usize>>,
) {
    segments.clear();
    out.clear();
    if let Some(joins) = semantic_joins.as_deref_mut() {
        joins.clear();
    }
    let mut subpath_start = Point::ZERO;
    let mut current = Point::ZERO;
    let mut start = 0;
    let mut has_moveto = false;

    let apply = |p: Point| -> Point {
        match transform {
            Some(tf) => tf.apply_point(p),
            None => p,
        }
    };

    let flush = |segments: &[LineSeg], out: &mut Vec<SubPath>, start: usize, closed: bool| {
        if segments.len() > start {
            out.push(SubPath {
                start,
                end: segments.len(),
                closed,
            });
        }
    };

    for cmd in cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                flush(segments, out, start, false);
                start = segments.len();
                let p = apply(*p);
                subpath_start = p;
                current = p;
                has_moveto = true;
            }
            PathCmd::LineTo(p) => {
                if !has_moveto {
                    continue;
                }
                let p = apply(*p);
                if p != current {
                    if let Some(joins) = semantic_joins.as_deref_mut() {
                        joins.push(segments.len());
                    }
                    segments.push(LineSeg { p1: current, p2: p });
                    current = p;
                }
            }
            PathCmd::QuadTo { ctrl, end } => {
                if !has_moveto {
                    continue;
                }
                let mut emit_join = true;
                let ctrl = apply(*ctrl);
                let end = apply(*end);
                let p0 = current;
                for i in 1..=QUAD_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(QUAD_STEPS);
                    let next = quad_at(p0, ctrl, end, t);
                    if next != current {
                        if emit_join {
                            if let Some(joins) = semantic_joins.as_deref_mut() {
                                joins.push(segments.len());
                            }
                            emit_join = false;
                        }
                        segments.push(LineSeg {
                            p1: current,
                            p2: next,
                        });
                        current = next;
                    }
                }
            }
            PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                if !has_moveto {
                    continue;
                }
                let mut emit_join = true;
                let ctrl1 = apply(*ctrl1);
                let ctrl2 = apply(*ctrl2);
                let end = apply(*end);
                let p0 = current;
                for i in 1..=CUBIC_STEPS {
                    let t = Fixed::from_int(i) / Fixed::from_int(CUBIC_STEPS);
                    let next = cubic_at(p0, ctrl1, ctrl2, end, t);
                    if next != current {
                        if emit_join {
                            if let Some(joins) = semantic_joins.as_deref_mut() {
                                joins.push(segments.len());
                            }
                            emit_join = false;
                        }
                        segments.push(LineSeg {
                            p1: current,
                            p2: next,
                        });
                        current = next;
                    }
                }
            }
            PathCmd::Close => {
                if current != subpath_start {
                    if let Some(joins) = semantic_joins.as_deref_mut() {
                        joins.push(segments.len());
                    }
                    segments.push(LineSeg {
                        p1: current,
                        p2: subpath_start,
                    });
                }
                current = subpath_start;
                flush(segments, out, start, true);
                start = segments.len();
                has_moveto = false;
            }
        }
    }
    flush(segments, out, start, false);
}

/// Vertical supersampling count per pixel row. 4 sub-scanlines gives 5-level
/// (0/4, 1/4, 2/4, 3/4, 4/4) coverage — enough to hide the worst jaggies
/// without making the rasterizer too heavy on ESP32.
const SUB_SCANLINES: i32 = 4;

/// Coverage-based fill rasterizer with 4 sub-scanlines per pixel row.
/// Emits `cov ∈ [0, 1]` per pixel under the chosen [`FillRule`].
/// Both scratch buffers retain capacity between fills. To avoid growth,
/// reserve the row width in `acc` and the maximum number of crossings in
/// `crossings`. For more than 512 crossings, allow an extra half that many
/// entries for merging unordered runs. Smaller runs use stack storage.
#[allow(clippy::too_many_arguments)]
pub fn scanline_fill(
    segs: &[LineSeg],
    px_x0: i32,
    py_y0: i32,
    px_x1: i32,
    py_y1: i32,
    rule: FillRule,
    acc: &mut Vec<Fixed>,
    crossings: &mut Vec<(Fixed, i8)>,
    mut emit: impl FnMut(i32, i32, Fixed),
) {
    scanline_fill_rows(
        segs,
        px_x0,
        py_y0,
        px_x1,
        py_y1,
        rule,
        acc,
        crossings,
        |x, y, differences| {
            let mut coverage = Fixed::ZERO;
            for (i, difference) in differences.iter().enumerate() {
                coverage += *difference;
                if coverage > Fixed::ZERO {
                    emit(x + i as i32, y, coverage);
                }
            }
        },
    );
}

#[derive(Clone, Copy)]
struct ScanlineEdge {
    first_sub: i32,
    last_sub: i32,
    x_cur: i64,
    dx_sub: i64,
    winding: i8,
}

/// Reusable scratch storage for the active-edge-table scanline rasterizer.
pub(crate) struct ScanlineScratch {
    edges: Vec<ScanlineEdge>,
    active: Vec<ScanlineEdge>,
}

impl ScanlineScratch {
    pub(crate) fn new() -> Self {
        Self {
            edges: Vec::new(),
            active: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty_capacity(&self) -> bool {
        self.edges.capacity() == 0 && self.active.capacity() == 0
    }
}

#[inline(never)]
fn prepare_edges_aet(
    segs: &[LineSeg],
    sub_start: i32,
    sub_end: i32,
    edge_scratch: &mut ScanlineScratch,
) -> bool {
    let edges = &mut edge_scratch.edges;
    let active = &mut edge_scratch.active;
    edges.clear();
    active.clear();

    let mut uniform_crossings = true;
    for s in segs {
        if s.p1.y == s.p2.y {
            continue;
        }
        let (x0, y0, x1, y1, winding) = if s.p1.y < s.p2.y {
            (
                s.p1.x.to_bits(),
                s.p1.y.to_bits(),
                s.p2.x.to_bits(),
                s.p2.y.to_bits(),
                1i8,
            )
        } else {
            (
                s.p2.x.to_bits(),
                s.p2.y.to_bits(),
                s.p1.x.to_bits(),
                s.p1.y.to_bits(),
                -1i8,
            )
        };
        if !(x0 == x1 && (y0 & 0xFF) == 0 && (y1 & 0xFF) == 0) {
            uniform_crossings = false;
        }
        let edge_first = (i64::from(y0) + 31).div_euclid(64);
        let edge_last = (i64::from(y1) + 31).div_euclid(64);
        let first_sub_i64 = edge_first.max(i64::from(sub_start));
        let last_sub_i64 = edge_last.min(i64::from(sub_end));
        if first_sub_i64 >= last_sub_i64 {
            continue;
        }
        let first_sub = first_sub_i64 as i32;
        let last_sub = last_sub_i64 as i32;
        let dx = i64::from(x1) - i64::from(x0);
        let dy = i64::from(y1) - i64::from(y0);
        let (x_cur, dx_sub) = if dx == 0 {
            (i64::from(x0) << 24, 0)
        } else {
            let y_first = (edge_first << 6) + 32;
            let y_delta = y_first - i64::from(y0);
            let dx_sub = (dx << 30) / dy;
            let x_at_edge_first = if y_delta < 64 && dx.abs() < (1i64 << 32) {
                (i64::from(x0) << 24) + ((dx * y_delta) << 24) / dy
            } else {
                let prod = dx * y_delta;
                let q = prod / dy;
                let r = prod - q * dy;
                ((i64::from(x0) + q) << 24) + ((r << 24) / dy)
            };
            let x_cur = if first_sub_i64 > edge_first {
                let steps = i128::from(first_sub_i64 - edge_first);
                (i128::from(x_at_edge_first) + steps * i128::from(dx_sub))
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
            } else {
                x_at_edge_first
            };
            (x_cur, dx_sub)
        };
        edges.push(ScanlineEdge {
            first_sub,
            last_sub,
            x_cur,
            dx_sub,
            winding,
        });
    }
    if edges.len() > 1 {
        // Ciura-gap shell sort: ~200 B code size (avoids pulling in a generic
        // quicksort instantiation on 32 KiB I-Cache MCUs) and O(n) on nearly
        // sorted polygon edge lists.
        let mut gap = 1usize;
        while gap < edges.len() / 3 {
            gap = gap * 3 + 1;
        }
        while gap >= 1 {
            for i in gap..edges.len() {
                let item = edges[i];
                let mut j = i;
                while j >= gap && item.first_sub < edges[j - gap].first_sub {
                    edges[j] = edges[j - gap];
                    j -= gap;
                }
                edges[j] = item;
            }
            gap /= 3;
        }
    }
    uniform_crossings
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn accumulate_row_aet(
    row: core::ops::Range<i32>,
    py: i32,
    rule: FillRule,
    uniform_crossings: bool,
    acc: &mut [Fixed],
    crossings: &mut Vec<(Fixed, i8)>,
    edge_scratch: &mut ScanlineScratch,
    next_edge: &mut usize,
) -> (usize, usize) {
    let (px_x0, px_x1) = (row.start, row.end);
    let row_w = acc.len();
    let row_sub0 = py * SUB_SCANLINES;
    let row_sub1 = row_sub0 + SUB_SCANLINES;
    let edges = &edge_scratch.edges;
    let active = &mut edge_scratch.active;
    let total_edges = edges.len();
    if active.is_empty() && (*next_edge >= total_edges || edges[*next_edge].first_sub >= row_sub1) {
        return (row_w, 0);
    }
    let sub_weight = if uniform_crossings {
        Fixed::ONE
    } else {
        Fixed::ONE / SUB_SCANLINES
    };
    let mut dirty_lo = row_w;
    let mut dirty_hi = 0usize;
    if uniform_crossings {
        let g = row_sub0;
        while *next_edge < total_edges && edges[*next_edge].first_sub == g {
            active.push(edges[*next_edge]);
            *next_edge += 1;
        }
        if !active.is_empty() {
            crossings.clear();
            let mut i = 0;
            while i < active.len() {
                let e = &active[i];
                crossings.push((Fixed::from_bits((e.x_cur >> 24) as i32), e.winding));
                if row_sub1 >= e.last_sub {
                    active.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            sort_crossings(crossings);
            accumulate_crossings_tracked(
                acc,
                px_x0,
                px_x1,
                rule,
                crossings,
                sub_weight,
                &mut dirty_lo,
                &mut dirty_hi,
            );
        }
    } else {
        for sub in 0..SUB_SCANLINES {
            let g = row_sub0 + sub;
            while *next_edge < total_edges && edges[*next_edge].first_sub == g {
                active.push(edges[*next_edge]);
                *next_edge += 1;
            }
            if active.is_empty() {
                continue;
            }
            crossings.clear();
            let mut i = 0;
            while i < active.len() {
                let e = &mut active[i];
                let x_bits = ((e.x_cur + (1 << 23)) >> 24) as i32;
                crossings.push((Fixed::from_bits(x_bits), e.winding));
                e.x_cur += e.dx_sub;
                if g + 1 >= e.last_sub {
                    active.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            sort_crossings(crossings);
            accumulate_crossings_tracked(
                acc,
                px_x0,
                px_x1,
                rule,
                crossings,
                sub_weight,
                &mut dirty_lo,
                &mut dirty_hi,
            );
        }
    }
    (dirty_lo, dirty_hi)
}

/// Active-edge-table row rasterizer with precomputed per-edge slopes and
/// horizontal dirty-span tracking. Reuses all scratch buffers (0 allocs after warmup).
#[allow(clippy::too_many_arguments)]
pub(crate) fn scanline_fill_rows_aet(
    segs: &[LineSeg],
    px_x0: i32,
    py_y0: i32,
    px_x1: i32,
    py_y1: i32,
    rule: FillRule,
    acc: &mut Vec<Fixed>,
    crossings: &mut Vec<(Fixed, i8)>,
    edge_scratch: &mut ScanlineScratch,
    mut emit: impl FnMut(i32, i32, &[Fixed]),
) {
    if segs.is_empty() || px_x1 <= px_x0 || py_y1 <= py_y0 {
        return;
    }
    let row_w = (px_x1 - px_x0) as usize;
    acc.clear();
    acc.resize(row_w, Fixed::ZERO);

    let uniform_crossings = prepare_edges_aet(
        segs,
        py_y0 * SUB_SCANLINES,
        py_y1 * SUB_SCANLINES,
        edge_scratch,
    );
    if edge_scratch.edges.is_empty() {
        return;
    }

    let mut next_edge = 0usize;
    for py in py_y0..py_y1 {
        let (dirty_lo, dirty_hi) = accumulate_row_aet(
            px_x0..px_x1,
            py,
            rule,
            uniform_crossings,
            acc,
            crossings,
            edge_scratch,
            &mut next_edge,
        );
        if dirty_lo < dirty_hi {
            emit(px_x0 + dirty_lo as i32, py, &acc[dirty_lo..dirty_hi]);
            acc[dirty_lo..dirty_hi].fill(Fixed::ZERO);
        }
    }
}

/// Hard-edged 1-sample-per-row active-edge-table rasterizer (`path_aa = false`).
///
/// Samples each pixel row once at its vertical center (`py + 0.5`) and emits exact
/// covered integer spans `[x0..x1)` without allocating or clearing a per-pixel coverage
/// accumulator — roughly 3–4× less edge stepping and zero semi-transparent edge readback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scanline_fill_spans_aet_hard(
    segs: &[LineSeg],
    px_x0: i32,
    py_y0: i32,
    px_x1: i32,
    py_y1: i32,
    rule: FillRule,
    crossings: &mut Vec<(Fixed, i8)>,
    edge_scratch: &mut ScanlineScratch,
    mut emit_span: impl FnMut(i32, i32, i32),
) {
    if segs.is_empty() || px_x0 >= px_x1 || py_y0 >= py_y1 {
        return;
    }

    let edges = &mut edge_scratch.edges;
    let active = &mut edge_scratch.active;
    edges.clear();
    active.clear();

    for s in segs {
        if s.p1.y == s.p2.y {
            continue;
        }
        let (x0, y0, x1, y1, winding) = if s.p1.y < s.p2.y {
            (
                s.p1.x.to_bits(),
                s.p1.y.to_bits(),
                s.p2.x.to_bits(),
                s.p2.y.to_bits(),
                1i8,
            )
        } else {
            (
                s.p2.x.to_bits(),
                s.p2.y.to_bits(),
                s.p1.x.to_bits(),
                s.p1.y.to_bits(),
                -1i8,
            )
        };
        let edge_first = (i64::from(y0) + 127).div_euclid(256);
        let edge_last = (i64::from(y1) + 127).div_euclid(256);
        let first_row_i64 = edge_first.max(i64::from(py_y0));
        let last_row_i64 = edge_last.min(i64::from(py_y1));
        if first_row_i64 >= last_row_i64 {
            continue;
        }
        let first_row = first_row_i64 as i32;
        let last_row = last_row_i64 as i32;
        let dx = i64::from(x1) - i64::from(x0);
        let dy = i64::from(y1) - i64::from(y0);
        let (x_cur, dx_sub) = if dx == 0 {
            (i64::from(x0) << 24, 0)
        } else {
            let y_first = (edge_first << 8) + 128;
            let y_delta = y_first - i64::from(y0);
            let q_step = dx / dy;
            let r_step = dx - q_step * dy;
            let dx_sub = if q_step.abs() < (1i64 << 30) && r_step.abs() < (1i64 << 30) {
                (q_step << 32) + ((r_step << 32) / dy)
            } else {
                ((i128::from(dx) << 32) / i128::from(dy)) as i64
            };
            let prod = dx * y_delta;
            let q = prod / dy;
            let r = prod - q * dy;
            let x_at_edge_first = ((i64::from(x0) + q) << 24) + ((r << 24) / dy);
            let x_cur = if first_row_i64 > edge_first {
                let steps = i128::from(first_row_i64 - edge_first);
                (i128::from(x_at_edge_first) + steps * i128::from(dx_sub))
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
            } else {
                x_at_edge_first
            };
            (x_cur, dx_sub)
        };
        edges.push(ScanlineEdge {
            first_sub: first_row,
            last_sub: last_row,
            x_cur,
            dx_sub,
            winding,
        });
    }

    if edges.len() > 1 {
        let mut gap = 1usize;
        while gap < edges.len() / 3 {
            gap = gap * 3 + 1;
        }
        while gap >= 1 {
            for i in gap..edges.len() {
                let item = edges[i];
                let mut j = i;
                while j >= gap && item.first_sub < edges[j - gap].first_sub {
                    edges[j] = edges[j - gap];
                    j -= gap;
                }
                edges[j] = item;
            }
            gap /= 3;
        }
    }

    let total_edges = edges.len();
    let mut next_edge = 0usize;
    for py in py_y0..py_y1 {
        while next_edge < total_edges && edges[next_edge].first_sub == py {
            active.push(edges[next_edge]);
            next_edge += 1;
        }
        if active.is_empty() {
            continue;
        }
        crossings.clear();
        let mut i = 0;
        while i < active.len() {
            let e = &mut active[i];
            let x_bits = ((e.x_cur + (1 << 23)) >> 24) as i32;
            crossings.push((Fixed::from_bits(x_bits), e.winding));
            e.x_cur += e.dx_sub;
            if py + 1 >= e.last_sub {
                active.swap_remove(i);
            } else {
                i += 1;
            }
        }
        sort_crossings(crossings);

        let mut winding: i32 = 0;
        let mut inside = false;
        let mut span_x0 = Fixed::ZERO;
        match rule {
            FillRule::EvenOdd => {
                for &(cx, _) in crossings.iter() {
                    winding += 1;
                    let next_inside = (winding & 1) != 0;
                    if !inside && next_inside {
                        span_x0 = cx;
                    } else if inside && !next_inside {
                        let sx0 = (span_x0.to_bits() + 127).div_euclid(256).max(px_x0);
                        let sx1 = (cx.to_bits() + 127).div_euclid(256).min(px_x1);
                        if sx0 < sx1 {
                            emit_span(sx0, sx1, py);
                        }
                    }
                    inside = next_inside;
                }
            }
            FillRule::NonZero => {
                let mut i = 0;
                while i < crossings.len() {
                    let cx = crossings[i].0;
                    while i < crossings.len() && crossings[i].0 == cx {
                        winding += i32::from(crossings[i].1);
                        i += 1;
                    }
                    let next_inside = winding != 0;
                    if !inside && next_inside {
                        span_x0 = cx;
                    } else if inside && !next_inside {
                        let sx0 = (span_x0.to_bits() + 127).div_euclid(256).max(px_x0);
                        let sx1 = (cx.to_bits() + 127).div_euclid(256).min(px_x1);
                        if sx0 < sx1 {
                            emit_span(sx0, sx1, py);
                        }
                    }
                    inside = next_inside;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn scanline_fill_aet(
    segs: &[LineSeg],
    px_x0: i32,
    py_y0: i32,
    px_x1: i32,
    py_y1: i32,
    rule: FillRule,
    acc: &mut Vec<Fixed>,
    crossings: &mut Vec<(Fixed, i8)>,
    edge_scratch: &mut ScanlineScratch,
    mut emit: impl FnMut(i32, i32, Fixed),
) {
    scanline_fill_rows_aet(
        segs,
        px_x0,
        py_y0,
        px_x1,
        py_y1,
        rule,
        acc,
        crossings,
        edge_scratch,
        |x, y, differences| {
            let mut coverage = Fixed::ZERO;
            for (i, difference) in differences.iter().enumerate() {
                coverage += *difference;
                if coverage > Fixed::ZERO {
                    emit(x + i as i32, y, coverage);
                }
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn accumulate_crossings_tracked(
    acc: &mut [Fixed],
    px_x0: i32,
    px_x1: i32,
    rule: FillRule,
    crossings: &[(Fixed, i8)],
    sub_weight: Fixed,
    dirty_lo: &mut usize,
    dirty_hi: &mut usize,
) {
    match rule {
        FillRule::EvenOdd => {
            let mut i = 0;
            while i + 1 < crossings.len() {
                accumulate_interval_tracked(
                    acc,
                    px_x0,
                    px_x1,
                    crossings[i].0,
                    crossings[i + 1].0,
                    sub_weight,
                    dirty_lo,
                    dirty_hi,
                );
                i += 2;
            }
        }
        FillRule::NonZero => {
            // Coalesce coincident-x crossings before testing winding transitions:
            // AET's shell sort and `swap_remove` can permute active edges across
            // band splits, and summing net winding at equal x keeps `NonZero`
            // fills 0-LSB band-invariant without spurious zero-length splits.
            let mut count: i32 = 0;
            let mut span_start: Option<Fixed> = None;
            let mut i = 0;
            while i < crossings.len() {
                let x = crossings[i].0;
                let prev = count;
                while i < crossings.len() && crossings[i].0 == x {
                    count += i32::from(crossings[i].1);
                    i += 1;
                }
                match (prev != 0, count != 0) {
                    (false, true) => span_start = Some(x),
                    (true, false) => {
                        if let Some(start) = span_start.take() {
                            accumulate_interval_tracked(
                                acc, px_x0, px_x1, start, x, sub_weight, dirty_lo, dirty_hi,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn accumulate_interval_tracked(
    acc: &mut [Fixed],
    px_x0: i32,
    px_x1: i32,
    xa: Fixed,
    xb: Fixed,
    weight: Fixed,
    dirty_lo: &mut usize,
    dirty_hi: &mut usize,
) {
    let (xlo, xhi) = if xa <= xb { (xa, xb) } else { (xb, xa) };
    if xhi <= Fixed::from_int(px_x0) || xlo >= Fixed::from_int(px_x1) {
        return;
    }
    let lo_int = xlo.to_int().max(px_x0);
    let hi_int = xhi.ceil().to_int().min(px_x1);
    if lo_int >= hi_int {
        return;
    }
    let lo = (lo_int - px_x0) as usize;
    let hi = (hi_int - px_x0) as usize;
    *dirty_lo = (*dirty_lo).min(lo);
    *dirty_hi = (*dirty_hi).max((hi + 1).min(acc.len()));
    let first = (xhi.min(Fixed::from_int(lo_int + 1)) - xlo.max(Fixed::from_int(lo_int))) * weight;
    acc[lo] += first;
    if hi == lo + 1 {
        if hi < acc.len() {
            acc[hi] -= first;
        }
        return;
    }
    let last = (xhi.min(Fixed::from_int(hi_int)) - xlo.max(Fixed::from_int(hi_int - 1))) * weight;
    acc[lo + 1] += weight - first;
    acc[hi - 1] += last - weight;
    if hi < acc.len() {
        acc[hi] -= last;
    }
}

/// Emit borrowed coverage differences from the existing row scratch.
/// Consumers reconstruct coverage in order while retaining their row-local state.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scanline_fill_rows(
    segs: &[LineSeg],
    px_x0: i32,
    py_y0: i32,
    px_x1: i32,
    py_y1: i32,
    rule: FillRule,
    acc: &mut Vec<Fixed>,
    crossings: &mut Vec<(Fixed, i8)>,
    mut emit: impl FnMut(i32, i32, &[Fixed]),
) {
    if segs.is_empty() || px_x1 <= px_x0 || py_y1 <= py_y0 {
        return;
    }
    let row_w = (px_x1 - px_x0) as usize;
    acc.clear();
    acc.resize(row_w, Fixed::ZERO);
    // Horizontal edges never cross a sample. Vertical edges with integral
    // endpoints cross every sample in a row at the same x, or none of them.
    let uniform_crossings = segs.iter().all(|s| {
        s.p1.y == s.p2.y || (s.p1.x == s.p2.x && s.p1.y.is_integer() && s.p2.y.is_integer())
    });
    for py in py_y0..py_y1 {
        accumulate_row(
            segs,
            px_x0..px_x1,
            py,
            rule,
            acc,
            crossings,
            uniform_crossings,
        );
        emit(px_x0, py, acc);
    }
}

// Keep the intersection sort and winding walk shared by every row consumer.
// The callback stays generic so span and pixel writers can still inline.
#[inline(never)]
fn accumulate_row(
    segs: &[LineSeg],
    row: core::ops::Range<i32>,
    py: i32,
    rule: FillRule,
    acc: &mut [Fixed],
    crossings: &mut Vec<(Fixed, i8)>,
    uniform_crossings: bool,
) {
    let (px_x0, px_x1) = (row.start, row.end);
    let sub_weight = Fixed::ONE / SUB_SCANLINES;
    acc.fill(Fixed::ZERO);
    let samples = if uniform_crossings { 1 } else { SUB_SCANLINES };
    for sub in 0..samples {
        let y_sample =
            Fixed::from_int(py) + (Fixed::from_int(sub) + Fixed::ONE / 2) / SUB_SCANLINES;

        crossings.clear();
        for s in segs {
            let (y_lo, y_hi, winding) = if s.p1.y <= s.p2.y {
                (s.p1.y, s.p2.y, 1i8)
            } else {
                (s.p2.y, s.p1.y, -1i8)
            };
            if y_sample < y_lo || y_sample >= y_hi {
                continue;
            }
            let x_cross = if s.p1.x == s.p2.x {
                s.p1.x
            } else {
                let t = (y_sample - s.p1.y) / (s.p2.y - s.p1.y);
                s.p1.x + (s.p2.x - s.p1.x) * t
            };
            crossings.push((x_cross, winding));
        }

        sort_crossings(crossings);

        match rule {
            FillRule::EvenOdd => {
                let mut i = 0;
                while i + 1 < crossings.len() {
                    let xa = crossings[i].0;
                    let xb = crossings[i + 1].0;
                    accumulate_interval(acc, px_x0, px_x1, xa, xb, sub_weight);
                    i += 2;
                }
            }
            FillRule::NonZero => {
                let mut count: i32 = 0;
                let mut span_start: Option<Fixed> = None;
                for (x, winding) in crossings.iter() {
                    let prev = count;
                    count += *winding as i32;
                    let was_inside = prev != 0;
                    let now_inside = count != 0;
                    match (was_inside, now_inside) {
                        (false, true) => span_start = Some(*x),
                        (true, false) => {
                            if let Some(start) = span_start.take() {
                                accumulate_interval(acc, px_x0, px_x1, start, *x, sub_weight);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if uniform_crossings {
        // Keep the original fixed-point rounding of each fractional span
        // before repeating the contribution of the first sample.
        for delta in acc {
            *delta = *delta * SUB_SCANLINES;
        }
    }
}

// Equal x coordinates retain path order: the non-zero winding walk
// rounds the coverage of each fractional span separately.
fn sort_crossings(xs: &mut Vec<(Fixed, i8)>) {
    let len = xs.len();
    if len <= INSERTION_LIMIT {
        insertion_sort(xs);
        return;
    }
    if xs.is_sorted_by_key(|v| v.0) {
        return;
    }
    if xs.windows(2).all(|p| p[0].0 > p[1].0) {
        xs.reverse();
    } else if len <= STACK_RUN * 2 {
        sort_with_stack(xs);
    } else {
        // Reuse the tail on subsequent rows. Grow by a size class so a
        // gradually widening fill does not reallocate once per crossing.
        let needed = len + len / 2;
        if xs.capacity() < needed {
            let run = len.next_power_of_two();
            xs.reserve_exact(run + run / 2 - len);
        }
        xs.resize(needed, (Fixed::ZERO, 0));
        let (items, temp) = xs.split_at_mut(len);
        merge_sort(items, temp);
        xs.truncate(len);
    }
}

const INSERTION_LIMIT: usize = 16;
#[cfg(feature = "std")]
const STACK_RUN: usize = 128;
#[cfg(not(feature = "std"))]
const STACK_RUN: usize = 64;

// The common case fits in insertion sort, with no row-sized stack frame.
#[inline(never)]
fn sort_with_stack(xs: &mut [(Fixed, i8)]) {
    merge_sort(xs, &mut [(Fixed::ZERO, 0); STACK_RUN]);
}

fn insertion_sort(xs: &mut [(Fixed, i8)]) {
    for i in 1..xs.len() {
        let item = xs[i];
        let mut j = i;
        while j != 0 && item.0 < xs[j - 1].0 {
            xs[j] = xs[j - 1];
            j -= 1;
        }
        xs[j] = item;
    }
}

fn merge_sort(xs: &mut [(Fixed, i8)], scratch: &mut [(Fixed, i8)]) {
    if xs.len() <= INSERTION_LIMIT {
        insertion_sort(xs);
        return;
    }

    let mid = xs.len() / 2;
    let (left, right) = xs.split_at_mut(mid);
    merge_sort(left, scratch);
    merge_sort(right, scratch);
    if left[mid - 1].0 <= right[0].0 {
        return;
    }

    // The unmerged right run is the tail of the output. Its first item
    // always sits exactly left.len() slots ahead of the next write.
    scratch[..mid].copy_from_slice(&xs[..mid]);
    // A run of equal coordinates in the sorted half is a cheap signal
    // that whole spans can amortize a binary search and a bulk copy.
    const MIN_RUN: usize = 8;
    let sample = mid / 2;
    if mid >= 64 && scratch[sample].0 == scratch[sample + MIN_RUN - 1].0 {
        merge_groups(&scratch[..mid], xs);
        return;
    }
    let mut left = &scratch[..mid];
    let mut out = xs;
    while let Some((&a, rest)) = left.split_first() {
        let Some(&b) = out.get(left.len()) else {
            out.copy_from_slice(left);
            break;
        };
        let (dst, next) = out.split_first_mut().unwrap();
        if a.0 <= b.0 {
            *dst = a;
            left = rest;
        } else {
            *dst = b;
        }
        out = next;
    }
}

fn merge_groups(mut left: &[(Fixed, i8)], mut out: &mut [(Fixed, i8)]) {
    while !left.is_empty() && out.len() > left.len() {
        let right = left.len();
        // Take ties from the left only. The right run can overlap its destination.
        let count = if left[0].0 <= out[right].0 {
            let n = left.partition_point(|edge| edge.0 <= out[right].0);
            out[..n].copy_from_slice(&left[..n]);
            left = &left[n..];
            n
        } else {
            let n = out[right..].partition_point(|edge| edge.0 < left[0].0);
            out.copy_within(right..right + n, 0);
            n
        };
        out = &mut out[count..];
    }
    if !left.is_empty() {
        out.copy_from_slice(left);
    }
}

/// Visit exact positive-coverage runs without expanding or copying the row scratch.
pub(crate) fn coverage_spans(differences: &[Fixed], mut emit: impl FnMut(usize, usize, Fixed)) {
    let mut coverage = Fixed::ZERO;
    let mut start = 0;
    while start < differences.len() {
        coverage += differences[start];
        let mut end = start + 1;
        while end < differences.len() && differences[end] == Fixed::ZERO {
            end += 1;
        }
        if coverage > Fixed::ZERO {
            emit(start, end, coverage);
        }
        start = end;
    }
}

/// Add weighted interval coverage as differences in the existing row scratch.
fn accumulate_interval(
    acc: &mut [Fixed],
    px_x0: i32,
    px_x1: i32,
    xa: Fixed,
    xb: Fixed,
    weight: Fixed,
) {
    let (xlo, xhi) = if xa <= xb { (xa, xb) } else { (xb, xa) };
    if xhi <= Fixed::from_int(px_x0) || xlo >= Fixed::from_int(px_x1) {
        return;
    }

    let lo_int = xlo.to_int().max(px_x0);
    let hi_int = xhi.ceil().to_int().min(px_x1);

    if lo_int >= hi_int {
        return;
    }
    let lo = (lo_int - px_x0) as usize;
    let hi = (hi_int - px_x0) as usize;
    let first = (xhi.min(Fixed::from_int(lo_int + 1)) - xlo.max(Fixed::from_int(lo_int))) * weight;
    acc[lo] += first;
    if hi == lo + 1 {
        if hi < acc.len() {
            acc[hi] -= first;
        }
        return;
    }
    let last = (xhi.min(Fixed::from_int(hi_int)) - xlo.max(Fixed::from_int(hi_int - 1))) * weight;
    acc[lo + 1] += weight - first;
    acc[hi - 1] += last - weight;
    if hi < acc.len() {
        acc[hi] -= last;
    }
}

/// Point-in-polygon test via +X ray casting with even-odd rule.
/// Uses the half-open convention [y_min, y_max) to avoid double-counting at
/// shared vertices.
#[allow(dead_code)] // Retained for hit-test use-cases and future rasterizers
pub(crate) fn point_in_segments(pt: Point, segs: &[LineSeg]) -> bool {
    let mut crossings = 0u32;
    for s in segs {
        let (y_lo, y_hi) = if s.p1.y <= s.p2.y {
            (s.p1.y, s.p2.y)
        } else {
            (s.p2.y, s.p1.y)
        };
        if pt.y < y_lo || pt.y >= y_hi {
            continue;
        }
        // x of the edge at this y-row. Skip horizontal edges (can't intersect).
        let dy = s.p2.y - s.p1.y;
        if dy == Fixed::ZERO {
            continue;
        }
        let t = (pt.y - s.p1.y) / dy;
        let x_cross = s.p1.x + (s.p2.x - s.p1.x) * t;
        if x_cross > pt.x {
            crossings += 1;
        }
    }
    crossings & 1 == 1
}

/// Minimum unsigned distance from `pt` to any segment in `segs`, capped at
/// `cap`. Segments whose AABB is farther than `cap` from `pt` are skipped
/// without any sqrt. Returns `cap` when nothing is within range.
///
/// `cap` is compared in **Fixed space** (not squared) to avoid `Fixed * Fixed`
/// overflow when callers pass `Fixed::MAX` or similar large bounds.
#[allow(dead_code)] // Retained for stroke width hit-testing and future use
pub(crate) fn min_dist_to_segments_capped(pt: Point, segs: &[LineSeg], cap: Fixed) -> Fixed {
    let mut best = cap;
    let mut found = false;
    for s in segs {
        let (xlo, xhi) = if s.p1.x <= s.p2.x {
            (s.p1.x, s.p2.x)
        } else {
            (s.p2.x, s.p1.x)
        };
        let (ylo, yhi) = if s.p1.y <= s.p2.y {
            (s.p1.y, s.p2.y)
        } else {
            (s.p2.y, s.p1.y)
        };
        // Quick Chebyshev reject: if the segment's bbox is strictly farther
        // than `best` on either axis, the true distance is ≥ best too.
        let dx_box = if pt.x < xlo {
            xlo - pt.x
        } else if pt.x > xhi {
            pt.x - xhi
        } else {
            Fixed::ZERO
        };
        let dy_box = if pt.y < ylo {
            ylo - pt.y
        } else if pt.y > yhi {
            pt.y - yhi
        } else {
            Fixed::ZERO
        };
        if dx_box >= best || dy_box >= best {
            continue;
        }
        let d = dist_sq_point_to_segment(pt, s.p1, s.p2).sqrt();
        if d < best {
            best = d;
            found = true;
        }
    }
    if found { best } else { cap }
}

/// Squared distance from point `p` to segment `ab`. Caller decides when to sqrt.
fn dist_sq_point_to_segment(p: Point, a: Point, b: Point) -> Fixed {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if len_sq == Fixed::ZERO {
        let dx = p.x - a.x;
        let dy = p.y - a.y;
        return dx * dx + dy * dy;
    }
    let apx = p.x - a.x;
    let apy = p.y - a.y;
    let t_raw = (apx * abx + apy * aby) / len_sq;
    let t = t_raw.max(Fixed::ZERO).min(Fixed::ONE);
    let cx = a.x + abx * t;
    let cy = a.y + aby * t;
    let dx = p.x - cx;
    let dy = p.y - cy;
    dx * dx + dy * dy
}

struct DashJoinMap<'a> {
    source_start: usize,
    source_semantic_joins: &'a [usize],
    output_semantic_joins: &'a mut Vec<usize>,
}

fn apply_dash_pattern(
    segs: &[LineSeg],
    closed: bool,
    pattern: &[Fixed],
    segments: &mut Vec<LineSeg>,
    out: &mut Vec<SubPath>,
    joins: DashJoinMap<'_>,
) {
    let first_output = out.len();
    let first_segment = segments.len();
    if pattern.is_empty() || pattern.iter().any(|length| *length <= Fixed::ZERO) {
        segments.extend_from_slice(segs);
        joins.output_semantic_joins.extend(
            joins
                .source_semantic_joins
                .iter()
                .copied()
                .filter(|index| {
                    *index >= joins.source_start && *index < joins.source_start + segs.len()
                })
                .map(|index| first_segment + index - joins.source_start),
        );
        if !segs.is_empty() {
            out.push(SubPath {
                start: first_segment,
                end: segments.len(),
                closed,
            });
        }
        return;
    }

    let mut remaining = pattern[0];
    let mut pattern_idx = 0;
    let mut on = true;
    let mut start = segments.len();

    for (source_index, &seg) in segs.iter().enumerate() {
        let dx = seg.p2.x - seg.p1.x;
        let dy = seg.p2.y - seg.p1.y;
        let seg_len = (dx * dx + dy * dy).sqrt();

        if seg_len == Fixed::ZERO {
            continue;
        }

        let ux = dx / seg_len;
        let uy = dy / seg_len;
        let mut walked = Fixed::ZERO;
        let p_start = seg.p1;

        while walked < seg_len {
            let step = (seg_len - walked).min(remaining);
            let p_end = Point {
                x: p_start.x + ux * (walked + step),
                y: p_start.y + uy * (walked + step),
            };
            if on {
                let p_seg_start = Point {
                    x: p_start.x + ux * walked,
                    y: p_start.y + uy * walked,
                };
                if p_seg_start != p_end {
                    if walked == Fixed::ZERO
                        && joins
                            .source_semantic_joins
                            .binary_search(&(joins.source_start + source_index))
                            .is_ok()
                    {
                        joins.output_semantic_joins.push(segments.len());
                    }
                    segments.push(LineSeg {
                        p1: p_seg_start,
                        p2: p_end,
                    });
                }
            }
            walked += step;
            remaining -= step;
            if remaining <= Fixed::ZERO {
                if on && segments.len() > start {
                    out.push(SubPath {
                        start,
                        end: segments.len(),
                        closed: false,
                    });
                }
                start = segments.len();
                pattern_idx = (pattern_idx + 1) % pattern.len();
                on = !on;
                remaining = pattern[pattern_idx];
            }
        }
    }
    if segments.len() > start {
        out.push(SubPath {
            start,
            end: segments.len(),
            closed: false,
        });
    }
    if closed && out.len() == first_output + 1 && segments[first_segment..] == *segs {
        out[first_output].closed = true;
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn offset_polygon_into(
    cmds: &[PathCmd],
    transform: Option<&Transform>,
    width: Fixed,
    cap: LineCap,
    join: LineJoin,
    miter_limit: Fixed,
    dash: Option<&[Fixed]>,
    out: &mut Path,
    flattened: &mut Vec<LineSeg>,
    subpath_scratch: &mut Vec<SubPath>,
    semantic_joins_scratch: &mut Vec<usize>,
    normals_scratch: &mut Vec<Point>,
    rail_scratch: &mut Vec<Point>,
    left_rail_scratch: &mut Vec<Point>,
    arc_scratch: &mut Vec<Point>,
    dashed: &mut Vec<LineSeg>,
    dash_scratch: &mut Vec<SubPath>,
    dashed_semantic_joins_scratch: &mut Vec<usize>,
) {
    out.cmds.to_mut().clear();
    if width <= Fixed::ZERO {
        return;
    }
    let half = width / 2;

    flatten_stroke_subpaths_into(
        cmds,
        transform,
        flattened,
        subpath_scratch,
        semantic_joins_scratch,
    );

    let (segments, subpaths, semantic_joins): (&[LineSeg], &[SubPath], &[usize]) =
        if let Some(pattern) = dash {
            if pattern.is_empty() {
                (flattened, subpath_scratch, semantic_joins_scratch)
            } else {
                dashed.clear();
                dash_scratch.clear();
                dashed_semantic_joins_scratch.clear();
                for sub in subpath_scratch.iter() {
                    apply_dash_pattern(
                        &flattened[sub.start..sub.end],
                        sub.closed,
                        pattern,
                        dashed,
                        dash_scratch,
                        DashJoinMap {
                            source_start: sub.start,
                            source_semantic_joins: semantic_joins_scratch,
                            output_semantic_joins: dashed_semantic_joins_scratch,
                        },
                    );
                }
                (dashed, dash_scratch, dashed_semantic_joins_scratch)
            }
        } else {
            (flattened, subpath_scratch, semantic_joins_scratch)
        };

    for sub in subpaths {
        let segs = &segments[sub.start..sub.end];
        compute_normals_into(segs, half, normals_scratch);
        if sub.closed {
            build_ring_into(
                segs,
                normals_scratch,
                half,
                join,
                miter_limit,
                /*left=*/ true,
                semantic_joins,
                sub.start,
                rail_scratch,
                arc_scratch,
            );
            append_closed_polyline(out, rail_scratch);
            build_ring_into(
                segs,
                normals_scratch,
                half,
                join,
                miter_limit,
                /*left=*/ false,
                semantic_joins,
                sub.start,
                rail_scratch,
                arc_scratch,
            );
            rail_scratch.reverse();
            append_closed_polyline(out, rail_scratch);
        } else {
            build_open_rail_into(
                segs,
                normals_scratch,
                half,
                join,
                miter_limit,
                /*left=*/ true,
                semantic_joins,
                sub.start,
                left_rail_scratch,
                arc_scratch,
            );
            build_open_rail_into(
                segs,
                normals_scratch,
                half,
                join,
                miter_limit,
                /*left=*/ false,
                semantic_joins,
                sub.start,
                rail_scratch,
                arc_scratch,
            );
            append_open_ribbon(out, segs, left_rail_scratch, rail_scratch, cap, half);
        }
    }
}

#[inline]
fn isqrt_u64(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = 1u64 << ((64 - n.leading_zeros()).div_ceil(2));
    loop {
        let next = (x + n / x) >> 1;
        if next >= x {
            return x;
        }
        x = next;
    }
}

#[cold]
#[inline(never)]
fn isqrt_u128(n: u128) -> u64 {
    if n < 2 {
        return n as u64;
    }
    let mut x = 1u128 << ((128 - n.leading_zeros()).div_ceil(2));
    loop {
        let next = (x + n / x) >> 1;
        if next >= x {
            return x as u64;
        }
        x = next;
    }
}

fn compute_normals_into(segs: &[LineSeg], half: Fixed, out: &mut Vec<Point>) {
    out.clear();
    out.reserve(segs.len());
    let half_bits = i64::from(half.to_bits());
    for s in segs {
        let dx_b = i64::from(s.p2.x.to_bits()) - i64::from(s.p1.x.to_bits());
        let dy_b = i64::from(s.p2.y.to_bits()) - i64::from(s.p1.y.to_bits());
        if dx_b == 0 && dy_b == 0 {
            out.push(Point::ZERO);
            continue;
        }
        let dx_u = dx_b.unsigned_abs();
        let dy_u = dy_b.unsigned_abs();
        let len_b = match dx_u
            .checked_mul(dx_u)
            .and_then(|a| dy_u.checked_mul(dy_u).and_then(|b| a.checked_add(b)))
        {
            Some(sq) => isqrt_u64(sq) as i64,
            None => {
                let dx128 = u128::from(dx_u);
                let dy128 = u128::from(dy_u);
                isqrt_u128(dx128 * dx128 + dy128 * dy128) as i64
            }
        }
        .max(1);
        // Multiply by `half_bits` before dividing by `len_b` so small perpendicular
        // components on long shallow segments are not truncated to zero before scaling.
        let nx_bits = match (-dy_b).checked_mul(half_bits) {
            Some(num) => {
                let adj = if num >= 0 { len_b / 2 } else { -(len_b / 2) };
                num.saturating_add(adj) / len_b
            }
            None => (i128::from(-dy_b) * i128::from(half_bits) / i128::from(len_b)) as i64,
        };
        let ny_bits = match dx_b.checked_mul(half_bits) {
            Some(num) => {
                let adj = if num >= 0 { len_b / 2 } else { -(len_b / 2) };
                num.saturating_add(adj) / len_b
            }
            None => (i128::from(dx_b) * i128::from(half_bits) / i128::from(len_b)) as i64,
        };
        out.push(Point {
            x: Fixed::from_bits(nx_bits.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
            y: Fixed::from_bits(ny_bits.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn build_ring_into(
    segs: &[LineSeg],
    n: &[Point],
    half: Fixed,
    join: LineJoin,
    miter_limit: Fixed,
    left: bool,
    semantic_joins: &[usize],
    segment_offset: usize,
    out: &mut Vec<Point>,
    arc_scratch: &mut Vec<Point>,
) {
    out.clear();
    let sign = if left { Fixed::ONE } else { -Fixed::ONE };
    let count = segs.len();
    out.reserve(count + 1);

    for i in 0..count {
        let prev = if i == 0 { count - 1 } else { i - 1 };
        let p_prev = segs[prev];
        let p_curr = segs[i];
        let n_prev = scaled(n[prev], sign);
        let n_curr = scaled(n[i], sign);
        let point_join = if semantic_joins.binary_search(&(segment_offset + i)).is_ok() {
            join
        } else {
            LineJoin::Miter
        };

        compute_join_points(
            p_prev.p1,
            p_prev.p2,
            n_prev,
            p_curr.p1,
            p_curr.p2,
            n_curr,
            half,
            point_join,
            miter_limit,
            arc_scratch,
        );
        out.extend_from_slice(arc_scratch);
    }
    if let Some(&first) = out.first() {
        out.push(first);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_open_rail_into(
    segs: &[LineSeg],
    n: &[Point],
    half: Fixed,
    join: LineJoin,
    miter_limit: Fixed,
    left: bool,
    semantic_joins: &[usize],
    segment_offset: usize,
    out: &mut Vec<Point>,
    arc_scratch: &mut Vec<Point>,
) {
    out.clear();
    let sign = if left { Fixed::ONE } else { -Fixed::ONE };
    let count = segs.len();
    out.reserve(count + 1);

    let n0 = scaled(n[0], sign);
    out.push(offset(segs[0].p1, n0));

    for i in 1..count {
        let p_prev = segs[i - 1];
        let p_curr = segs[i];
        let n_prev = scaled(n[i - 1], sign);
        let n_curr = scaled(n[i], sign);
        let point_join = if semantic_joins.binary_search(&(segment_offset + i)).is_ok() {
            join
        } else {
            LineJoin::Miter
        };

        compute_join_points(
            p_prev.p1,
            p_prev.p2,
            n_prev,
            p_curr.p1,
            p_curr.p2,
            n_curr,
            half,
            point_join,
            miter_limit,
            arc_scratch,
        );
        out.extend_from_slice(arc_scratch);
    }

    let n_last = scaled(n[count - 1], sign);
    out.push(offset(segs[count - 1].p2, n_last));
}

#[allow(clippy::too_many_arguments)]
fn compute_join_points(
    a: Point,
    b: Point,
    n_prev: Point,
    c: Point,
    d: Point,
    n_curr: Point,
    half: Fixed,
    join: LineJoin,
    miter_limit: Fixed,
    out: &mut Vec<Point>,
) {
    out.clear();
    let p_in = offset(b, n_prev);
    let p_out = offset(c, n_curr);

    if approx_eq(p_in, p_out) {
        out.push(p_in);
        return;
    }

    let center = Point {
        x: (b.x + c.x) / 2,
        y: (b.y + c.y) / 2,
    };
    let dp_x = i64::from(b.x.to_bits()) - i64::from(a.x.to_bits());
    let dp_y = i64::from(b.y.to_bits()) - i64::from(a.y.to_bits());
    let dc_x = i64::from(d.x.to_bits()) - i64::from(c.x.to_bits());
    let dc_y = i64::from(d.y.to_bits()) - i64::from(c.y.to_bits());
    let np_x = i64::from(n_prev.x.to_bits());
    let np_y = i64::from(n_prev.y.to_bits());

    // Fast-path exact 64-bit predicates (zero `__multi3` on RV32IMC for coordinates up to ~1M px);
    // fall back to cold 128-bit arithmetic only on genuine i64 overflow.
    let turn_64 = cross_i64(dp_x, dp_y, dc_x, dc_y);
    let turn_sign = match turn_64 {
        Some(v) => v.signum() as i8,
        None => cross_sign_i128(dp_x, dp_y, dc_x, dc_y),
    };
    let side_sign = match cross_i64(dp_x, dp_y, np_x, np_y) {
        Some(v) => v.signum() as i8,
        None => cross_sign_i128(dp_x, dp_y, np_x, np_y),
    };
    let dot_sign = match dot_i64(dp_x, dp_y, dc_x, dc_y) {
        Some(v) => v.signum() as i8,
        None => dot_sign_i128(dp_x, dp_y, dc_x, dc_y),
    };
    let is_reversal = turn_sign == 0 && dot_sign < 0;
    let outer = (turn_sign > 0 && side_sign < 0)
        || (turn_sign < 0 && side_sign > 0)
        || (is_reversal && side_sign < 0);

    if !outer {
        if turn_sign == 0 && dot_sign >= 0 {
            out.push(Point {
                x: (p_in.x + p_out.x) / 2,
                y: (p_in.y + p_out.y) / 2,
            });
            return;
        }
        if let Some(inner) = line_intersect_inner(p_in, (dp_x, dp_y), p_out, (dc_x, dc_y), turn_64)
        {
            out.push(inner);
        } else {
            out.push(p_in);
            out.push(center);
            out.push(p_out);
        }
        return;
    }

    match join {
        LineJoin::Round => {
            out.push(p_in);
            let n0x = n_prev.x.to_f32();
            let n0y = n_prev.y.to_f32();
            let n1x = n_curr.x.to_f32();
            let n1y = n_curr.y.to_f32();
            let target_step = (half / 4).max(Fixed::from_ratio(1, 4)).to_f32();
            let dot_n = n0x * n1x + n0y * n1y;
            if !is_reversal && dot_n > 0.0 {
                // Fast-path shallow joins: when the chord between normals is well below one
                // arc step, skip `atan2_f32` and `sin_cos_f32` entirely (`steps == 1`).
                let ch_x = n1x - n0x;
                let ch_y = n1y - n0y;
                let max_chord = target_step * 0.85;
                if ch_x * ch_x + ch_y * ch_y <= max_chord * max_chord {
                    out.push(p_out);
                    return;
                }
            }
            let sweep = if is_reversal {
                let cross_nd_sign = match cross_i64(np_x, np_y, dp_x, dp_y) {
                    Some(v) => v.signum() as i8,
                    None => cross_sign_i128(np_x, np_y, dp_x, dp_y),
                };
                if cross_nd_sign >= 0 {
                    core::f32::consts::PI
                } else {
                    -core::f32::consts::PI
                }
            } else {
                let cross_n = n0x * n1y - n0y * n1x;
                let raw = atan2_f32(cross_n, dot_n);
                // Constrain sweep sign to the exact integer `turn_sign` so near-180° bends
                // whose minor normal component rounded to zero never sweep inward.
                if turn_sign > 0 && raw <= 0.0 {
                    if dot_n < 0.0 {
                        core::f32::consts::PI
                    } else {
                        0.0
                    }
                } else if turn_sign < 0 && raw >= 0.0 {
                    if dot_n < 0.0 {
                        -core::f32::consts::PI
                    } else {
                        0.0
                    }
                } else {
                    raw
                }
            };
            let abs_sweep = if sweep < 0.0 { -sweep } else { sweep };
            let arc_len = abs_sweep * half.to_f32();
            let raw_steps = (arc_len / target_step) as i32 + 1;
            let min_steps = if abs_sweep > 1.5 { 4 } else { 1 };
            let steps = raw_steps.clamp(min_steps, arc_steps(half) as i32) as usize;
            if steps > 1 {
                // Single hoisted `sin_cos_f32` + incremental 2×2 rotation (avoids per-step trig).
                let (sin_step, cos_step) = sin_cos_f32(sweep / steps as f32);
                let mut rx = n0x;
                let mut ry = n0y;
                for _ in 1..steps {
                    let nx = rx * cos_step - ry * sin_step;
                    let ny = rx * sin_step + ry * cos_step;
                    rx = nx;
                    ry = ny;
                    out.push(Point {
                        x: center.x + Fixed::from_f32(rx),
                        y: center.y + Fixed::from_f32(ry),
                    });
                }
            }
            out.push(p_out);
        }
        LineJoin::Miter | LineJoin::Bevel => {
            if join == LineJoin::Miter && miter_limit > Fixed::ZERO {
                let limit_bits =
                    (i64::from(half.to_bits()) * i64::from(miter_limit.to_bits())) >> 8;
                if limit_bits > 0
                    && let Some((mx_bits, my_bits)) =
                        line_intersect_bits(p_in, (dp_x, dp_y), p_out, (dc_x, dc_y), turn_64)
                    && let (Ok(mx), Ok(my)) = (i32::try_from(mx_bits), i32::try_from(my_bits))
                {
                    let dx_bits = i64::from(mx) - i64::from(center.x.to_bits());
                    let dy_bits = i64::from(my) - i64::from(center.y.to_bits());
                    if dx_bits.abs() <= limit_bits && dy_bits.abs() <= limit_bits {
                        let within = match (
                            dx_bits.checked_mul(dx_bits),
                            dy_bits.checked_mul(dy_bits),
                            limit_bits.checked_mul(limit_bits),
                        ) {
                            (Some(dx2), Some(dy2), Some(lim2)) => {
                                dx2.checked_add(dy2).is_some_and(|d2| d2 <= lim2)
                            }
                            _ => miter_within_i128(dx_bits, dy_bits, limit_bits),
                        };
                        if within {
                            out.push(Point {
                                x: Fixed::from_bits(mx),
                                y: Fixed::from_bits(my),
                            });
                            return;
                        }
                    }
                }
            }
            out.push(p_in);
            out.push(p_out);
        }
    }
}

#[inline]
fn cross_i64(ax: i64, ay: i64, bx: i64, by: i64) -> Option<i64> {
    ax.checked_mul(by)?.checked_sub(ay.checked_mul(bx)?)
}

#[inline]
fn dot_i64(ax: i64, ay: i64, bx: i64, by: i64) -> Option<i64> {
    ax.checked_mul(bx)?.checked_add(ay.checked_mul(by)?)
}

#[cold]
#[inline(never)]
fn cross_sign_i128(ax: i64, ay: i64, bx: i64, by: i64) -> i8 {
    (i128::from(ax) * i128::from(by) - i128::from(ay) * i128::from(bx)).signum() as i8
}

#[cold]
#[inline(never)]
fn dot_sign_i128(ax: i64, ay: i64, bx: i64, by: i64) -> i8 {
    (i128::from(ax) * i128::from(bx) + i128::from(ay) * i128::from(by)).signum() as i8
}

#[cold]
#[inline(never)]
fn miter_within_i128(dx_bits: i64, dy_bits: i64, limit_bits: i64) -> bool {
    let dx = i128::from(dx_bits);
    let dy = i128::from(dy_bits);
    let lim = i128::from(limit_bits);
    dx * dx + dy * dy <= lim * lim
}

fn arc_steps(half: Fixed) -> usize {
    let r = half.to_int().max(2) as usize;
    (r * 3).clamp(4, 32)
}

/// Solve `p1 + t*d1 = p2 + s*d2` in raw Q24.8 coordinates using an `i64` fast path
/// with a cold `i128` overflow fallback.
fn line_intersect_bits(
    p1: Point,
    d1: (i64, i64),
    p2: Point,
    d2: (i64, i64),
    denom_64: Option<i64>,
) -> Option<(i64, i64)> {
    if let Some(denom) = denom_64 {
        if denom == 0 {
            return None;
        }
        let dx = i64::from(p2.x.to_bits()) - i64::from(p1.x.to_bits());
        let dy = i64::from(p2.y.to_bits()) - i64::from(p1.y.to_bits());
        if let Some(num_t) = cross_i64(dx, dy, d2.0, d2.1)
            && let (Some(tx), Some(ty)) = (d1.0.checked_mul(num_t), d1.1.checked_mul(num_t))
        {
            let ix = i64::from(p1.x.to_bits()) + tx / denom;
            let iy = i64::from(p1.y.to_bits()) + ty / denom;
            return Some((ix, iy));
        }
    }
    line_intersect_bits_i128(p1, d1, p2, d2)
}

#[cold]
#[inline(never)]
fn line_intersect_bits_i128(
    p1: Point,
    d1: (i64, i64),
    p2: Point,
    d2: (i64, i64),
) -> Option<(i64, i64)> {
    let denom = i128::from(d1.0) * i128::from(d2.1) - i128::from(d1.1) * i128::from(d2.0);
    if denom == 0 {
        return None;
    }
    let dx = i128::from(p2.x.to_bits()) - i128::from(p1.x.to_bits());
    let dy = i128::from(p2.y.to_bits()) - i128::from(p1.y.to_bits());
    let num_t = dx * i128::from(d2.1) - dy * i128::from(d2.0);
    let ix = i128::from(p1.x.to_bits()) + (i128::from(d1.0).checked_mul(num_t)?) / denom;
    let iy = i128::from(p1.y.to_bits()) + (i128::from(d1.1).checked_mul(num_t)?) / denom;
    Some((i64::try_from(ix).ok()?, i64::try_from(iy).ok()?))
}

/// Solve inner-rail intersection `p1 + t*d1 = p2 + s*d2`, accepting it only when the
/// intersection lies on both incident segments (`-1 <= t <= 0 && 0 <= s <= 1`) so acute
/// bends never emit unbounded inner spikes or Q24.8 overflows.
fn line_intersect_inner(
    p1: Point,
    d1: (i64, i64),
    p2: Point,
    d2: (i64, i64),
    denom_64: Option<i64>,
) -> Option<Point> {
    if let Some(denom) = denom_64 {
        if denom == 0 {
            return None;
        }
        if denom != i64::MIN {
            let dx = i64::from(p2.x.to_bits()) - i64::from(p1.x.to_bits());
            let dy = i64::from(p2.y.to_bits()) - i64::from(p1.y.to_bits());
            if let (Some(num_t), Some(num_s)) =
                (cross_i64(dx, dy, d2.0, d2.1), cross_i64(dx, dy, d1.0, d1.1))
            {
                let in_bounds = if denom > 0 {
                    num_t >= -denom && num_t <= 0 && num_s >= 0 && num_s <= denom
                } else {
                    num_t >= 0 && num_t <= -denom && num_s >= denom && num_s <= 0
                };
                if !in_bounds {
                    return None;
                }
                if let (Some(tx), Some(ty)) = (d1.0.checked_mul(num_t), d1.1.checked_mul(num_t)) {
                    let ix = i64::from(p1.x.to_bits()) + tx / denom;
                    let iy = i64::from(p1.y.to_bits()) + ty / denom;
                    return Some(Point {
                        x: Fixed::from_bits(i32::try_from(ix).ok()?),
                        y: Fixed::from_bits(i32::try_from(iy).ok()?),
                    });
                }
            }
        }
    }
    line_intersect_inner_i128(p1, d1, p2, d2)
}

#[cold]
#[inline(never)]
fn line_intersect_inner_i128(
    p1: Point,
    d1: (i64, i64),
    p2: Point,
    d2: (i64, i64),
) -> Option<Point> {
    let denom = i128::from(d1.0) * i128::from(d2.1) - i128::from(d1.1) * i128::from(d2.0);
    if denom == 0 {
        return None;
    }
    let dx = i128::from(p2.x.to_bits()) - i128::from(p1.x.to_bits());
    let dy = i128::from(p2.y.to_bits()) - i128::from(p1.y.to_bits());
    let num_t = dx * i128::from(d2.1) - dy * i128::from(d2.0);
    let num_s = dx * i128::from(d1.1) - dy * i128::from(d1.0);
    let in_bounds = if denom > 0 {
        num_t >= -denom && num_t <= 0 && num_s >= 0 && num_s <= denom
    } else {
        num_t >= 0 && num_t <= -denom && num_s >= denom && num_s <= 0
    };
    if !in_bounds {
        return None;
    }
    let ix = i128::from(p1.x.to_bits()) + (i128::from(d1.0).checked_mul(num_t)?) / denom;
    let iy = i128::from(p1.y.to_bits()) + (i128::from(d1.1).checked_mul(num_t)?) / denom;
    Some(Point {
        x: Fixed::from_bits(i32::try_from(ix).ok()?),
        y: Fixed::from_bits(i32::try_from(iy).ok()?),
    })
}

fn append_closed_polyline(out: &mut Path, pts: &[Point]) {
    if pts.len() < 2 {
        return;
    }
    out.move_to(pts[0]);
    for p in &pts[1..] {
        out.line_to(*p);
    }
    out.close();
}

fn append_open_ribbon(
    out: &mut Path,
    segs: &[LineSeg],
    left: &[Point],
    right: &[Point],
    cap: LineCap,
    half: Fixed,
) {
    if left.is_empty() || right.is_empty() {
        return;
    }

    let (start_left, start_right) = (left[0], right[0]);
    let (end_left, end_right) = (
        left.last().copied().unwrap_or(left[0]),
        right.last().copied().unwrap_or(right[0]),
    );

    match cap {
        LineCap::Butt => {
            out.move_to(start_left);
            for p in &left[1..] {
                out.line_to(*p);
            }
            for p in right.iter().rev() {
                out.line_to(*p);
            }
            out.close();
        }
        LineCap::Square => {
            let start_dir = scaled(direction(segs[0].p2, segs[0].p1), half);
            let last = segs[segs.len() - 1];
            let end_dir = scaled(direction(last.p1, last.p2), half);

            let sl_ext = offset(start_left, start_dir);
            let sr_ext = offset(start_right, start_dir);
            let el_ext = offset(end_left, end_dir);
            let er_ext = offset(end_right, end_dir);

            out.move_to(sl_ext);
            out.line_to(start_left);
            for p in &left[1..] {
                out.line_to(*p);
            }
            out.line_to(el_ext);
            out.line_to(er_ext);
            for p in right.iter().rev() {
                out.line_to(*p);
            }
            out.line_to(sr_ext);
            out.close();
        }
        LineCap::Round => {
            out.move_to(start_left);
            for p in &left[1..] {
                out.line_to(*p);
            }
            append_arc_cap(out, end_left, end_right, half);
            for p in right.iter().rev().skip(1) {
                out.line_to(*p);
            }
            append_arc_cap(out, start_right, start_left, half);
            out.close();
        }
    }
}

fn direction(from: Point, to: Point) -> Point {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq == Fixed::ZERO {
        return Point::ZERO;
    }
    let len = len_sq.sqrt();
    Point {
        x: dx / len * (Fixed::ONE / Fixed::from_int(1)),
        y: dy / len * (Fixed::ONE / Fixed::from_int(1)),
    }
}

fn append_arc_cap(out: &mut Path, p1: Point, p2: Point, half: Fixed) {
    let center = Point {
        x: (p1.x + p2.x) / 2,
        y: (p1.y + p2.y) / 2,
    };
    let steps = arc_steps(half);
    if steps > 1 {
        let (sin_step, cos_step) = sin_cos_f32(-core::f32::consts::PI / steps as f32);
        let mut rx = (p1.x - center.x).to_f32();
        let mut ry = (p1.y - center.y).to_f32();
        for _ in 1..steps {
            let nx = rx * cos_step - ry * sin_step;
            let ny = rx * sin_step + ry * cos_step;
            rx = nx;
            ry = ny;
            out.line_to(Point {
                x: center.x + Fixed::from_f32(rx),
                y: center.y + Fixed::from_f32(ry),
            });
        }
    }
    out.line_to(p2);
}

fn sin_cos_f32(rad: f32) -> (f32, f32) {
    #[cfg(feature = "std")]
    {
        (rad.sin(), rad.cos())
    }
    #[cfg(not(feature = "std"))]
    {
        use core::f32::consts::{FRAC_PI_2, PI, TAU};
        let mut x = rad;
        while x > PI {
            x -= TAU;
        }
        while x < -PI {
            x += TAU;
        }
        let cos_sign = if x > FRAC_PI_2 {
            x = PI - x;
            -1.0
        } else if x < -FRAC_PI_2 {
            x = -PI - x;
            -1.0
        } else {
            1.0
        };
        let x2 = x * x;
        let s = x * (1.0 - x2 * (1.0 / 6.0 - x2 * (1.0 / 120.0 - x2 / 5040.0)));
        let c = cos_sign * (1.0 - x2 * (0.5 - x2 * (1.0 / 24.0 - x2 / 720.0)));
        (s, c)
    }
}

fn atan2_f32(y: f32, x: f32) -> f32 {
    #[cfg(feature = "std")]
    {
        y.atan2(x)
    }
    #[cfg(not(feature = "std"))]
    {
        use core::f32::consts::{FRAC_PI_2, PI};
        let atan_unit = |z: f32| -> f32 {
            let z2 = z * z;
            z * (0.999_866
                + z2 * (-0.330_299_5 + z2 * (0.180_141 + z2 * (-0.085_133 + z2 * 0.020_835_1))))
        };
        let ax = if x < 0.0 { -x } else { x };
        let ay = if y < 0.0 { -y } else { y };
        if ax == 0.0 && ay == 0.0 {
            return 0.0;
        }
        let base = if ax >= ay {
            atan_unit(y / x)
        } else {
            let a = atan_unit(x / y);
            if !y.is_sign_negative() {
                FRAC_PI_2 - a
            } else {
                -FRAC_PI_2 - a
            }
        };
        if x < 0.0 && ax >= ay {
            if !y.is_sign_negative() {
                base + PI
            } else {
                base - PI
            }
        } else {
            base
        }
    }
}

fn scaled(p: Point, s: Fixed) -> Point {
    Point {
        x: p.x * s,
        y: p.y * s,
    }
}

fn offset(p: Point, n: Point) -> Point {
    Point {
        x: p.x + n.x,
        y: p.y + n.y,
    }
}

fn approx_eq(a: Point, b: Point) -> bool {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    // Within ~1/256 pixel in Manhattan distance.
    dx.abs() + dy.abs() < Fixed::ONE / 128
}

fn lerp(a: Point, b: Point, t: Fixed) -> Point {
    Point {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
    }
}

fn quad_at(p0: Point, p1: Point, p2: Point, t: Fixed) -> Point {
    lerp(lerp(p0, p1, t), lerp(p1, p2, t), t)
}

fn cubic_at(p0: Point, p1: Point, p2: Point, p3: Point, t: Fixed) -> Point {
    let q0 = lerp(p0, p1, t);
    let q1 = lerp(p1, p2, t);
    let q2 = lerp(p2, p3, t);
    lerp(lerp(q0, q1, t), lerp(q1, q2, t), t)
}

#[cfg(test)]
#[path = "../../tests/unit/render/raster.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/render/raster.rs"]
mod kani_proofs;
