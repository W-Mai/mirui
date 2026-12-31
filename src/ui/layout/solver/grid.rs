//! Lightweight zero-allocation `Grid` layout solver driven via [`GridDriver`].
//!
//! - Uses stack buffers (`[TrackSpec; 16]`, `[Fixed; 16]`) for grids up to 16 columns
//!   with 0 heap allocations in steady state, transparently falling back to `Vec` above 16.
//! - Streams rows directly over contiguous `&mut [SnapshotNode]` slices (0 allocs for any
//!   number of rows, fully compatible with `walk` and `Scroll`).
//! - Bare flow children (`width: Auto`) stretch to fill their spanned column width so long
//!   wrapping `Text` never overflows its column; `row_height: Auto` sizes each row to the
//!   tallest child (including `AspectRatio` height derived from cell width).
//! - Reuses [`SnapshotNode`]'s `HAS_WRAP_MAIN` / `wrap_main_size` field for multi-pass
//!   auto-height convergence inside `Scroll` without growing `SnapshotNode` past 64 bytes.

use alloc::vec;
use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::types::{Dimension, Fixed};

use super::super::GridDriver;
use super::super::contour::{apply_contour_cap_clearance, apply_follow_contour_children};
use super::super::grid::{GridColumnsView, GridConfig, GridItem};
use super::super::lookup::{LayoutEnv, StyleLookup};
use super::super::style::{
    AlignItems, FlexDirection, JustifyContent, LayoutFlags, LayoutStyle, Position, mix_hash,
};
use super::super::track::{Track, TrackKind, TrackSpec, solve_tracks};
use super::super::tree::{LayoutInsets, SnapshotNode};
use super::{
    align_offset, apply_aspect_ratio, constrain_size, resolve_dimension,
    resolve_snapshot_rect_with_style, static_child_extent, static_min_bound, static_outer_extent,
    static_wrap_main_bound,
};

const STACK_COLS: usize = 16;

/// Demand-installed [`GridDriver`] implementation. Never referenced unless an
/// application constructs a `Grid` or sets grid properties.
pub(crate) static GRID_DRIVER: GridDriver = GridDriver {
    is_grid: world_is_grid,
    has_grid_item: world_has_grid_item,
    has_em: world_grid_has_em,
    hash_entity: world_hash_grid_entity,
    revisions: world_grid_revisions,
    measure_node: world_measure_grid_node,
    layout_children: world_layout_grid_children,
};

fn world_is_grid(world: &World, entity: Entity) -> bool {
    world.has::<GridConfig>(entity)
}

fn world_has_grid_item(world: &World, entity: Entity) -> bool {
    world.has::<GridItem>(entity)
}

fn world_grid_has_em(world: &World) -> bool {
    world.storage::<GridConfig>().is_some_and(|configs| {
        configs
            .iter()
            .any(|(_, cfg)| matches!(cfg.row_height, Dimension::Em(_)))
    })
}

fn resolve_row_height_dim(world: &World, entity: Entity, row_height: Dimension) -> Dimension {
    if matches!(row_height, Dimension::Em(_)) {
        let fallback = crate::ui::Style::default();
        let style = world.get::<crate::ui::Style>(entity).unwrap_or(&fallback);
        let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
        row_height.resolve_em(lh)
    } else {
        row_height
    }
}

fn resolve_row_height(
    world: &World,
    entity: Entity,
    row_height: Dimension,
    inner_ref_h: Fixed,
) -> Option<Fixed> {
    resolve_row_height_dim(world, entity, row_height)
        .resolve(inner_ref_h)
        .map(|h| h.max(Fixed::ZERO))
}

fn world_hash_grid_entity(world: &World, entity: Entity, mut h: u64) -> u64 {
    if let Some(cfg) = world.get::<GridConfig>(entity) {
        h = mix_hash(h, 0x4752_4944);
        let resolved_row_h = resolve_row_height_dim(world, entity, cfg.row_height);
        h = cfg.hash_into_with_row_height(h, resolved_row_h);
    }
    if let Some(item) = world.get::<GridItem>(entity)
        && item.col_span > 1
    {
        h = mix_hash(h, 0x4749_544d);
        h = mix_hash(h, u64::from(item.col_span));
    }
    h
}

fn world_grid_revisions(world: &World) -> [u64; 2] {
    [
        world.component_revision::<GridConfig>(),
        world.component_revision::<GridItem>(),
    ]
}

#[inline]
fn col_span_of(world: &World, entity: Entity, col_count: usize) -> usize {
    let raw = world
        .get::<GridItem>(entity)
        .map_or(1usize, |item| usize::from(item.col_span.max(1)));
    raw.min(col_count.max(1))
}

#[inline]
fn adaptive_column_count(avail_w: Fixed, col_gap: Fixed, min: Fixed) -> usize {
    if min <= Fixed::ZERO {
        return 1;
    }
    let min_w = min.max(Fixed::ONE);
    let gap = col_gap.max(Fixed::ZERO);
    let denom = min_w + gap;
    if denom <= Fixed::ZERO {
        return 1;
    }
    let count = ((avail_w.max(Fixed::ZERO) + gap) / denom).to_int();
    count.max(1) as usize
}

fn grid_column_count(config: &GridConfig, avail_w: Fixed, col_gap: Fixed) -> usize {
    match config.columns.as_view() {
        GridColumnsView::Count(n) => usize::from(n.max(1)),
        GridColumnsView::Adaptive { min, .. } => adaptive_column_count(avail_w, col_gap, min),
        GridColumnsView::Tracks(tracks) => {
            if tracks.is_empty() {
                1
            } else if tracks.len() == 1
                && let Track::Adaptive { min, .. } = tracks[0]
            {
                adaptive_column_count(avail_w, col_gap, min)
            } else {
                tracks.len()
            }
        }
    }
}

/// Resolved column widths and x-offsets stored on the stack for `<= 16` columns.
enum ResolvedCols {
    Stack {
        len: usize,
        widths: [Fixed; STACK_COLS],
        offsets: [Fixed; STACK_COLS],
    },
    Heap {
        widths: Vec<Fixed>,
        offsets: Vec<Fixed>,
    },
}

impl ResolvedCols {
    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Stack { len, .. } => *len,
            Self::Heap { widths, .. } => widths.len(),
        }
    }

    #[inline]
    fn widths(&self) -> &[Fixed] {
        match self {
            Self::Stack { len, widths, .. } => &widths[..*len],
            Self::Heap { widths, .. } => widths.as_slice(),
        }
    }

    #[inline]
    fn offsets(&self) -> &[Fixed] {
        match self {
            Self::Stack { len, offsets, .. } => &offsets[..*len],
            Self::Heap { offsets, .. } => offsets.as_slice(),
        }
    }

    #[inline]
    fn span_box(&self, start_col: usize, span: usize, col_gap: Fixed) -> (Fixed, Fixed) {
        let offsets = self.offsets();
        let widths = self.widths();
        let end_col = (start_col + span).min(widths.len());
        let x = offsets[start_col];
        let mut w = Fixed::ZERO;
        for &cw in &widths[start_col..end_col] {
            w += cw;
        }
        let count = end_col.saturating_sub(start_col);
        if count > 1 {
            w += col_gap * Fixed::from_int((count - 1) as i32);
        }
        (x, w.max(Fixed::ZERO))
    }
}

fn fill_specs(
    world: &World,
    config: &GridConfig,
    children: &[SnapshotNode],
    styles: &dyn StyleLookup,
    col_count: usize,
    specs: &mut [TrackSpec],
) {
    match config.columns.as_view() {
        GridColumnsView::Count(_) => {
            specs[..col_count].fill(TrackSpec::FLEX_ONE);
        }
        GridColumnsView::Adaptive { max, .. } => {
            let max = if max > Fixed::ZERO { max } else { Fixed::ZERO };
            specs[..col_count].fill(TrackSpec {
                kind: TrackKind::Flex(Fixed::ONE),
                min: Fixed::ZERO,
                max,
            });
        }
        GridColumnsView::Tracks(tracks) => {
            if tracks.len() == 1
                && let Track::Adaptive { max, .. } = tracks[0]
            {
                let max = if max > Fixed::ZERO { max } else { Fixed::ZERO };
                specs[..col_count].fill(TrackSpec {
                    kind: TrackKind::Flex(Fixed::ONE),
                    min: Fixed::ZERO,
                    max,
                });
                return;
            }
            let has_auto = tracks.iter().any(|t| matches!(t, Track::Auto));
            if has_auto {
                let mut auto_stack = [Fixed::ZERO; STACK_COLS];
                let mut auto_heap = if col_count > STACK_COLS {
                    vec![Fixed::ZERO; col_count]
                } else {
                    Vec::new()
                };
                let auto_w: &mut [Fixed] = if col_count <= STACK_COLS {
                    &mut auto_stack[..col_count]
                } else {
                    auto_heap.as_mut_slice()
                };
                let mut cursor = 0usize;
                for child in children {
                    let child_style = styles.style(child.entity);
                    if child_style.position == Position::Absolute {
                        continue;
                    }
                    let span = col_span_of(world, child.entity, col_count);
                    if cursor > 0 && cursor + span > col_count {
                        cursor = 0;
                    }
                    if span == 1 && matches!(tracks.get(cursor), Some(Track::Auto)) {
                        let natural_w = static_child_extent(
                            child_style.width,
                            child_style.min_width,
                            child_style.max_width,
                            child.measured_width(),
                        );
                        if natural_w > auto_w[cursor] {
                            auto_w[cursor] = natural_w;
                        }
                    }
                    cursor += span;
                    if cursor >= col_count {
                        cursor = 0;
                    }
                }
                for (i, &track) in tracks.iter().enumerate().take(col_count) {
                    specs[i] = match track {
                        Track::Auto => TrackSpec {
                            kind: TrackKind::Fixed(auto_w[i]),
                            min: Fixed::ZERO,
                            max: Fixed::ZERO,
                        },
                        other => track_to_spec(other),
                    };
                }
            } else {
                for (i, &track) in tracks.iter().enumerate().take(col_count) {
                    specs[i] = track_to_spec(track);
                }
            }
        }
    }
}

#[inline]
fn track_to_spec(track: Track) -> TrackSpec {
    match track {
        Track::Fixed(w) => TrackSpec {
            kind: TrackKind::Fixed(w),
            min: Fixed::ZERO,
            max: Fixed::ZERO,
        },
        Track::Percent(p) => TrackSpec {
            kind: TrackKind::Percent(p),
            min: Fixed::ZERO,
            max: Fixed::ZERO,
        },
        Track::Auto => TrackSpec {
            kind: TrackKind::Fixed(Fixed::ZERO),
            min: Fixed::ZERO,
            max: Fixed::ZERO,
        },
        Track::Flex { weight, min, max } => TrackSpec {
            kind: TrackKind::Flex(weight),
            min,
            max,
        },
        Track::Adaptive { min, max } => TrackSpec {
            kind: TrackKind::Flex(Fixed::ONE),
            min,
            max,
        },
    }
}

fn resolve_grid_columns(
    world: &World,
    config: &GridConfig,
    children: &[SnapshotNode],
    styles: &dyn StyleLookup,
    avail_w: Fixed,
    col_gap: Fixed,
) -> (ResolvedCols, Fixed) {
    let col_count = grid_column_count(config, avail_w, col_gap).max(1);
    let gap = col_gap.max(Fixed::ZERO);

    if col_count <= STACK_COLS {
        let mut specs = [TrackSpec::FLEX_ONE; STACK_COLS];
        let mut widths = [Fixed::ZERO; STACK_COLS];
        let mut offsets = [Fixed::ZERO; STACK_COLS];
        fill_specs(world, config, children, styles, col_count, &mut specs);
        let total_w = solve_tracks(&specs[..col_count], avail_w, gap, &mut widths[..col_count]);
        let mut x = Fixed::ZERO;
        for i in 0..col_count {
            offsets[i] = x;
            x += widths[i] + gap;
        }
        (
            ResolvedCols::Stack {
                len: col_count,
                widths,
                offsets,
            },
            total_w,
        )
    } else {
        let mut specs = vec![TrackSpec::FLEX_ONE; col_count];
        let mut widths = vec![Fixed::ZERO; col_count];
        let mut offsets = vec![Fixed::ZERO; col_count];
        fill_specs(world, config, children, styles, col_count, &mut specs);
        let total_w = solve_tracks(&specs, avail_w, gap, &mut widths);
        let mut x = Fixed::ZERO;
        for i in 0..col_count {
            offsets[i] = x;
            x += widths[i] + gap;
        }
        (ResolvedCols::Heap { widths, offsets }, total_w)
    }
}

/// Resolve a grid child's width inside a cell of width `cell_w`.
///
/// Bare children (`width: Auto`) stretch to fill `cell_w` (clamped by `min_width`/`max_width`)
/// so wrapping `Text` wraps cleanly inside its column and never overflows into adjacent columns.
#[inline]
fn resolve_cell_width(child: &SnapshotNode, child_style: &LayoutStyle, cell_w: Fixed) -> Fixed {
    let raw = match child_style.width {
        Dimension::Auto => cell_w,
        dim => resolve_dimension(dim, cell_w, child.measured_width()).unwrap_or(cell_w),
    };
    constrain_size(
        raw,
        child_style.min_width,
        child_style.max_width,
        cell_w,
        child.measured_width(),
    )
}

/// Compute a grid child's natural height given its resolved cell width `child_w`.
#[inline]
fn resolve_cell_natural_height(
    child: &SnapshotNode,
    child_style: &LayoutStyle,
    aspect_ratio: Option<Fixed>,
    child_w: Fixed,
    ref_h: Fixed,
) -> Fixed {
    let measured_h = child.measured_height();
    let base_h = match child_style.height {
        Dimension::Auto => {
            if let Some(r) = aspect_ratio
                && r.to_bits() > 0
            {
                let (_, derived_h) = apply_aspect_ratio(
                    Some(r),
                    child_style,
                    child_w,
                    measured_h.unwrap_or(Fixed::ZERO),
                    true,
                    false,
                    child_w,
                    ref_h,
                    child.measured_width(),
                    measured_h,
                );
                return derived_h;
            }
            measured_h.unwrap_or(Fixed::ZERO)
        }
        dim => resolve_dimension(dim, ref_h, measured_h).unwrap_or(Fixed::ZERO),
    };
    constrain_size(
        base_h,
        child_style.min_height,
        child_style.max_height,
        ref_h,
        measured_h,
    )
}

#[derive(Clone, Copy)]
struct GridRowCtx<'a> {
    world: &'a World,
    styles: &'a dyn StyleLookup,
    cols: &'a ResolvedCols,
    col_gap: Fixed,
    explicit_row_h: Option<Fixed>,
    ref_h: Fixed,
}

/// Advance over the next grid row starting at `start`, returning `(row_end, row_height)`
/// with zero heap allocation.
fn next_grid_row(
    ctx: GridRowCtx<'_>,
    children: &[SnapshotNode],
    start: usize,
) -> Option<(usize, Fixed)> {
    let col_count = ctx.cols.len();
    let mut i = start;
    let mut col_cursor = 0usize;
    let mut row_h = ctx.explicit_row_h.unwrap_or(Fixed::ZERO);
    let mut has_item = false;

    while i < children.len() {
        let child = &children[i];
        let child_style = ctx.styles.style(child.entity);
        if child_style.position == Position::Absolute {
            i += 1;
            continue;
        }
        let span = col_span_of(ctx.world, child.entity, col_count);
        if has_item && col_cursor + span > col_count {
            break;
        }
        has_item = true;
        if ctx.explicit_row_h.is_none() {
            let (_, cell_w) = ctx.cols.span_box(col_cursor, span, ctx.col_gap);
            let child_w = resolve_cell_width(child, &child_style, cell_w);
            let child_h = resolve_cell_natural_height(
                child,
                &child_style,
                ctx.styles.aspect_ratio(child.entity),
                child_w,
                ctx.ref_h,
            );
            if child_h > row_h {
                row_h = child_h;
            }
        }
        col_cursor += span;
        i += 1;
        if col_cursor >= col_count {
            break;
        }
    }

    has_item.then_some((i, row_h))
}

fn measure_grid_content_height(
    ctx: GridRowCtx<'_>,
    children: &[SnapshotNode],
    row_gap: Fixed,
) -> Fixed {
    let mut cursor = 0usize;
    let mut row_count = 0usize;
    let mut total_h = Fixed::ZERO;
    while let Some((row_end, row_h)) = next_grid_row(ctx, children, cursor) {
        if row_count > 0 {
            total_h += row_gap;
        }
        total_h += row_h;
        row_count += 1;
        cursor = row_end;
    }
    total_h
}

fn world_measure_grid_node(
    world: &World,
    node: &mut SnapshotNode,
    children: &[SnapshotNode],
    node_style: &LayoutStyle,
    node_insets: LayoutInsets,
    styles: &dyn StyleLookup,
) -> bool {
    let Some(config) = world.get::<GridConfig>(node.entity) else {
        return false;
    };

    let ref_w = static_outer_extent(node_style.width, node_style.min_width, node_style.max_width);
    let ref_h = static_outer_extent(
        node_style.height,
        node_style.min_height,
        node_style.max_height,
    );
    let pad_x = SnapshotNode::resolved_inset_x(node_style.padding, node_insets, ref_w);
    let pad_y = SnapshotNode::resolved_inset_y(node_style.padding, node_insets, ref_h);
    let inner_ref_h = ref_h.map_or(Fixed::ZERO, |h| (h - pad_y).max(Fixed::ZERO));

    let known_w = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
        Some(node.wrap_main_size)
    } else {
        static_wrap_main_bound(node_style, node_insets, true)
    };

    let has_flow = children
        .iter()
        .any(|c| styles.style(c.entity).position != Position::Absolute);
    if !has_flow {
        node.flags.set(LayoutFlags::COMPRESSIBLE_WIDTH, false);
        return true;
    }

    let (inner_w, inner_h, min_inner_w) = if let Some(avail_w) = known_w {
        let col_gap = node_style
            .column_gap
            .resolve(avail_w)
            .unwrap_or(Fixed::ZERO)
            .max(Fixed::ZERO);
        let row_gap = node_style
            .row_gap
            .resolve(inner_ref_h)
            .unwrap_or(Fixed::ZERO)
            .max(Fixed::ZERO);
        let (cols, total_w) =
            resolve_grid_columns(world, config, children, styles, avail_w, col_gap);
        let row_ctx = GridRowCtx {
            world,
            styles,
            cols: &cols,
            col_gap,
            explicit_row_h: resolve_row_height(world, node.entity, config.row_height, inner_ref_h),
            ref_h: inner_ref_h,
        };
        let total_h = measure_grid_content_height(row_ctx, children, row_gap);
        (total_w, total_h, total_w.min(avail_w))
    } else {
        // Width is not yet statically bounded (e.g. `width: 100%` or `Auto` inside a flex parent).
        // Provide a conservative intrinsic estimate for pass 1; placement will record `wrap_main_size`
        // and converge on pass 2.
        let col_gap = match node_style.column_gap {
            Dimension::Px(g) => g.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        let row_gap = match node_style.row_gap {
            Dimension::Px(g) => g.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        let mut max_child_w = Fixed::ZERO;
        let mut min_child_w = Fixed::ZERO;
        let mut sum_h = Fixed::ZERO;
        let mut count = 0usize;
        for child in children {
            let cs = styles.style(child.entity);
            if cs.position == Position::Absolute {
                continue;
            }
            let cw =
                static_child_extent(cs.width, cs.min_width, cs.max_width, child.measured_width());
            let ch = static_child_extent(
                cs.height,
                cs.min_height,
                cs.max_height,
                child.measured_height(),
            );
            max_child_w = max_child_w.max(cw);
            min_child_w = min_child_w.max(static_min_bound(cs.min_width, child.measured_width()));
            if count > 0 {
                sum_h += row_gap;
            }
            sum_h += ch;
            count += 1;
        }
        let est_w = match config.columns.as_view() {
            GridColumnsView::Count(n) => {
                let n = i32::from(n.max(1));
                max_child_w * n + col_gap * (n - 1)
            }
            GridColumnsView::Adaptive { min, .. } => max_child_w.max(min.max(Fixed::ZERO)),
            GridColumnsView::Tracks(tracks) => {
                let mut sum = if tracks.len() > 1 {
                    col_gap * Fixed::from_int((tracks.len() - 1) as i32)
                } else {
                    Fixed::ZERO
                };
                for &t in tracks {
                    match t {
                        Track::Fixed(w) => sum += w.max(Fixed::ZERO),
                        Track::Flex { min, .. } | Track::Adaptive { min, .. } => {
                            sum += min.max(Fixed::ZERO)
                        }
                        Track::Auto => sum += max_child_w,
                        Track::Percent(_) => {}
                    }
                }
                sum.max(max_child_w)
            }
        };
        (est_w, sum_h, min_child_w)
    };

    node.set_content_width(Some(inner_w + pad_x));
    node.set_content_height(Some(inner_h + pad_y));
    let preferred_w = static_child_extent(
        node_style.width,
        node_style.min_width,
        node_style.max_width,
        Some(inner_w + pad_x),
    );
    let floor_w =
        static_min_bound(node_style.min_width, Some(min_inner_w + pad_x)).max(min_inner_w + pad_x);
    if node_style.width == Dimension::Auto && floor_w < preferred_w {
        node.min_content_width = floor_w;
        node.flags.set(LayoutFlags::COMPRESSIBLE_WIDTH, true);
    } else {
        node.flags.set(LayoutFlags::COMPRESSIBLE_WIDTH, false);
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn world_layout_grid_children(
    world: &World,
    node: &mut SnapshotNode,
    children: &mut [SnapshotNode],
    node_style: &LayoutStyle,
    node_insets: LayoutInsets,
    styles: &dyn StyleLookup,
    env: LayoutEnv<'_>,
    idx: usize,
    resolve_self: bool,
) -> Option<bool> {
    let config = world.get::<GridConfig>(node.entity)?;

    let mut inner = node.content_rect(node_style.padding, node_insets);
    let contour_env = env.safe_area.and_then(|safe| {
        safe.display_contour()
            .zip(safe.follow_contour(idx))
            .map(|cf| (safe, cf))
    });
    if let Some((safe, contour_fc)) = contour_env {
        let mut contour_style = *node_style;
        contour_style.direction = FlexDirection::Column;
        apply_contour_cap_clearance(
            &mut inner,
            children,
            styles,
            safe,
            &contour_style,
            idx,
            node.flags.contains(LayoutFlags::SCROLLS_X),
            contour_fc,
        );
    }

    let col_gap = node_style
        .column_gap
        .resolve(inner.w)
        .unwrap_or(Fixed::ZERO)
        .max(Fixed::ZERO);
    let row_gap = node_style
        .row_gap
        .resolve(inner.h)
        .unwrap_or(Fixed::ZERO)
        .max(Fixed::ZERO);

    let (cols, _) = resolve_grid_columns(world, config, children, styles, inner.w, col_gap);
    let explicit_row_h = resolve_row_height(world, node.entity, config.row_height, inner.h);

    let mut wrap_changed = false;
    let height_depends_on_content = (!resolve_self && node_style.height == Dimension::Auto)
        || node_style.height == Dimension::Content
        || node_style.min_height == Dimension::Content
        || node_style.max_height == Dimension::Content;

    let mut cursor = 0usize;
    let mut y_cursor = Fixed::ZERO;
    let mut row_count = 0usize;
    let col_count = cols.len();

    let row_ctx = GridRowCtx {
        world,
        styles,
        cols: &cols,
        col_gap,
        explicit_row_h,
        ref_h: inner.h,
    };
    while let Some((row_end, row_h)) = next_grid_row(row_ctx, children, cursor) {
        if row_count > 0 {
            y_cursor += row_gap;
        }
        let mut col_cursor = 0usize;
        for child in &mut children[cursor..row_end] {
            let child_style = styles.style(child.entity);
            if child_style.position == Position::Absolute {
                continue;
            }
            let span = col_span_of(world, child.entity, col_count);
            let (cell_rel_x, cell_w) = cols.span_box(col_cursor, span, col_gap);
            let child_w = resolve_cell_width(child, &child_style, cell_w);
            let x_off = match node_style.justify {
                JustifyContent::Center => ((cell_w - child_w) / 2).max(Fixed::ZERO),
                JustifyContent::FlexEnd => (cell_w - child_w).max(Fixed::ZERO),
                _ => Fixed::ZERO,
            };

            let v_align = child_style.align_self.unwrap_or(node_style.align);
            let aspect = styles.aspect_ratio(child.entity);
            let pct_ref_h = if explicit_row_h.is_some() {
                row_h
            } else {
                inner.h
            };
            let child_h = if child_style.height == Dimension::Auto && v_align == AlignItems::Stretch
            {
                if aspect.is_some() {
                    resolve_cell_natural_height(child, &child_style, aspect, child_w, pct_ref_h)
                } else {
                    constrain_size(
                        row_h,
                        child_style.min_height,
                        child_style.max_height,
                        pct_ref_h,
                        child.measured_height(),
                    )
                }
            } else {
                resolve_cell_natural_height(child, &child_style, aspect, child_w, pct_ref_h)
            };
            let y_off = align_offset(v_align, row_h, child_h);

            resolve_snapshot_rect_with_style(
                child,
                &child_style,
                inner.x + cell_rel_x + x_off,
                inner.y + y_cursor + y_off,
                child_w,
                child_h,
                false,
            );
            col_cursor += span;
        }
        y_cursor += row_h;
        row_count += 1;
        cursor = row_end;
    }

    if height_depends_on_content {
        let ref_h = static_outer_extent(
            node_style.height,
            node_style.min_height,
            node_style.max_height,
        );
        let pad_y = SnapshotNode::resolved_inset_y(node_style.padding, node_insets, ref_h);
        let prev_hint = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
            Some(node.wrap_main_size)
        } else {
            static_wrap_main_bound(node_style, node_insets, true)
        };
        let expected_h = y_cursor + pad_y;
        let measured_h = node.content_height().unwrap_or(Fixed::ZERO);
        if prev_hint != Some(inner.w) && expected_h != measured_h {
            node.wrap_main_size = inner.w;
            node.flags.set(LayoutFlags::HAS_WRAP_MAIN, true);
            wrap_changed = true;
        }
    }

    if let Some((safe, (contour, fc))) = contour_env {
        apply_follow_contour_children(
            children,
            idx,
            FlexDirection::Column,
            fc,
            contour,
            safe,
            styles,
        );
    }

    Some(wrap_changed)
}
