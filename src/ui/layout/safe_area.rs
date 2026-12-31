//! Tree-propagated safe-area insets and contour metadata table (`SafeAreaTable`)
//! plus outward `IgnoreSafeArea` rect expansion.

use alloc::vec::Vec;
use core::cell::Cell;

use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::surface::{
    DisplayContour, SafeAreaInsets, SafeAreaSignal, ScreenInsetsSignal, ScreenRadiusSignal,
};
use crate::types::{Dimension, Fixed, Point};
use crate::ui::{
    ConcentricRadius, FollowContour, IgnoreSafeArea, SafeAreaMode, SafeAreaPadding, Style,
};

use super::style::mix_hash;
use super::tree::{SnapshotNode, SnapshotTree};

/// Resolved per-edge safe-area padding policy for a node in [`SafeAreaTable`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EdgeSafePolicy {
    pub(crate) top: Option<SafeAreaMode>,
    pub(crate) right: Option<SafeAreaMode>,
    pub(crate) bottom: Option<SafeAreaMode>,
    pub(crate) left: Option<SafeAreaMode>,
}

impl EdgeSafePolicy {
    #[inline]
    pub(crate) const fn any(&self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }

    #[inline]
    pub(crate) const fn from_padding(padding: Option<SafeAreaPadding>) -> Self {
        match padding {
            Some(p) => Self {
                top: if p.top { Some(p.mode) } else { None },
                right: if p.right { Some(p.mode) } else { None },
                bottom: if p.bottom { Some(p.mode) } else { None },
                left: if p.left { Some(p.mode) } else { None },
            },
            None => Self {
                top: None,
                right: None,
                bottom: None,
                left: None,
            },
        }
    }

    #[inline]
    pub(crate) const fn for_root(
        ignore: Option<IgnoreSafeArea>,
        padding: Option<SafeAreaPadding>,
    ) -> Self {
        let ig = match ignore {
            Some(i) => i,
            None => IgnoreSafeArea {
                top: false,
                right: false,
                bottom: false,
                left: false,
            },
        };
        let explicit = Self::from_padding(padding);
        Self {
            top: match explicit.top {
                Some(mode) => Some(mode),
                None if !ig.top => Some(SafeAreaMode::Minimum),
                None => None,
            },
            right: match explicit.right {
                Some(mode) => Some(mode),
                None if !ig.right => Some(SafeAreaMode::Minimum),
                None => None,
            },
            bottom: match explicit.bottom {
                Some(mode) => Some(mode),
                None if !ig.bottom => Some(SafeAreaMode::Minimum),
                None => None,
            },
            left: match explicit.left {
                Some(mode) => Some(mode),
                None if !ig.left => Some(SafeAreaMode::Minimum),
                None => None,
            },
        }
    }
}

/// Per-node propagated safe-area state computed per layout snapshot in BFS order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NodeSafeArea {
    /// Unconsumed surface safe-area insets inherited from ancestors BEFORE this node's own
    /// outward [`IgnoreSafeArea`] expansion (used when measuring this node inside its parent).
    pub(crate) measure_available: SafeAreaInsets,
    /// Unconsumed surface safe-area insets available to this node's [`SafeAreaPadding`]
    /// AFTER committing its own abutting outward expansion (used when placing children and
    /// publishing post-layout geometry).
    pub(crate) place_available: SafeAreaInsets,
    /// Ancestor-consumed safe-area insets this node may expand across via [`IgnoreSafeArea`].
    pub(crate) expand: SafeAreaInsets,
}

#[derive(Clone, Copy, Debug)]
struct NodeSafeMeta {
    entity: Entity,
    first_child: u32,
    child_count: u16,
    in_scroll_x: bool,
    in_scroll_y: bool,
    outer_radius: Fixed,
    child_outer_radius: Fixed,
    ignore: Option<IgnoreSafeArea>,
    ignore_stop: SafeAreaInsets,
    consume_cap: SafeAreaInsets,
    policy: EdgeSafePolicy,
    follow_contour: Option<FollowContour>,
}

/// Reusable zero-per-frame-allocation table of propagated safe-area and contour state
/// indexed by [`SnapshotTree`] BFS node index.
#[derive(Default)]
pub(crate) struct SafeAreaTable {
    surface: SafeAreaInsets,
    bezel: SafeAreaInsets,
    contour: DisplayContour,
    meta: Vec<NodeSafeMeta>,
    entries: Vec<Cell<NodeSafeArea>>,
    entity_to_idx: Vec<u32>,
    incoming: Vec<Cell<(SafeAreaInsets, SafeAreaInsets)>>,
    scroll_in: Vec<Point>,
    scroll_out: Vec<Point>,
    contour_scrollers: Vec<Entity>,
    measuring: Cell<bool>,
    has_expand: bool,
    has_contour: bool,
}

impl SafeAreaTable {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub(crate) fn has_expand(&self) -> bool {
        self.has_expand
    }

    #[inline]
    pub(crate) fn has_contour(&self) -> bool {
        self.has_contour
    }

    #[inline]
    pub(crate) fn display_contour(&self) -> Option<DisplayContour> {
        (self.has_contour && self.contour.is_rounded()).then_some(self.contour)
    }

    #[inline]
    pub(crate) fn contour_origin(&self) -> Point {
        Point::new(self.bezel.left, self.bezel.top)
    }

    #[inline]
    pub(crate) fn follow_contour(&self, node_idx: usize) -> Option<FollowContour> {
        self.meta.get(node_idx).and_then(|m| m.follow_contour)
    }

    #[inline]
    pub(crate) fn node_in_scroll_x(&self, node_idx: usize) -> bool {
        self.meta.get(node_idx).is_some_and(|m| m.in_scroll_x)
    }

    #[inline]
    pub(crate) fn node_in_scroll_y(&self, node_idx: usize) -> bool {
        self.meta.get(node_idx).is_some_and(|m| m.in_scroll_y)
    }

    #[inline]
    pub(crate) fn node_outer_radius(&self, node_idx: usize) -> Fixed {
        self.meta
            .get(node_idx)
            .map_or(Fixed::ZERO, |m| m.outer_radius)
    }

    #[inline]
    pub(crate) fn children_outer_radius(&self, node_idx: usize) -> Fixed {
        self.meta
            .get(node_idx)
            .map_or(Fixed::ZERO, |m| m.child_outer_radius)
    }

    #[inline]
    pub(crate) fn viewport_scroll(&self, node_idx: usize) -> Point {
        self.scroll_in.get(node_idx).copied().unwrap_or(Point::ZERO)
    }

    #[inline]
    pub(crate) fn children_viewport_scroll(&self, node_idx: usize) -> Point {
        self.scroll_out
            .get(node_idx)
            .copied()
            .unwrap_or(Point::ZERO)
    }

    /// Hash of active `ScrollOffset` values affecting any `FollowContour` subtree.
    /// Returns `0` in O(1) when no `FollowContour` lives inside or on a scroll container.
    pub(crate) fn contour_scroll_hash(&self, world: &World) -> u64 {
        if self.contour_scrollers.is_empty() {
            return 0;
        }
        let Some(offsets) = world.storage::<ScrollOffset>() else {
            return 0;
        };
        let mut h = 0x9e37_79b9_7f4a_7c15_u64;
        for &entity in &self.contour_scrollers {
            let (x, y) = offsets
                .get(entity)
                .map_or((Fixed::ZERO, Fixed::ZERO), |o| (o.x, o.y));
            let id_word = u64::from(entity.id) | (u64::from(entity.generation) << 32);
            let off_word = (x.to_bits() as u32 as u64) | ((y.to_bits() as u32 as u64) << 32);
            h = mix_hash(h, id_word);
            h = mix_hash(h, off_word);
        }
        h
    }

    #[inline]
    pub(crate) fn set_measuring(&self, measuring: bool) {
        self.measuring.set(measuring);
    }

    pub(crate) fn release(&mut self) {
        self.surface = SafeAreaInsets::ZERO;
        self.bezel = SafeAreaInsets::ZERO;
        self.contour = DisplayContour::default();
        self.meta = Vec::new();
        self.entries = Vec::new();
        self.entity_to_idx = Vec::new();
        self.incoming = Vec::new();
        self.scroll_in = Vec::new();
        self.scroll_out = Vec::new();
        self.contour_scrollers = Vec::new();
        self.measuring.set(false);
        self.has_expand = false;
        self.has_contour = false;
    }

    #[inline]
    pub(crate) fn expand(&self, node_idx: usize) -> SafeAreaInsets {
        self.entries
            .get(node_idx)
            .map_or(SafeAreaInsets::ZERO, |e| e.get().expand)
    }

    #[inline]
    pub(crate) fn expand_stop(&self, node_idx: usize) -> SafeAreaInsets {
        self.meta
            .get(node_idx)
            .map_or(SafeAreaInsets::ZERO, |m| m.ignore_stop)
    }

    #[inline]
    pub(crate) fn padding_for(&self, entity: Entity) -> Option<(EdgeSafePolicy, SafeAreaInsets)> {
        let &idx = self.entity_to_idx.get(entity.id as usize)?;
        match (self.meta.get(idx as usize), self.entries.get(idx as usize)) {
            (Some(meta), Some(entry)) if meta.entity == entity && meta.policy.any() => {
                let state = entry.get();
                let insets = if self.measuring.get() {
                    state.measure_available
                } else {
                    state.place_available
                };
                Some((meta.policy, insets))
            }
            _ => None,
        }
    }

    #[inline]
    fn resolve_edge(
        rem: Fixed,
        bleed: Fixed,
        surf: Fixed,
        actual_expand: Fixed,
        apply_pad: bool,
        consume_cap: Fixed,
    ) -> (Fixed, Fixed, Fixed, Fixed) {
        let full_place = (rem + actual_expand).min(surf);
        let measure_avail = if apply_pad {
            rem.min(consume_cap)
        } else {
            rem.min(surf)
        };
        let place_avail = if apply_pad {
            full_place.min(consume_cap)
        } else {
            full_place
        };
        let consumed = if apply_pad { place_avail } else { Fixed::ZERO };
        let child_rem = (full_place - consumed).max(Fixed::ZERO);
        let bleed_after = (bleed - actual_expand).max(Fixed::ZERO);
        let child_bleed = (bleed_after + consumed).min(surf);
        (measure_avail, place_avail, child_rem, child_bleed)
    }

    /// Commit the actual per-edge expansion applied to `node_idx` during placement and
    /// propagate exact unconsumed insets to its children before they lay out.
    pub(crate) fn commit_expand(&self, node_idx: usize, actual_expand: SafeAreaInsets) -> bool {
        let (Some(meta), Some(entry_cell), Some(inc_cell)) = (
            self.meta.get(node_idx),
            self.entries.get(node_idx),
            self.incoming.get(node_idx),
        ) else {
            return false;
        };
        let (rem, bleed) = inc_cell.get();
        let surf = self.surface;
        let (ig_t, ig_r, ig_b, ig_l) = meta.ignore.map_or((false, false, false, false), |i| {
            (i.top, i.right, i.bottom, i.left)
        });

        let (mav_t, pav_t, crem_t, cbl_t) = Self::resolve_edge(
            rem.top,
            bleed.top,
            surf.top,
            actual_expand.top,
            meta.policy.top.is_some(),
            meta.consume_cap.top,
        );
        let (mav_r, pav_r, crem_r, cbl_r) = Self::resolve_edge(
            rem.right,
            bleed.right,
            surf.right,
            actual_expand.right,
            meta.policy.right.is_some(),
            meta.consume_cap.right,
        );
        let (mav_b, pav_b, crem_b, cbl_b) = Self::resolve_edge(
            rem.bottom,
            bleed.bottom,
            surf.bottom,
            actual_expand.bottom,
            meta.policy.bottom.is_some(),
            meta.consume_cap.bottom,
        );
        let (mav_l, pav_l, crem_l, cbl_l) = Self::resolve_edge(
            rem.left,
            bleed.left,
            surf.left,
            actual_expand.left,
            meta.policy.left.is_some(),
            meta.consume_cap.left,
        );

        let next_measure = SafeAreaInsets {
            top: mav_t,
            right: mav_r,
            bottom: mav_b,
            left: mav_l,
        };
        let next_place = SafeAreaInsets {
            top: pav_t,
            right: pav_r,
            bottom: pav_b,
            left: pav_l,
        };
        let next_expand = SafeAreaInsets {
            top: if ig_t {
                (bleed.top - meta.ignore_stop.top).max(Fixed::ZERO)
            } else {
                Fixed::ZERO
            },
            right: if ig_r {
                (bleed.right - meta.ignore_stop.right).max(Fixed::ZERO)
            } else {
                Fixed::ZERO
            },
            bottom: if ig_b {
                (bleed.bottom - meta.ignore_stop.bottom).max(Fixed::ZERO)
            } else {
                Fixed::ZERO
            },
            left: if ig_l {
                (bleed.left - meta.ignore_stop.left).max(Fixed::ZERO)
            } else {
                Fixed::ZERO
            },
        };
        let prev = entry_cell.get();
        entry_cell.set(NodeSafeArea {
            measure_available: next_measure,
            place_available: next_place,
            expand: next_expand,
        });

        let child_incoming = (
            SafeAreaInsets {
                top: crem_t,
                right: crem_r,
                bottom: crem_b,
                left: crem_l,
            },
            SafeAreaInsets {
                top: cbl_t,
                right: cbl_r,
                bottom: cbl_b,
                left: cbl_l,
            },
        );
        let start = meta.first_child as usize;
        let end = start + usize::from(meta.child_count);
        for slot in &self.incoming[start.min(self.incoming.len())..end.min(self.incoming.len())] {
            slot.set(child_incoming);
        }

        meta.policy.any() && prev.measure_available != next_measure
    }

    /// Propagate surface safe-area insets and [`FollowContour`] state down `tree` in BFS order.
    pub(crate) fn prepare(
        &mut self,
        tree: &SnapshotTree,
        world: &World,
        logical_w: u16,
        logical_h: u16,
    ) {
        self.measuring.set(false);
        let surface = world
            .resource::<SafeAreaSignal>()
            .map_or(SafeAreaInsets::ZERO, SafeAreaSignal::get_untracked);
        let bezel = world
            .resource::<ScreenInsetsSignal>()
            .map_or(SafeAreaInsets::ZERO, ScreenInsetsSignal::get_untracked)
            .clamp_non_negative();
        let screen_radius = world
            .resource::<ScreenRadiusSignal>()
            .map_or(Fixed::ZERO, ScreenRadiusSignal::get_untracked);
        let vis_w =
            (Fixed::from_int(i32::from(logical_w)) - bezel.left - bezel.right).max(Fixed::ZERO);
        let vis_h =
            (Fixed::from_int(i32::from(logical_h)) - bezel.top - bezel.bottom).max(Fixed::ZERO);
        let contour = DisplayContour::new(vis_w, vis_h, screen_radius);
        let contour_set = world.storage::<FollowContour>();
        let any_contour = contour.is_rounded() && contour_set.is_some_and(|s| !s.is_empty());

        if tree.is_empty() || (surface.is_zero() && !any_contour) {
            self.surface = SafeAreaInsets::ZERO;
            self.bezel = SafeAreaInsets::ZERO;
            self.contour = DisplayContour::default();
            self.meta.clear();
            self.entries.clear();
            self.entity_to_idx.clear();
            self.incoming.clear();
            self.scroll_in.clear();
            self.scroll_out.clear();
            self.contour_scrollers.clear();
            self.has_expand = false;
            self.has_contour = false;
            return;
        }
        let padding_set = world.storage::<SafeAreaPadding>();
        let ignore_set = world.storage::<IgnoreSafeArea>();
        let scroll_offset_set = any_contour
            .then(|| world.storage::<ScrollOffset>())
            .flatten();
        let scroll_config_set = any_contour
            .then(|| world.storage::<ScrollConfig>())
            .flatten();
        let style_set = any_contour.then(|| world.storage::<Style>()).flatten();
        let concentric_set = any_contour
            .then(|| world.storage::<ConcentricRadius>())
            .flatten();
        let contour_safe = if any_contour {
            contour.inscribed_safe_area()
        } else {
            SafeAreaInsets::ZERO
        };
        let contour_auto_ignore = IgnoreSafeArea {
            top: surface.top <= bezel.top + contour_safe.top.ceil(),
            right: surface.right <= bezel.right + contour_safe.right.ceil(),
            bottom: surface.bottom <= bezel.bottom + contour_safe.bottom.ceil(),
            left: surface.left <= bezel.left + contour_safe.left.ceil(),
        };

        self.surface = surface;
        self.bezel = bezel;
        self.contour = if any_contour {
            contour
        } else {
            DisplayContour::default()
        };
        self.has_expand = false;
        self.has_contour = false;
        let len = tree.nodes.len();
        self.meta.clear();
        self.meta.resize(
            len,
            NodeSafeMeta {
                entity: Entity {
                    id: u32::MAX,
                    generation: 0,
                },
                first_child: 0,
                child_count: 0,
                in_scroll_x: false,
                in_scroll_y: false,
                outer_radius: contour.radius,
                child_outer_radius: contour.radius,
                ignore: None,
                ignore_stop: SafeAreaInsets::ZERO,
                consume_cap: SafeAreaInsets::ZERO,
                policy: EdgeSafePolicy::default(),
                follow_contour: None,
            },
        );
        self.entries.clear();
        self.entries
            .resize_with(len, || Cell::new(NodeSafeArea::default()));
        let max_id = tree
            .nodes
            .iter()
            .map(|n| n.entity.id as usize)
            .max()
            .map_or(0, |m| m + 1);
        self.entity_to_idx.clear();
        self.entity_to_idx.resize(max_id, u32::MAX);
        self.incoming.clear();
        self.incoming.resize_with(len, || {
            Cell::new((SafeAreaInsets::ZERO, SafeAreaInsets::ZERO))
        });
        self.incoming[0].set((surface, SafeAreaInsets::ZERO));
        self.scroll_in.clear();
        self.scroll_out.clear();
        self.contour_scrollers.clear();
        if any_contour {
            self.scroll_in.resize(len, Point::ZERO);
            self.scroll_out.resize(len, Point::ZERO);
        }

        for idx in 0..len {
            let (rem, bleed) = self.incoming[idx].get();
            let node = &tree.nodes[idx];
            let explicit_ignore = ignore_set.and_then(|s| s.get(node.entity).copied());
            let padding = padding_set.and_then(|s| s.get(node.entity).copied());
            let follow_contour = if any_contour {
                contour_set.and_then(|s| s.get(node.entity).copied())
            } else {
                None
            };
            if follow_contour.is_some() {
                self.has_contour = true;
            }
            let effective_ignore = match (explicit_ignore, follow_contour) {
                (Some(ig), Some(_)) => Some(IgnoreSafeArea {
                    top: ig.top || contour_auto_ignore.top,
                    right: ig.right || contour_auto_ignore.right,
                    bottom: ig.bottom || contour_auto_ignore.bottom,
                    left: ig.left || contour_auto_ignore.left,
                }),
                (None, Some(_)) => Some(contour_auto_ignore),
                (ig, None) => ig,
            };
            let ignore_stop = if idx == 0 || follow_contour.is_none() || bezel.is_zero() {
                SafeAreaInsets::ZERO
            } else {
                SafeAreaInsets {
                    top: if explicit_ignore.is_none_or(|ig| !ig.top) && contour_auto_ignore.top {
                        bezel.top
                    } else {
                        Fixed::ZERO
                    },
                    right: if explicit_ignore.is_none_or(|ig| !ig.right)
                        && contour_auto_ignore.right
                    {
                        bezel.right
                    } else {
                        Fixed::ZERO
                    },
                    bottom: if explicit_ignore.is_none_or(|ig| !ig.bottom)
                        && contour_auto_ignore.bottom
                    {
                        bezel.bottom
                    } else {
                        Fixed::ZERO
                    },
                    left: if explicit_ignore.is_none_or(|ig| !ig.left) && contour_auto_ignore.left {
                        bezel.left
                    } else {
                        Fixed::ZERO
                    },
                }
            };
            let root_bezel_cap =
                |explicit_ig: bool, auto_ig: bool, explicit_pad: bool, bz: Fixed| {
                    idx == 0
                        && follow_contour.is_some()
                        && !explicit_ig
                        && auto_ig
                        && !explicit_pad
                        && bz.is_positive()
                };
            let explicit_pad = EdgeSafePolicy::from_padding(padding);
            let root_cap_t = root_bezel_cap(
                explicit_ignore.is_some_and(|ig| ig.top),
                contour_auto_ignore.top,
                explicit_pad.top.is_some(),
                bezel.top,
            );
            let root_cap_r = root_bezel_cap(
                explicit_ignore.is_some_and(|ig| ig.right),
                contour_auto_ignore.right,
                explicit_pad.right.is_some(),
                bezel.right,
            );
            let root_cap_b = root_bezel_cap(
                explicit_ignore.is_some_and(|ig| ig.bottom),
                contour_auto_ignore.bottom,
                explicit_pad.bottom.is_some(),
                bezel.bottom,
            );
            let root_cap_l = root_bezel_cap(
                explicit_ignore.is_some_and(|ig| ig.left),
                contour_auto_ignore.left,
                explicit_pad.left.is_some(),
                bezel.left,
            );
            let policy = if idx == 0 {
                let root_ignore = effective_ignore.map(|ig| IgnoreSafeArea {
                    top: ig.top && !root_cap_t,
                    right: ig.right && !root_cap_r,
                    bottom: ig.bottom && !root_cap_b,
                    left: ig.left && !root_cap_l,
                });
                EdgeSafePolicy::for_root(root_ignore, padding)
            } else {
                explicit_pad
            };
            let inherited = self.meta[idx];
            let own_scroll_x = scroll_offset_set.is_some_and(|s| s.contains(node.entity))
                && scroll_config_set
                    .and_then(|s| s.get(node.entity))
                    .is_some_and(|c| {
                        matches!(c.direction, ScrollAxis::Horizontal | ScrollAxis::Both)
                    });
            let own_scroll_y = scroll_offset_set.is_some_and(|s| s.contains(node.entity))
                && scroll_config_set
                    .and_then(|s| s.get(node.entity))
                    .is_none_or(|c| matches!(c.direction, ScrollAxis::Vertical | ScrollAxis::Both));
            let in_scroll_x = inherited.in_scroll_x || own_scroll_x;
            let in_scroll_y = inherited.in_scroll_y || own_scroll_y;
            let outer_radius = inherited.outer_radius;
            let child_outer_radius = if any_contour {
                if let Some(conc) = concentric_set.and_then(|s| s.get(node.entity).copied()) {
                    if conc.max_radius.is_positive() {
                        outer_radius.min(conc.max_radius)
                    } else {
                        outer_radius
                    }
                } else {
                    let br = style_set
                        .and_then(|s| s.get(node.entity))
                        .map_or(Fixed::ZERO, |s| s.border_radius);
                    if br.is_positive() { br } else { outer_radius }
                }
            } else {
                Fixed::ZERO
            };
            let consume_cap = SafeAreaInsets {
                top: if root_cap_t { bezel.top } else { surface.top },
                right: if root_cap_r {
                    bezel.right
                } else {
                    surface.right
                },
                bottom: if root_cap_b {
                    bezel.bottom
                } else {
                    surface.bottom
                },
                left: if root_cap_l { bezel.left } else { surface.left },
            };
            self.meta[idx] = NodeSafeMeta {
                entity: node.entity,
                first_child: node.first_child,
                child_count: node.child_count,
                in_scroll_x,
                in_scroll_y,
                outer_radius,
                child_outer_radius,
                ignore: if idx == 0 { None } else { effective_ignore },
                ignore_stop,
                consume_cap,
                policy,
                follow_contour,
            };
            self.entity_to_idx[node.entity.id as usize] = idx as u32;

            if any_contour {
                let anc_scroll = self.scroll_in[idx];
                let own_scroll = scroll_offset_set
                    .and_then(|s| s.get(node.entity).copied())
                    .map_or(Point::ZERO, |o| Point { x: o.x, y: o.y });
                let child_scroll = Point {
                    x: anc_scroll.x + own_scroll.x,
                    y: anc_scroll.y + own_scroll.y,
                };
                self.scroll_out[idx] = child_scroll;
                for child_idx in node.child_indices() {
                    let ci = child_idx as usize;
                    if let Some(slot) = self.scroll_in.get_mut(ci) {
                        *slot = child_scroll;
                    }
                    if let Some(child_meta) = self.meta.get_mut(ci) {
                        child_meta.in_scroll_x = in_scroll_x;
                        child_meta.in_scroll_y = in_scroll_y;
                        child_meta.outer_radius = child_outer_radius;
                    }
                }
                if follow_contour.is_some()
                    && let Some(offsets) = scroll_offset_set
                {
                    let mut cur = Some(idx as u32);
                    while let Some(ci) = cur {
                        let e = tree.node(ci).entity;
                        if offsets.contains(e) && !self.contour_scrollers.contains(&e) {
                            self.contour_scrollers.push(e);
                        }
                        cur = tree.parent_of(ci).map(|(p, _)| p);
                    }
                }
            }

            let (ig_t, ig_r, ig_b, ig_l) = if idx == 0 {
                (false, false, false, false)
            } else {
                effective_ignore.map_or((false, false, false, false), |i| {
                    (i.top, i.right, i.bottom, i.left)
                })
            };

            let expand = SafeAreaInsets {
                top: if ig_t {
                    (bleed.top - ignore_stop.top).max(Fixed::ZERO)
                } else {
                    Fixed::ZERO
                },
                right: if ig_r {
                    (bleed.right - ignore_stop.right).max(Fixed::ZERO)
                } else {
                    Fixed::ZERO
                },
                bottom: if ig_b {
                    (bleed.bottom - ignore_stop.bottom).max(Fixed::ZERO)
                } else {
                    Fixed::ZERO
                },
                left: if ig_l {
                    (bleed.left - ignore_stop.left).max(Fixed::ZERO)
                } else {
                    Fixed::ZERO
                },
            };
            if !expand.is_zero() {
                self.has_expand = true;
            }
            let (mav_t, pav_t, crem_t, cbl_t) = Self::resolve_edge(
                rem.top,
                bleed.top,
                surface.top,
                Fixed::ZERO,
                policy.top.is_some(),
                consume_cap.top,
            );
            let (mav_r, pav_r, crem_r, cbl_r) = Self::resolve_edge(
                rem.right,
                bleed.right,
                surface.right,
                Fixed::ZERO,
                policy.right.is_some(),
                consume_cap.right,
            );
            let (mav_b, pav_b, crem_b, cbl_b) = Self::resolve_edge(
                rem.bottom,
                bleed.bottom,
                surface.bottom,
                Fixed::ZERO,
                policy.bottom.is_some(),
                consume_cap.bottom,
            );
            let (mav_l, pav_l, crem_l, cbl_l) = Self::resolve_edge(
                rem.left,
                bleed.left,
                surface.left,
                Fixed::ZERO,
                policy.left.is_some(),
                consume_cap.left,
            );

            self.entries[idx].set(NodeSafeArea {
                measure_available: SafeAreaInsets {
                    top: mav_t,
                    right: mav_r,
                    bottom: mav_b,
                    left: mav_l,
                },
                place_available: SafeAreaInsets {
                    top: pav_t,
                    right: pav_r,
                    bottom: pav_b,
                    left: pav_l,
                },
                expand,
            });

            let child_incoming = (
                SafeAreaInsets {
                    top: crem_t,
                    right: crem_r,
                    bottom: crem_b,
                    left: crem_l,
                },
                SafeAreaInsets {
                    top: cbl_t,
                    right: cbl_r,
                    bottom: cbl_b,
                    left: cbl_l,
                },
            );
            for child_idx in node.child_indices() {
                if let Some(slot) = self.incoming.get(child_idx as usize) {
                    slot.set(child_incoming);
                }
            }
        }
    }
}

/// Expand a widget carrying [`IgnoreSafeArea`] (or auto-expanded [`FollowContour`])
/// outward into ancestor-consumed safe-area edges that it abuts, stopping at `stop`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_safe_area_expand(
    node: &mut SnapshotNode,
    expand: SafeAreaInsets,
    stop: SafeAreaInsets,
    vp_x: Fixed,
    vp_y: Fixed,
    vp_w: Fixed,
    vp_h: Fixed,
) -> SafeAreaInsets {
    let vp_r = vp_x + vp_w;
    let vp_b = vp_y + vp_h;
    let mut actual = SafeAreaInsets::ZERO;
    if expand.left > Fixed::ZERO {
        let gap = node.rect.x - vp_x;
        if gap > stop.left && gap <= expand.left + stop.left {
            let delta = (gap - stop.left).min(expand.left);
            node.rect.x -= delta;
            node.rect.w += delta;
            actual.left = delta;
        }
    }
    if expand.top > Fixed::ZERO {
        let gap = node.rect.y - vp_y;
        if gap > stop.top && gap <= expand.top + stop.top {
            let delta = (gap - stop.top).min(expand.top);
            node.rect.y -= delta;
            node.rect.h += delta;
            actual.top = delta;
        }
    }
    if expand.right > Fixed::ZERO {
        let gap = vp_r - (node.rect.x + node.rect.w);
        if gap > stop.right && gap <= expand.right + stop.right {
            let delta = (gap - stop.right).min(expand.right);
            node.rect.w += delta;
            actual.right = delta;
        }
    }
    if expand.bottom > Fixed::ZERO {
        let gap = vp_b - (node.rect.y + node.rect.h);
        if gap > stop.bottom && gap <= expand.bottom + stop.bottom {
            let delta = (gap - stop.bottom).min(expand.bottom);
            node.rect.h += delta;
            actual.bottom = delta;
        }
    }
    actual
}

pub(crate) fn safe_area_padding(
    authored: Dimension,
    inset: Fixed,
    mode: SafeAreaMode,
) -> Dimension {
    match authored {
        Dimension::Px(value) => match mode {
            SafeAreaMode::Minimum => Dimension::Px(value.max(inset)),
            SafeAreaMode::Additive => Dimension::Px(value + inset),
        },
        Dimension::Auto | Dimension::Content => Dimension::Px(inset),
        Dimension::Percent(_) | Dimension::Em(_) => authored,
    }
}
