use crate::ecs::{Entity, World};
use crate::types::{Fixed, Rect};
use crate::ui::Style;

pub(crate) mod contour;
pub mod grid;
pub(crate) mod lookup;
pub(crate) mod math;
pub(crate) mod paths;
pub(crate) mod safe_area;
pub(crate) mod solve;
pub(crate) mod solver;
pub mod style;
pub mod track;
pub mod tree;

pub use grid::{GridColumns, GridConfig, GridItem};
pub(crate) use grid::{init_grid_config, set_col_span, set_grid_columns, set_grid_row_height};
pub(crate) use lookup::{LayoutEnv, LayoutStyleReader, ResolvedStyle, StyleLookup};
pub(crate) use safe_area::SafeAreaTable;
pub(crate) use solver::{compute_snapshot_layout, compute_snapshot_subtree};
#[cfg(any(test, kani))]
pub(crate) use style::hash_layout_style;
pub use style::{
    AlignItems, AspectRatio, FlexDirection, FlexWrap, JustifyContent, LayoutStyle, Padding,
    Position,
};
pub(crate) use style::{LayoutFlags, hash_layout_style_with_insets, set_aspect_ratio};
pub use track::Track;
pub use tree::{LayoutId, LayoutTree};
pub(crate) use tree::{LayoutInsets, ParkedArena, ParkedRoot, SnapshotNode, SnapshotTree};

/// Function-pointer seam allowing the lightweight `Grid` solver to remain 100%
/// demand-linked (0 B Flash DCE under Fat LTO when an application never constructs a `Grid`).
pub(crate) struct GridDriver {
    pub(crate) is_grid: fn(&World, Entity) -> bool,
    pub(crate) has_grid_item: fn(&World, Entity) -> bool,
    pub(crate) has_em: fn(&World) -> bool,
    pub(crate) hash_entity: fn(&World, Entity, u64) -> u64,
    pub(crate) revisions: fn(&World) -> [u64; 2],
    pub(crate) measure_node: fn(
        &World,
        &mut SnapshotNode,
        &[SnapshotNode],
        &LayoutStyle,
        LayoutInsets,
        &dyn StyleLookup,
    ) -> bool,
    #[allow(clippy::type_complexity)]
    pub(crate) layout_children: fn(
        &World,
        &mut SnapshotNode,
        &mut [SnapshotNode],
        &LayoutStyle,
        LayoutInsets,
        &dyn StyleLookup,
        LayoutEnv<'_>,
        usize,
        bool,
    ) -> Option<bool>,
}

/// Demand-installed resource holding the active [`GridDriver`]. Absent when no
/// `Grid` widget is instantiated, preserving full linker DCE on embedded targets.
pub(crate) struct GridRuntime(pub(crate) &'static GridDriver);

/// Sparse revision counters `[GridConfig, GridItem]` (`[0, 0]` when `Grid` is unused).
#[inline]
pub(crate) fn grid_revisions(world: &World) -> [u64; 2] {
    world
        .resource::<GridRuntime>()
        .map_or([0, 0], |rt| (rt.0.revisions)(world))
}

/// True when any `GridConfig` carries an `Em`-unit `row_height` (`false` with zero linking when `Grid` is unused).
#[inline]
pub(crate) fn grid_has_em(world: &World) -> bool {
    world
        .resource::<GridRuntime>()
        .is_some_and(|rt| (rt.0.has_em)(world))
}

/// True when `entity` is a `Grid` container (`false` with zero linking when `Grid` is unused).
#[inline]
pub(crate) fn is_grid_container(world: &World, entity: Entity) -> bool {
    world
        .resource::<GridRuntime>()
        .is_some_and(|rt| (rt.0.is_grid)(world, entity))
}

/// True when `entity` carries a sparse `GridItem` (`false` with zero linking when `Grid` is unused).
#[inline]
pub(crate) fn is_grid_item(world: &World, entity: Entity) -> bool {
    world
        .resource::<GridRuntime>()
        .is_some_and(|rt| (rt.0.has_grid_item)(world, entity))
}

/// Function-pointer seam allowing scroll-gutter widgets to reserve layout insets and inner
/// scroll viewports without coupling shared layout infrastructure to concrete widget modules.
pub(crate) struct ScrollGutterDriver {
    pub(crate) gutter_insets_for: fn(&World, Entity, Option<&Style>) -> (Fixed, Fixed),
    pub(crate) scroll_viewport_rect: fn(&World, Entity, Rect, Option<&Style>) -> Rect,
}

/// Demand-installed resource holding the active [`ScrollGutterDriver`]. Absent when no
/// scroll-gutter widget is instantiated, preserving full linker DCE on embedded targets.
pub(crate) struct ScrollGutterRuntime(pub(crate) &'static ScrollGutterDriver);

/// Reserved scroll gutter insets `(right, bottom)` for `entity`.
#[inline]
pub(crate) fn gutter_insets_for(
    world: &World,
    entity: Entity,
    style: Option<&Style>,
) -> (Fixed, Fixed) {
    world
        .resource::<ScrollGutterRuntime>()
        .map_or((Fixed::ZERO, Fixed::ZERO), |rt| {
            (rt.0.gutter_insets_for)(world, entity, style)
        })
}

/// Inner scrollable viewport rect: `rect` inset by `border_inset` and any reserved scroll gutter.
#[inline]
pub(crate) fn scroll_viewport_rect(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> Rect {
    if let Some(rt) = world.resource::<ScrollGutterRuntime>() {
        (rt.0.scroll_viewport_rect)(world, entity, rect, style)
    } else {
        rect.inset_uniform(style.map_or(Fixed::ZERO, Style::border_inset))
    }
}
