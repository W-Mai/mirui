use crate::ecs::{Entity, World};
use crate::types::{Fixed, Rect};
use crate::ui::Style;

pub mod flex;
pub(crate) mod math;
pub mod node;
pub(crate) mod paths;
pub(crate) mod snapshot;
pub(crate) mod snapshot_flex;
pub(crate) mod solve;

pub use flex::compute_layout;
pub(crate) use node::LayoutFlags;
pub use node::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutNode, LayoutStyle, Padding, Position,
};
#[cfg(any(test, kani))]
pub(crate) use snapshot::hash_layout_style;
pub(crate) use snapshot::{
    LayoutInsets, LayoutStyleReader, ParkedArena, ParkedRoot, ResolvedStyle, SafeAreaTable,
    SnapshotNode, SnapshotTree, StyleLookup, hash_layout_style_with_insets,
};
pub(crate) use snapshot_flex::{compute_snapshot_layout, compute_snapshot_subtree};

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
