//! Resizable two-pane container with deterministic overflow-proof clamping,
//! auto-collapse when one pane is hidden, pointer drag + double-tap reset,
//! and keyboard arrow resizing.

use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::input::{
    KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT, Key, PhysicalKey, PointerButton, PointerCancel,
    PointerDown, PointerMove, PointerUp,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Dimension, Fixed, Point, Rect};
use crate::ui::layout::{
    AlignItems, FlexDirection, LayoutInsets, LayoutStyle, LayoutStyleReader, ResolvedStyle,
    SnapshotNode, StyleLookup, compute_snapshot_subtree, hash_layout_style_with_insets,
};
use crate::ui::prepared_layout::{LayoutParticipant, PreparedLayout};
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{Parent, Style, View};

const DOUBLE_TAP_WINDOW_MS: u32 = 350;

/// Split axis for [`SplitPane`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side-by-side (`left | right`) with a vertical divider handle.
    #[default]
    Horizontal,
    /// Stacked (`top / bottom`) with a horizontal divider handle.
    Vertical,
}

crate::input::event::contract::widget_events! {
    SplitPane;
    RatioChanged as "SplitPaneRatioChanged" { new: Fixed, old: Fixed },
}

/// Resolved logical geometry of a [`SplitPane`]'s first pane, divider handle, and second pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitGeometry {
    pub first: Rect,
    pub handle: Rect,
    pub second: Rect,
    /// `true` when fewer than 2 children are visible (handle collapses to 0, lone pane fills 100%).
    pub collapsed: bool,
}

/// Pure, overflow-proof deterministic layout solver for [`SplitPane`].
///
/// Guarantees `first + handle + second == total` along the split axis even when
/// `min_first + min_second + handle > total`.
#[allow(clippy::too_many_arguments)]
pub fn resolve_split(
    content_rect: Rect,
    direction: SplitDirection,
    ratio: Fixed,
    min_first: Fixed,
    min_second: Fixed,
    handle_size: Fixed,
    first_visible: bool,
    second_visible: bool,
    snap_cells: bool,
) -> SplitGeometry {
    match (first_visible, second_visible) {
        (false, false) => SplitGeometry {
            first: Rect::ZERO,
            handle: Rect::ZERO,
            second: Rect::ZERO,
            collapsed: true,
        },
        (true, false) => SplitGeometry {
            first: content_rect,
            handle: Rect::ZERO,
            second: Rect::ZERO,
            collapsed: true,
        },
        (false, true) => SplitGeometry {
            first: Rect::ZERO,
            handle: Rect::ZERO,
            second: content_rect,
            collapsed: true,
        },
        (true, true) => {
            let total = match direction {
                SplitDirection::Horizontal => content_rect.w,
                SplitDirection::Vertical => content_rect.h,
            }
            .max(Fixed::ZERO);

            let mut handle = handle_size.max(Fixed::ZERO).min(total);
            if snap_cells {
                handle = handle.round().min(total);
            }
            let avail = (total - handle).max(Fixed::ZERO);
            let clamped_ratio = ratio.clamp(Fixed::ZERO, Fixed::ONE);
            let min1 = min_first.max(Fixed::ZERO);
            let min2 = min_second.max(Fixed::ZERO);

            let mut first_len = if min1 + min2 <= avail {
                let max1 = (avail - min2).max(Fixed::ZERO);
                (avail * clamped_ratio).clamp(min1, max1)
            } else if min1 + min2 > Fixed::ZERO {
                // Overflow-proof proportional shrink preserving both panes' relative minima.
                (avail * min1 / (min1 + min2)).clamp(Fixed::ZERO, avail)
            } else {
                Fixed::ZERO
            };
            if snap_cells {
                first_len = first_len.round().clamp(Fixed::ZERO, avail);
                // Re-respect bounds after integer rounding when feasible.
                if min1 + min2 <= avail {
                    let lo = min1.ceil().min(avail);
                    let hi = (avail - min2.ceil()).max(Fixed::ZERO);
                    if lo <= hi {
                        first_len = first_len.clamp(lo, hi);
                    }
                }
            }
            let second_len = (avail - first_len).max(Fixed::ZERO);

            match direction {
                SplitDirection::Horizontal => SplitGeometry {
                    first: Rect::new(content_rect.x, content_rect.y, first_len, content_rect.h),
                    handle: Rect::new(
                        content_rect.x + first_len,
                        content_rect.y,
                        handle,
                        content_rect.h,
                    ),
                    second: Rect::new(
                        content_rect.x + first_len + handle,
                        content_rect.y,
                        second_len,
                        content_rect.h,
                    ),
                    collapsed: false,
                },
                SplitDirection::Vertical => SplitGeometry {
                    first: Rect::new(content_rect.x, content_rect.y, content_rect.w, first_len),
                    handle: Rect::new(
                        content_rect.x,
                        content_rect.y + first_len,
                        content_rect.w,
                        handle,
                    ),
                    second: Rect::new(
                        content_rect.x,
                        content_rect.y + first_len + handle,
                        content_rect.w,
                        second_len,
                    ),
                    collapsed: false,
                },
            }
        }
    }
}

#[inline]
fn rect_contains(r: Rect, x: Fixed, y: Fixed) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// Resizable two-pane container with an implicit draggable divider handle.
///
/// Author two child widgets inside `SplitPane { pane1; pane2 }`. If either child is
/// authored `Hidden`, the handle collapses to 0 and the remaining pane fills 100%.
/// Drag the handle to resize, double-tap the handle to reset to `default_ratio`, or
/// attach `[Focusable]` and use arrow keys (`Left`/`Right` or `Up`/`Down`) to step by `step`.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPane {
    #[property(layout)]
    pub orientation: SplitDirection,
    #[property(layout)]
    pub ratio: Fixed,
    #[property]
    pub default_ratio: Fixed,
    #[property(layout)]
    pub min_first: Fixed,
    #[property(layout)]
    pub min_second: Fixed,
    /// Handle thickness (`0` = auto: GUI 4px, TUI 1 cell).
    #[property(layout)]
    pub handle_size: Fixed,
    #[property]
    pub step: Fixed,
    #[property]
    pub handle_color: ThemedColor,
    #[property]
    pub active_handle_color: ThemedColor,
}

#[mirui::native]
impl Default for SplitPane {
    fn default() -> Self {
        Self::horizontal()
    }
}

impl SplitPane {
    pub fn horizontal() -> Self {
        Self {
            orientation: SplitDirection::Horizontal,
            ratio: Fixed::from_f32(0.5),
            default_ratio: Fixed::from_f32(0.5),
            min_first: Fixed::ZERO,
            min_second: Fixed::ZERO,
            handle_size: Fixed::ZERO,
            step: Fixed::from_f32(0.05),
            handle_color: ThemedColor::Token(ColorToken::Outline),
            active_handle_color: ThemedColor::Token(ColorToken::Primary),
        }
    }

    pub fn vertical() -> Self {
        Self {
            orientation: SplitDirection::Vertical,
            ..Self::horizontal()
        }
    }

    pub fn with_ratio(mut self, ratio: impl Into<Fixed>) -> Self {
        self.ratio = ratio.into().clamp(Fixed::ZERO, Fixed::ONE);
        self
    }

    pub fn with_default_ratio(mut self, ratio: impl Into<Fixed>) -> Self {
        self.default_ratio = ratio.into().clamp(Fixed::ZERO, Fixed::ONE);
        self
    }

    pub fn with_min_first(mut self, min: impl Into<Fixed>) -> Self {
        self.min_first = min.into().max(Fixed::ZERO);
        self
    }

    pub fn with_min_second(mut self, min: impl Into<Fixed>) -> Self {
        self.min_second = min.into().max(Fixed::ZERO);
        self
    }

    pub fn with_handle_size(mut self, size: impl Into<Fixed>) -> Self {
        self.handle_size = size.into().max(Fixed::ZERO);
        self
    }

    pub fn with_step(mut self, step: impl Into<Fixed>) -> Self {
        self.step = step.into().max(Fixed::ZERO);
        self
    }

    pub fn with_handle_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.handle_color = color.into();
        self
    }

    pub fn with_active_handle_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.active_handle_color = color.into();
        self
    }

    pub fn build(orientation: SplitDirection) -> SplitPaneBuilder {
        let split = match orientation {
            SplitDirection::Horizontal => SplitPane::horizontal(),
            SplitDirection::Vertical => SplitPane::vertical(),
        };
        SplitPaneBuilder {
            split,
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// Resolve effective handle thickness (`handle_size == 0` -> TUI 1 cell, GUI 4px).
    pub fn resolved_handle_size(&self, line_height: Fixed) -> Fixed {
        if self.handle_size > Fixed::ZERO {
            return self.handle_size;
        }
        if line_height <= Fixed::ONE {
            Fixed::ONE
        } else {
            Fixed::from_int(4)
        }
    }
}

pub struct SplitPaneBuilder<P = (), B = (), S = ()> {
    split: SplitPane,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> SplitPaneBuilder<P, B, S> {
    pub fn ratio(mut self, ratio: impl Into<Fixed>) -> Self {
        self.split.ratio = ratio.into().clamp(Fixed::ZERO, Fixed::ONE);
        self
    }

    pub fn default_ratio(mut self, ratio: impl Into<Fixed>) -> Self {
        self.split.default_ratio = ratio.into().clamp(Fixed::ZERO, Fixed::ONE);
        self
    }

    pub fn min_first(mut self, min: impl Into<Fixed>) -> Self {
        self.split.min_first = min.into().max(Fixed::ZERO);
        self
    }

    pub fn min_second(mut self, min: impl Into<Fixed>) -> Self {
        self.split.min_second = min.into().max(Fixed::ZERO);
        self
    }

    pub fn handle_size(mut self, size: impl Into<Fixed>) -> Self {
        self.split.handle_size = size.into().max(Fixed::ZERO);
        self
    }

    pub fn step(mut self, step: impl Into<Fixed>) -> Self {
        self.split.step = step.into().max(Fixed::ZERO);
        self
    }

    pub fn handle_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.split.handle_color = color.into();
        self
    }

    pub fn active_handle_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.split.active_handle_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(SplitPaneBuilder, SplitPane, data(split));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for SplitPaneBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.split);
        ((self.style, self.properties), self.bindings)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SplitPaneLayoutKey {
    pub orientation: SplitDirection,
    pub ratio: Fixed,
    pub min_first: Fixed,
    pub min_second: Fixed,
    pub handle_size: Fixed,
}

impl SplitPaneLayoutKey {
    #[inline]
    fn from_split(split: &SplitPane) -> Self {
        Self {
            orientation: split.orientation,
            ratio: split.ratio,
            min_first: split.min_first,
            min_second: split.min_second,
            handle_size: split.handle_size,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SplitPaneState {
    pub content_rect: Rect,
    pub handle_rect: Rect,
    pub layout_key: SplitPaneLayoutKey,
    pub resolved_handle_size: Fixed,
    pub snap_cells: bool,
    pub collapsed: bool,
    pub hovered: bool,
    pub dragging: bool,
    pub last_tap_ms: Option<u32>,
    pub grab_offset: Fixed,
}

impl Default for SplitPaneState {
    fn default() -> Self {
        Self {
            content_rect: Rect::ZERO,
            handle_rect: Rect::ZERO,
            layout_key: SplitPaneLayoutKey {
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::HALF,
                min_first: Fixed::ZERO,
                min_second: Fixed::ZERO,
                handle_size: Fixed::ZERO,
            },
            resolved_handle_size: Fixed::ZERO,
            snap_cells: false,
            collapsed: false,
            hovered: false,
            dragging: false,
            last_tap_ms: None,
            grab_offset: Fixed::ZERO,
        }
    }
}

impl crate::ecs::Component for SplitPaneState {}

#[derive(Default)]
pub(crate) struct SplitPanePlan {
    entities: Vec<Entity>,
    split_revision: u64,
    parent_revision: u64,
    valid: bool,
}

fn resolve_line_height(world: &World, entity: Entity) -> Fixed {
    let fallback = Style::default();
    let style = world.get::<Style>(entity).unwrap_or(&fallback);
    crate::ui::render_system::resolve_inherited_line_height(world, entity, style)
}

pub(crate) fn layout_style(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    if let Some(split) = world.get::<SplitPane>(entity) {
        let lh = resolve_line_height(world, entity);
        let handle_gap = split.resolved_handle_size(lh);
        match split.orientation {
            SplitDirection::Horizontal => {
                layout.direction = FlexDirection::Row;
                layout.column_gap = Dimension::Px(handle_gap);
                layout.row_gap = Dimension::Px(Fixed::ZERO);
            }
            SplitDirection::Vertical => {
                layout.direction = FlexDirection::Column;
                layout.column_gap = Dimension::Px(Fixed::ZERO);
                layout.row_gap = Dimension::Px(handle_gap);
            }
        }
        layout.wrap = crate::ui::layout::FlexWrap::NoWrap;
        layout.justify = crate::ui::layout::JustifyContent::FlexStart;
        layout.align = AlignItems::Stretch;
    }
}

impl LayoutParticipant for SplitPanePlan {
    fn active(world: &World) -> bool {
        world.storage::<SplitPane>().is_some_and(|s| !s.is_empty())
    }

    fn needed(world: &World) -> bool {
        // Once reconciled with matching layout inputs, visual-only frames (spinner ticks,
        // handle hover, canvas repaints, scroll offsets, hidden tabs) do not need
        // prepared-layout re-entry. Any layout-affecting SplitPane change or fresh mount
        // triggers reconciliation immediately.
        let Some(splits) = world.storage::<SplitPane>() else {
            return false;
        };
        splits.entities().iter().any(|&entity| {
            !crate::ui::branch::is_authored_hidden_in_tree(world, entity)
                && world.get::<SplitPane>(entity).is_some_and(|split| {
                    world.get::<SplitPaneState>(entity).is_none_or(|state| {
                        state.layout_key != SplitPaneLayoutKey::from_split(split)
                    })
                })
        })
    }

    fn prepare(&mut self, world: &World, entities: &[Entity]) -> bool {
        let parent_revision = world.component_revision::<Parent>();
        let split_revision = world.component_membership_revision::<SplitPane>();
        if self.valid
            && self.parent_revision == parent_revision
            && self.split_revision == split_revision
        {
            return false;
        }
        self.parent_revision = parent_revision;
        self.split_revision = split_revision;
        self.valid = true;
        self.entities.clear();
        self.entities.extend(
            entities
                .iter()
                .copied()
                .filter(|&e| world.has::<SplitPane>(e)),
        );
        true
    }

    fn has_geometry(&self) -> bool {
        !self.entities.is_empty()
    }

    fn needs_geometry(&self, entity: Entity) -> bool {
        self.entities.contains(&entity)
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }

    fn reconcile(
        &mut self,
        world: &mut World,
        layout: &mut PreparedLayout<'_>,
    ) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
        reconcile_splits(world, layout, self)
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

fn expected_pane_cross_size(
    dim: Dimension,
    min_d: Dimension,
    max_d: Dimension,
    intrinsic: Option<Fixed>,
    avail: Fixed,
) -> Option<Fixed> {
    let base = match dim {
        Dimension::Auto => avail,
        Dimension::Px(_) | Dimension::Percent(_) => dim.resolve(avail)?,
        Dimension::Content => intrinsic?,
        Dimension::Em(_) => return None,
    };
    let resolve_bound = |d: Dimension| -> Option<Option<Fixed>> {
        match d {
            Dimension::Auto => Some(None),
            Dimension::Px(_) | Dimension::Percent(_) => Some(d.resolve(avail)),
            Dimension::Content => Some(intrinsic),
            Dimension::Em(_) => None,
        }
    };
    let min_v = resolve_bound(min_d)?;
    let max_v = resolve_bound(max_d)?;
    let mut size = base.max(Fixed::ZERO);
    if let Some(hi) = max_v {
        size = size.min(hi.max(Fixed::ZERO));
    }
    if let Some(lo) = min_v {
        size = size.max(lo.max(Fixed::ZERO));
    }
    Some(size)
}

struct PaneOverrideLookup<'a> {
    base: LayoutStyleReader<'a>,
    pane_entity: Entity,
    pane_style: LayoutStyle,
}

impl StyleLookup for PaneOverrideLookup<'_> {
    #[inline]
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        if entity == self.pane_entity {
            ResolvedStyle::Ref(&self.pane_style)
        } else {
            self.base.style(entity)
        }
    }

    #[inline]
    fn insets(&self, entity: Entity) -> LayoutInsets {
        self.base.insets(entity)
    }

    #[inline]
    fn child_corner(&self, entity: Entity) -> crate::ui::layout::contour::ChildCorner {
        self.base.child_corner(entity)
    }
}

fn reconcile_splits(
    world: &mut World,
    layout: &mut PreparedLayout<'_>,
    plan: &SplitPanePlan,
) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
    if plan.entities.is_empty() {
        return Ok(PropertyChange::Unchanged);
    }
    let mut changed = PropertyChange::Unchanged;

    // `plan.entities` preserves pre-order traversal so outer SplitPanes settle before nested ones.
    for &entity in &plan.entities {
        let Some(split) = world.get::<SplitPane>(entity).copied() else {
            continue;
        };
        let lh = resolve_line_height(world, entity);
        let snap_cells = lh <= Fixed::ONE;
        let handle_size = split.resolved_handle_size(lh);
        let prev_state = world.get::<SplitPaneState>(entity).copied();

        let Some(node_idx) = layout.paths.node_index(layout.tree, entity) else {
            continue;
        };
        let (
            container_style_changed,
            auto_sized_split,
            node_origin,
            content,
            first_child,
            child_count,
        ) = {
            let styles = LayoutStyleReader::new(world);
            let effective = styles.style(entity);
            let insets = styles.insets(entity);
            let expected_hash = hash_layout_style_with_insets(&effective, insets);
            let node = layout.tree.node_mut(node_idx);
            let style_changed = node.style_hash != expected_hash;
            if style_changed {
                node.set_style_with_hash(&effective, expected_hash);
            }
            let auto_sized =
                effective.width == Dimension::Auto || effective.height == Dimension::Auto;
            let origin = Point::new(node.rect.x, node.rect.y);
            let content = node.content_rect(effective.padding, insets);
            (
                style_changed,
                auto_sized,
                origin,
                content,
                node.first_child,
                node.child_count(),
            )
        };
        let geom = resolve_split(
            content,
            split.orientation,
            split.ratio,
            split.min_first,
            split.min_second,
            handle_size,
            child_count >= 1,
            child_count >= 2,
            snap_cells,
        );
        let local_content = Rect::new(
            content.x - node_origin.x,
            content.y - node_origin.y,
            content.w,
            content.h,
        );
        let cross_axis_changed = prev_state.is_none_or(|state| {
            state.layout_key.orientation != split.orientation
                || match split.orientation {
                    SplitDirection::Horizontal => state.content_rect.h != local_content.h,
                    SplitDirection::Vertical => state.content_rect.w != local_content.w,
                }
        });

        let pane_matches =
            |child: &SnapshotNode, child_style: &LayoutStyle, target: Rect| match split.orientation
            {
                SplitDirection::Horizontal => {
                    if child.rect.x != target.x
                        || child.rect.y != target.y
                        || child.rect.w != target.w
                    {
                        return false;
                    }
                    match expected_pane_cross_size(
                        child_style.height,
                        child_style.min_height,
                        child_style.max_height,
                        child.intrinsic_height(),
                        target.h,
                    ) {
                        Some(exp_h) => child.rect.h == exp_h,
                        None => !cross_axis_changed,
                    }
                }
                SplitDirection::Vertical => {
                    if child.rect.x != target.x
                        || child.rect.y != target.y
                        || child.rect.h != target.h
                    {
                        return false;
                    }
                    match expected_pane_cross_size(
                        child_style.width,
                        child_style.min_width,
                        child_style.max_width,
                        child.intrinsic_width(),
                        target.w,
                    ) {
                        Some(exp_w) => child.rect.w == exp_w,
                        None => !cross_axis_changed,
                    }
                }
            };

        let layout_pane = |world: &mut World,
                           tree: &mut crate::ui::layout::SnapshotTree,
                           child_idx: u32,
                           target: Rect|
         -> Result<bool, crate::ui::render_system::TextLayoutFailure> {
            let child_entity = tree.node(child_idx).entity;
            let mut pane_style = {
                let styles = LayoutStyleReader::new(world);
                let style = styles.style(child_entity);
                if pane_matches(tree.node(child_idx), &style, target) {
                    return Ok(false);
                }
                *style
            };
            // Apply the resolved main-axis span (and Stretch cross-axis when Auto) through a
            // stack-allocated `StyleLookup` wrapper so `compute_snapshot_subtree` resolves
            // `child.rect` to `target` immediately on Pass 0 (including nested `SplitPane`s)
            // without mutating `World` or `SnapshotNode::style_hash`.
            match split.orientation {
                SplitDirection::Horizontal => {
                    pane_style.width = Dimension::Px(target.w);
                    pane_style.min_width = Dimension::ZERO;
                    pane_style.max_width = Dimension::Auto;
                    if pane_style.height == Dimension::Auto {
                        pane_style.height = Dimension::Px(target.h);
                    }
                }
                SplitDirection::Vertical => {
                    pane_style.height = Dimension::Px(target.h);
                    pane_style.min_height = Dimension::ZERO;
                    pane_style.max_height = Dimension::Auto;
                    if pane_style.width == Dimension::Auto {
                        pane_style.width = Dimension::Px(target.w);
                    }
                }
            }
            pane_style.grow = Fixed::ZERO;
            pane_style.shrink = Fixed::ZERO;
            {
                let base = LayoutStyleReader::new(world);
                let env = base.env(Rect::ZERO);
                let lookup = PaneOverrideLookup {
                    base,
                    pane_entity: child_entity,
                    pane_style,
                };
                compute_snapshot_subtree(
                    tree, child_idx, &lookup, env, target.x, target.y, target.w, target.h,
                );
            }
            if crate::ui::render_system::layout_text_subtree_snapshot(tree, child_idx, world)? {
                let base = LayoutStyleReader::new(world);
                let env = base.env(Rect::ZERO);
                let lookup = PaneOverrideLookup {
                    base,
                    pane_entity: child_entity,
                    pane_style,
                };
                compute_snapshot_subtree(
                    tree, child_idx, &lookup, env, target.x, target.y, target.w, target.h,
                );
            }
            Ok(true)
        };

        let mut subtree_changed = false;
        if child_count == 1 {
            subtree_changed = layout_pane(world, layout.tree, first_child, geom.first)?;
        } else if child_count >= 2 {
            let mut updated = layout_pane(world, layout.tree, first_child, geom.first)?;
            updated |= layout_pane(world, layout.tree, first_child + 1, geom.second)?;
            subtree_changed = updated;
        }

        // Store `content_rect` and `handle_rect` in entity-local coordinates so painting and
        // pointer hit-testing remain exact inside scrolled or transformed containers.
        let local_handle = Rect::new(
            geom.handle.x - node_origin.x,
            geom.handle.y - node_origin.y,
            geom.handle.w,
            geom.handle.h,
        );
        let layout_key = SplitPaneLayoutKey::from_split(&split);

        let state_changed = match prev_state {
            Some(state) => {
                let diff = state.content_rect != local_content
                    || state.handle_rect != local_handle
                    || state.layout_key != layout_key
                    || state.resolved_handle_size != handle_size
                    || state.snap_cells != snap_cells
                    || state.collapsed != geom.collapsed;
                if diff && let Some(state) = world.get_mut::<SplitPaneState>(entity) {
                    state.content_rect = local_content;
                    state.handle_rect = local_handle;
                    state.layout_key = layout_key;
                    state.resolved_handle_size = handle_size;
                    state.snap_cells = snap_cells;
                    state.collapsed = geom.collapsed;
                    if geom.collapsed {
                        state.hovered = false;
                        state.dragging = false;
                    }
                }
                diff
            }
            None => {
                world.insert(
                    entity,
                    SplitPaneState {
                        content_rect: local_content,
                        handle_rect: local_handle,
                        layout_key,
                        resolved_handle_size: handle_size,
                        snap_cells,
                        collapsed: geom.collapsed,
                        ..Default::default()
                    },
                );
                true
            }
        };

        if container_style_changed && auto_sized_split {
            world.invalidate(entity);
            changed = changed.merge(PropertyChange::Layout);
        } else if subtree_changed {
            crate::ui::render_system::write_computed_rects_subtree(layout.tree, node_idx, world);
            crate::ui::layout_geometry::publish_subtree(
                world,
                layout.tree,
                entity,
                layout.paths,
                layout.viewport,
            );
            world.invalidate_subtree_visual(entity);
            changed = changed.merge(PropertyChange::Transform);
        } else if state_changed || container_style_changed {
            world.invalidate_visual(entity);
            changed = changed.merge(PropertyChange::Transform);
        }
    }

    Ok(changed)
}

#[crate::view(
    component = SplitPane,
    name = "SplitPane",
    phase = AfterChildren,
    invalidation = Visual,
    priority = 50,
    input = (
        split_pointer_down::callback(),
        split_pointer_move::callback(),
        split_pointer_up::callback(),
        split_pointer_cancel::callback(),
        split_key::callback(),
    )
)]
fn split_pane_render(
    node: entity!(),
    splits: query!(SplitPane, optional SplitPaneState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some((split, state)) = splits.get(node) else {
        return;
    };
    let Some(state) = state else {
        return;
    };
    if state.collapsed || state.handle_rect.w <= Fixed::ZERO || state.handle_rect.h <= Fixed::ZERO {
        return;
    }
    let paint_rect = paint.rect();
    let handle_rect = Rect::new(
        paint_rect.x + state.handle_rect.x,
        paint_rect.y + state.handle_rect.y,
        state.handle_rect.w,
        state.handle_rect.h,
    );
    let Some(clip) = paint.clip().intersect(&handle_rect) else {
        return;
    };
    let active = state.dragging || state.hovered;
    let color = if active {
        split.active_handle_color
    } else {
        split.handle_color
    }
    .resolve_in(&theme, paint.state());

    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        if lh <= Fixed::ONE {
            if let Some(font) = font {
                let (horizontal, count, ch) = match (split.orientation, active) {
                    (SplitDirection::Horizontal, false) => {
                        (false, handle_rect.h.round().to_int().max(0) as usize, '│')
                    }
                    (SplitDirection::Horizontal, true) => {
                        (false, handle_rect.h.round().to_int().max(0) as usize, '┃')
                    }
                    (SplitDirection::Vertical, false) => {
                        (true, handle_rect.w.round().to_int().max(0) as usize, '─')
                    }
                    (SplitDirection::Vertical, true) => {
                        (true, handle_rect.w.round().to_int().max(0) as usize, '━')
                    }
                };
                if super::cell_helpers::draw_cell_glyph_strip(
                    paint,
                    font,
                    Point::new(handle_rect.x.round(), handle_rect.y.round()),
                    horizontal,
                    count,
                    ch,
                    color,
                    Some(clip),
                ) {
                    return;
                }
            }
        }

        // GUI (or fallback): render a crisp 1px centered hairline at rest inside the
        // full grab zone, expanding into a 2px accent rail + centered micro-grip pill
        // when hovered or dragged.
        let one = Fixed::ONE;
        let two = Fixed::from_int(2);
        match split.orientation {
            SplitDirection::Horizontal => {
                let line_w = if active { two } else { one }.min(handle_rect.w);
                let line_x = handle_rect.x + ((handle_rect.w - line_w) / two).floor();
                let rail = Rect::new(line_x, handle_rect.y, line_w, handle_rect.h);
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: rail,
                        transform: paint.transform(),
                        quad: paint.quad_for(rail),
                        color,
                        radius: Fixed::ZERO,
                        opa: if active { 235 } else { 255 },
                    },
                    clip,
                );
                if active
                    && handle_rect.w >= Fixed::from_int(3)
                    && handle_rect.h >= Fixed::from_int(16)
                {
                    let grip_w = handle_rect.w.min(Fixed::from_int(4));
                    let grip_h = Fixed::from_int(28).min(handle_rect.h / two);
                    let grip = Rect::new(
                        handle_rect.x + ((handle_rect.w - grip_w) / two).floor(),
                        handle_rect.y + ((handle_rect.h - grip_h) / two).floor(),
                        grip_w,
                        grip_h,
                    );
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: grip,
                            transform: paint.transform(),
                            quad: paint.quad_for(grip),
                            color,
                            radius: grip_w / two,
                            opa: 255,
                        },
                        clip,
                    );
                }
            }
            SplitDirection::Vertical => {
                let line_h = if active { two } else { one }.min(handle_rect.h);
                let line_y = handle_rect.y + ((handle_rect.h - line_h) / two).floor();
                let rail = Rect::new(handle_rect.x, line_y, handle_rect.w, line_h);
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: rail,
                        transform: paint.transform(),
                        quad: paint.quad_for(rail),
                        color,
                        radius: Fixed::ZERO,
                        opa: if active { 235 } else { 255 },
                    },
                    clip,
                );
                if active
                    && handle_rect.h >= Fixed::from_int(3)
                    && handle_rect.w >= Fixed::from_int(16)
                {
                    let grip_h = handle_rect.h.min(Fixed::from_int(4));
                    let grip_w = Fixed::from_int(28).min(handle_rect.w / two);
                    let grip = Rect::new(
                        handle_rect.x + ((handle_rect.w - grip_w) / two).floor(),
                        handle_rect.y + ((handle_rect.h - grip_h) / two).floor(),
                        grip_w,
                        grip_h,
                    );
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: grip,
                            transform: paint.transform(),
                            quad: paint.quad_for(grip),
                            color,
                            radius: grip_h / two,
                            opa: 255,
                        },
                        clip,
                    );
                }
            }
        }
    });
}

fn effective_ratio_for_pointer(
    split: &SplitPane,
    state: &SplitPaneState,
    pointer: Point,
    snap_cells: bool,
) -> Fixed {
    let (start, total, handle, ptr_axis) = match split.orientation {
        SplitDirection::Horizontal => (
            state.content_rect.x,
            state.content_rect.w,
            state.handle_rect.w,
            pointer.x - state.grab_offset,
        ),
        SplitDirection::Vertical => (
            state.content_rect.y,
            state.content_rect.h,
            state.handle_rect.h,
            pointer.y - state.grab_offset,
        ),
    };
    let avail = (total - handle).max(Fixed::ZERO);
    if avail <= Fixed::ZERO {
        return split.ratio;
    }
    let min1 = split.min_first.max(Fixed::ZERO);
    let min2 = split.min_second.max(Fixed::ZERO);
    let mut desired = (ptr_axis - start).clamp(Fixed::ZERO, avail);
    if min1 + min2 <= avail {
        let max1 = (avail - min2).max(Fixed::ZERO);
        desired = desired.clamp(min1, max1);
    }
    if snap_cells {
        desired = desired.round().clamp(Fixed::ZERO, avail);
    }
    (desired / avail).clamp(Fixed::ZERO, Fixed::ONE)
}

#[crate::event]
fn split_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    splits: query!(mut SplitPane, mut SplitPaneState),
    clock: res!(optional crate::ecs::time::MonoClock),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some((mut split, mut state)) = splits.get(node) else {
        return false;
    };
    if state.collapsed || !rect_contains(state.handle_rect, input.local_x, input.local_y) {
        return false;
    }

    let now_ms = clock
        .as_deref()
        .map_or(0, crate::ecs::time::MonoClock::now_ms);
    let is_double_tap = state
        .last_tap_ms
        .is_some_and(|prev| now_ms.wrapping_sub(prev) <= DOUBLE_TAP_WINDOW_MS);

    if is_double_tap {
        state.last_tap_ms = None;
        state.dragging = false;
        let old = split.ratio;
        let new = split.default_ratio.clamp(Fixed::ZERO, Fixed::ONE);
        if new != old {
            split.ratio = new;
            commands.emit(node, RatioChanged { new, old });
        }
        return true;
    }

    state.last_tap_ms = Some(now_ms);
    let was_active = state.dragging || state.hovered;
    state.dragging = true;
    state.hovered = true;
    state.grab_offset = match split.orientation {
        SplitDirection::Horizontal => input.local_x - state.handle_rect.x,
        SplitDirection::Vertical => input.local_y - state.handle_rect.y,
    };
    if !was_active {
        commands.apply(node, (), |world, entity, ()| {
            world.invalidate_visual(entity);
            Ok(())
        });
    }
    true
}

#[crate::event]
fn split_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    splits: query!(mut SplitPane, mut SplitPaneState),
    commands: commands!(),
) -> bool {
    let Some((mut split, mut state)) = splits.get(node) else {
        return false;
    };
    if state.collapsed {
        return false;
    }
    if state.dragging {
        let old = split.ratio;
        let new = effective_ratio_for_pointer(
            &split,
            &state,
            Point::new(input.local_x, input.local_y),
            state.snap_cells,
        );
        if new != old {
            split.ratio = new;
            commands.emit(node, RatioChanged { new, old });
        }
        return true;
    }
    let over = rect_contains(state.handle_rect, input.local_x, input.local_y);
    if state.hovered != over {
        state.hovered = over;
        commands.apply(node, (), |world, entity, ()| {
            world.invalidate_visual(entity);
            Ok(())
        });
    }
    false
}

#[crate::event]
fn split_pointer_up(
    node: entity!(),
    input: event!(PointerUp),
    splits: query!(mut SplitPaneState),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some(mut state) = splits.get(node) else {
        return false;
    };
    if !state.dragging {
        return false;
    }
    state.dragging = false;
    state.hovered = rect_contains(state.handle_rect, input.local_x, input.local_y);
    commands.apply(node, (), |world, entity, ()| {
        world.invalidate_visual(entity);
        Ok(())
    });
    true
}

#[crate::event]
fn split_pointer_cancel(
    node: entity!(),
    _input: event!(PointerCancel),
    splits: query!(mut SplitPaneState),
    commands: commands!(),
) -> bool {
    let Some(mut state) = splits.get(node) else {
        return false;
    };
    if !state.dragging && !state.hovered {
        return false;
    }
    state.dragging = false;
    state.hovered = false;
    commands.apply(node, (), |world, entity, ()| {
        world.invalidate_visual(entity);
        Ok(())
    });
    true
}

#[crate::event]
fn split_key(
    node: entity!(),
    input: event!(Key),
    splits: query!(mut SplitPane, optional SplitPaneState),
    commands: commands!(),
) -> bool {
    if !input.pressed {
        return false;
    }
    let Some((mut split, state)) = splits.get(node) else {
        return false;
    };
    if state.is_some_and(|s| s.collapsed) {
        return false;
    }
    let delta = match split.orientation {
        SplitDirection::Horizontal => {
            if matches!(input.physical, Some(PhysicalKey::ArrowLeft)) || input.code == KEY_LEFT {
                Some(-split.step)
            } else if matches!(input.physical, Some(PhysicalKey::ArrowRight))
                || input.code == KEY_RIGHT
            {
                Some(split.step)
            } else {
                None
            }
        }
        SplitDirection::Vertical => {
            if matches!(input.physical, Some(PhysicalKey::ArrowUp)) {
                Some(-split.step)
            } else if matches!(input.physical, Some(PhysicalKey::ArrowDown)) {
                Some(split.step)
            } else {
                None
            }
        }
    };
    let next = if let Some(d) = delta {
        (split.ratio + d).clamp(Fixed::ZERO, Fixed::ONE)
    } else if matches!(input.physical, Some(PhysicalKey::Home)) || input.code == KEY_HOME {
        Fixed::ZERO
    } else if matches!(input.physical, Some(PhysicalKey::End)) || input.code == KEY_END {
        Fixed::ONE
    } else {
        return false;
    };

    let old = split.ratio;
    if next != old {
        split.ratio = next;
        commands.emit(node, RatioChanged { new: next, old });
    }
    true
}

pub(crate) struct SplitPaneDriver {
    pub(crate) clear_stale_hover: fn(&mut World, Option<Entity>),
    pub(crate) has_split_pane: fn(&World, Entity) -> bool,
}

/// Demand-installed runtime handle keeping [`SplitPane`] hover cleanup and type
/// queries dead-code eliminated in binaries that never construct a [`SplitPane`].
pub(crate) struct SplitPaneRuntime(pub(crate) &'static SplitPaneDriver);

static SPLIT_PANE_DRIVER: SplitPaneDriver = SplitPaneDriver {
    clear_stale_hover: clear_stale_hover_impl,
    has_split_pane: has_split_pane_impl,
};

pub(crate) fn install_runtime(world: &mut World) {
    if world.resource::<SplitPaneRuntime>().is_none() {
        world.insert_resource(SplitPaneRuntime(&SPLIT_PANE_DRIVER));
    }
}

#[inline]
pub(crate) fn is_split_pane(world: &World, entity: Entity) -> bool {
    let Some(runtime) = world.resource::<SplitPaneRuntime>() else {
        return false;
    };
    (runtime.0.has_split_pane)(world, entity)
}

fn has_split_pane_impl(world: &World, entity: Entity) -> bool {
    world.has::<SplitPane>(entity)
}

#[inline]
pub(crate) fn clear_stale_hover(world: &mut World, target: Option<Entity>) {
    if let Some(clear) = world
        .resource::<SplitPaneRuntime>()
        .map(|rt| rt.0.clear_stale_hover)
    {
        clear(world, target);
    }
}

fn clear_stale_hover_impl(world: &mut World, target: Option<Entity>) {
    let any_hovered = world
        .storage::<SplitPaneState>()
        .is_some_and(|states| states.iter().any(|(_, s)| s.hovered && !s.dragging));
    if !any_hovered {
        return;
    }
    let mut index = 0usize;
    while let Some(entity) = world
        .storage::<SplitPaneState>()
        .and_then(|s| s.entities().get(index))
        .copied()
    {
        index += 1;
        let should_clear = world.get::<SplitPaneState>(entity).is_some_and(|state| {
            state.hovered
                && !state.dragging
                && !target.is_some_and(|t| crate::ui::branch::is_in_subtree(world, entity, t))
        });
        if should_clear {
            if let Some(state) = world.get_mut::<SplitPaneState>(entity) {
                state.hovered = false;
            }
            world.invalidate_visual(entity);
        }
    }
}

fn prepare(world: &mut World, _entity: Entity) -> bool {
    install_runtime(world);
    world.watch_component_revision::<SplitPane>();
    world.watch_component_revision::<Parent>();
    world.watch_component_in_group::<SplitPane>(crate::ecs::world::RevisionGroup::Geometry);
    world.watch_component_in_group::<SplitPane>(crate::ecs::world::RevisionGroup::NonStyleGeometry);
    false
}

fn retire(world: &mut World, entity: Entity) {
    if !world.has::<SplitPane>(entity) {
        world.remove::<SplitPaneState>(entity);
    }
}

fn active_split_drag_cursor(world: &World) -> Option<crate::surface::CursorIcon> {
    let states = world.storage::<SplitPaneState>()?;
    for (entity, state) in states.iter() {
        if !state.collapsed
            && state.dragging
            && let Some(split) = world.get::<SplitPane>(entity)
        {
            return Some(match split.orientation {
                SplitDirection::Horizontal => crate::surface::CursorIcon::ColResize,
                SplitDirection::Vertical => crate::surface::CursorIcon::RowResize,
            });
        }
    }
    None
}

fn resolve_split_pane_cursor(
    world: &World,
    entity: Entity,
    _is_start: bool,
    _enabled: bool,
    _pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    let state = world.get::<SplitPaneState>(entity)?;
    if state.collapsed || (!state.dragging && !state.hovered) {
        return None;
    }
    let split = world.get::<SplitPane>(entity)?;
    Some(match split.orientation {
        SplitDirection::Horizontal => crate::surface::CursorIcon::ColResize,
        SplitDirection::Vertical => crate::surface::CursorIcon::RowResize,
    })
}

pub(crate) use split_pane_render::declaration as view_declaration;

pub fn view() -> View {
    split_pane_render::view()
        .with_setup(install_runtime)
        .with_layout_style(layout_style)
        .with_cursor(resolve_split_pane_cursor)
        .with_active_cursor(active_split_drag_cursor)
        .with_font_metric_layout()
        .with_prepared_layout::<SplitPanePlan>()
        .with_attach(|scope| {
            let entity = scope.parent();
            prepare(scope.world_mut(), entity);
        })
        .with_reconcile(prepare)
        .with_retire(retire)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/split_pane.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/widgets/split_pane.rs"]
mod kani_proofs;
