//! Flat retained layout snapshot representation (`SnapshotTree` + 64-byte `SnapshotNode`).
//!
//! Active nodes are stored contiguously in BFS level order so every parent's
//! direct children occupy a single slice `nodes[first_child .. first_child + child_count]`.
//! Style values remain in `World` (`SparseSet<Style>`) and are validated via a
//! deterministic 64-bit `style_hash` rather than duplicating `LayoutStyle` per node.

use alloc::vec::Vec;
use core::cell::Cell;
use core::ops::{Deref, Range};

use crate::ecs::sparse_set::SparseSet;
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::surface::{
    DisplayContour, SafeAreaInsets, SafeAreaSignal, ScreenInsetsSignal, ScreenRadiusSignal,
};
use crate::types::{Dimension, Fixed, Point, Rect};
use crate::ui::{
    ConcentricRadius, FollowContour, IgnoreSafeArea, SafeAreaMode, SafeAreaPadding, Style,
};

use super::node::{LayoutFlags, LayoutStyle, Padding, Position};

const HASH_K: u64 = 0x517c_c1b7_2722_0a95;

#[inline(always)]
const fn mix_hash(acc: u64, word: u64) -> u64 {
    (acc.rotate_left(5) ^ word).wrapping_mul(HASH_K)
}

#[inline(always)]
pub(super) const fn dim_word(dim: Dimension) -> u64 {
    match dim {
        Dimension::Auto => 0,
        Dimension::Content => 1,
        Dimension::Px(v) => 2 | ((v.to_bits() as u32 as u64) << 3),
        Dimension::Percent(v) => 3 | ((v.to_bits() as u32 as u64) << 3),
        Dimension::Em(v) => 4 | ((v.to_bits() as u32 as u64) << 3),
    }
}

/// Per-node layout insets (`border_width` and reserved scrollbar gutters) read directly from
/// `World` without growing the 64-byte [`SnapshotNode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayoutInsets {
    pub(crate) border: Fixed,
    pub(crate) scrollbar_right: Fixed,
    pub(crate) scrollbar_bottom: Fixed,
}

impl LayoutInsets {
    pub(crate) const ZERO: Self = Self {
        border: Fixed::ZERO,
        scrollbar_right: Fixed::ZERO,
        scrollbar_bottom: Fixed::ZERO,
    };

    #[inline]
    pub(crate) const fn border(border: Fixed) -> Self {
        Self {
            border,
            scrollbar_right: Fixed::ZERO,
            scrollbar_bottom: Fixed::ZERO,
        }
    }
}

#[inline(always)]
const fn non_neg_fixed_bits(value: Fixed) -> u64 {
    let bits = value.to_bits();
    if bits > 0 { bits as u32 as u64 } else { 0 }
}

/// Deterministic 64-bit hash covering every field of [`LayoutStyle`].
///
/// Exhaustive destructuring ensures any field added to [`LayoutStyle`] or
/// [`Padding`] must be included here at compile time.
#[cfg(any(test, kani))]
#[inline]
pub(crate) const fn hash_layout_style(style: &LayoutStyle) -> u64 {
    hash_layout_style_with_insets(style, LayoutInsets::ZERO)
}

/// Deterministic 64-bit hash covering every field of [`LayoutStyle`] and [`LayoutInsets`].
#[inline]
pub(crate) const fn hash_layout_style_with_insets(
    style: &LayoutStyle,
    insets: LayoutInsets,
) -> u64 {
    let LayoutStyle {
        direction,
        wrap,
        justify,
        align,
        padding:
            Padding {
                top: pad_top,
                right: pad_right,
                bottom: pad_bottom,
                left: pad_left,
            },
        row_gap,
        column_gap,
        width,
        min_width,
        max_width,
        height,
        min_height,
        max_height,
        grow,
        shrink,
        position,
        left,
        top,
    } = *style;

    let enums = (direction as u64)
        | ((wrap as u64) << 2)
        | ((justify as u64) << 4)
        | ((align as u64) << 8)
        | ((position as u64) << 11);
    let flex_factors = (grow.to_bits() as u32 as u64) | ((shrink.to_bits() as u32 as u64) << 32);
    let inset_word_a =
        non_neg_fixed_bits(insets.border) | (non_neg_fixed_bits(insets.scrollbar_right) << 32);
    let inset_word_b = non_neg_fixed_bits(insets.scrollbar_bottom);

    let mut h = 0x9e37_79b9_7f4a_7c15_u64;
    h = mix_hash(h, enums);
    h = mix_hash(h, flex_factors);
    h = mix_hash(h, dim_word(pad_top));
    h = mix_hash(h, dim_word(pad_right));
    h = mix_hash(h, dim_word(pad_bottom));
    h = mix_hash(h, dim_word(pad_left));
    h = mix_hash(h, dim_word(row_gap));
    h = mix_hash(h, dim_word(column_gap));
    h = mix_hash(h, dim_word(width));
    h = mix_hash(h, dim_word(min_width));
    h = mix_hash(h, dim_word(max_width));
    h = mix_hash(h, dim_word(height));
    h = mix_hash(h, dim_word(min_height));
    h = mix_hash(h, dim_word(max_height));
    h = mix_hash(h, dim_word(left));
    h = mix_hash(h, dim_word(top));
    h = mix_hash(h, inset_word_a);
    h = mix_hash(h, inset_word_b);

    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h
}

/// Compact 64-byte retained layout node stored in [`SnapshotTree`].
///
/// Field layout is zero-padded across both 32-bit and 64-bit targets:
/// `style_hash`(8) + `entity`(8) + `rect`(16) + 6×`Fixed`(24) + `first_child`(4)
/// + `child_count`(2) + `flags`(2) = 64 bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SnapshotNode {
    pub(crate) style_hash: u64,
    pub(crate) entity: Entity,
    pub(crate) rect: Rect,
    intrinsic_width: Fixed,
    intrinsic_height: Fixed,
    content_width: Fixed,
    content_height: Fixed,
    pub(crate) min_content_width: Fixed,
    pub(crate) wrap_main_size: Fixed,
    pub(crate) first_child: u32,
    pub(crate) child_count: u16,
    pub(crate) flags: LayoutFlags,
}

const _: () = assert!(core::mem::size_of::<SnapshotNode>() == 64);

impl SnapshotNode {
    #[cfg(any(test, kani))]
    #[inline]
    pub(crate) fn new(entity: Entity, style: &LayoutStyle) -> Self {
        Self::new_with_insets(entity, style, LayoutInsets::ZERO)
    }

    #[inline]
    pub(crate) fn new_with_insets(
        entity: Entity,
        style: &LayoutStyle,
        insets: LayoutInsets,
    ) -> Self {
        let mut node = Self {
            style_hash: 0,
            entity,
            rect: Rect::ZERO,
            intrinsic_width: Fixed::ZERO,
            intrinsic_height: Fixed::ZERO,
            content_width: Fixed::ZERO,
            content_height: Fixed::ZERO,
            min_content_width: Fixed::ZERO,
            wrap_main_size: Fixed::ZERO,
            first_child: 0,
            child_count: 0,
            flags: LayoutFlags::default(),
        };
        node.set_style_with_hash(style, hash_layout_style_with_insets(style, insets));
        node
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn set_style(&mut self, style: &LayoutStyle) {
        self.set_style_with_hash(style, hash_layout_style(style));
    }

    #[inline]
    pub(crate) fn set_style_with_hash(&mut self, style: &LayoutStyle, style_hash: u64) {
        self.style_hash = style_hash;
        self.flags.set(
            LayoutFlags::WAS_ABSOLUTE,
            style.position == Position::Absolute,
        );
        self.flags.set(
            LayoutFlags::WAS_FLEXIBLE,
            style.grow != Fixed::ZERO || style.shrink != Fixed::ZERO,
        );
    }

    #[inline]
    pub(crate) const fn is_leaf(&self) -> bool {
        self.child_count == 0
    }

    #[inline]
    pub(crate) const fn child_count(&self) -> usize {
        self.child_count as usize
    }

    #[inline]
    pub(crate) const fn child_range(&self) -> Range<usize> {
        let start = self.first_child as usize;
        start..start + (self.child_count as usize)
    }

    #[inline]
    pub(crate) const fn child_indices(&self) -> Range<u32> {
        self.first_child..self.first_child + (self.child_count as u32)
    }

    #[inline]
    pub(crate) const fn was_absolute(&self) -> bool {
        self.flags.contains(LayoutFlags::WAS_ABSOLUTE)
    }

    #[inline]
    pub(crate) const fn was_flexible(&self) -> bool {
        self.flags.contains(LayoutFlags::WAS_FLEXIBLE)
    }

    #[inline]
    pub(crate) const fn intrinsic_width(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_INTRINSIC_WIDTH) {
            Some(self.intrinsic_width)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn intrinsic_height(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_INTRINSIC_HEIGHT) {
            Some(self.intrinsic_height)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn content_width(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_CONTENT_WIDTH) {
            Some(self.content_width)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn content_height(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_CONTENT_HEIGHT) {
            Some(self.content_height)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn set_intrinsic_width(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.intrinsic_width = v;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, true);
            }
            None => {
                self.intrinsic_width = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, false);
            }
        }
    }

    #[inline]
    pub(crate) fn set_intrinsic_height_opt(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.intrinsic_height = v;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, true);
            }
            None => {
                self.intrinsic_height = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, false);
            }
        }
    }

    #[inline]
    pub(crate) fn set_intrinsic_height(&mut self, height: Fixed) {
        self.intrinsic_height = height;
        self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, true);
    }

    #[inline]
    pub(crate) fn set_intrinsic_size(&mut self, width: Fixed, height: Fixed) {
        self.intrinsic_width = width;
        self.intrinsic_height = height;
        self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, true);
        self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, true);
    }

    #[inline]
    pub(crate) fn clear_intrinsic(&mut self) {
        self.intrinsic_width = Fixed::ZERO;
        self.intrinsic_height = Fixed::ZERO;
        self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, false);
        self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, false);
    }

    #[inline]
    pub(crate) fn set_content_width(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.content_width = v;
                self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, true);
            }
            None => {
                self.content_width = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, false);
            }
        }
    }

    #[inline]
    pub(crate) fn set_content_height(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.content_height = v;
                self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, true);
            }
            None => {
                self.content_height = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, false);
            }
        }
    }

    #[inline]
    pub(crate) fn clear_content_measure(&mut self) {
        self.content_width = Fixed::ZERO;
        self.content_height = Fixed::ZERO;
        self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, false);
        self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, false);
    }

    #[inline]
    pub(crate) fn measured_width(&self) -> Option<Fixed> {
        self.content_width().or(self.intrinsic_width())
    }

    #[inline]
    pub(crate) fn measured_height(&self) -> Option<Fixed> {
        self.content_height().or(self.intrinsic_height())
    }

    #[inline]
    pub(crate) fn padding_rect(&self, insets: LayoutInsets) -> Rect {
        self.rect.inset_uniform(insets.border)
    }

    #[inline]
    pub(crate) fn static_inset_x(padding: Padding, insets: LayoutInsets) -> Fixed {
        let static_px = |d: Dimension| match d {
            Dimension::Px(v) => v.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        static_px(padding.left)
            + static_px(padding.right)
            + insets.border.max(Fixed::ZERO) * Fixed::from_int(2)
            + insets.scrollbar_right.max(Fixed::ZERO)
    }

    #[inline]
    pub(crate) fn static_inset_y(padding: Padding, insets: LayoutInsets) -> Fixed {
        let static_px = |d: Dimension| match d {
            Dimension::Px(v) => v.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        static_px(padding.top)
            + static_px(padding.bottom)
            + insets.border.max(Fixed::ZERO) * Fixed::from_int(2)
            + insets.scrollbar_bottom.max(Fixed::ZERO)
    }

    #[inline]
    pub(crate) fn content_rect(&self, padding: Padding, insets: LayoutInsets) -> Rect {
        let Rect { x, y, w, h } = self.rect;
        let bw = insets.border.max(Fixed::ZERO);
        let left = padding.left.resolve(w).unwrap_or(Fixed::ZERO) + bw;
        let right = padding.right.resolve(w).unwrap_or(Fixed::ZERO)
            + bw
            + insets.scrollbar_right.max(Fixed::ZERO);
        let top = padding.top.resolve(h).unwrap_or(Fixed::ZERO) + bw;
        let bottom = padding.bottom.resolve(h).unwrap_or(Fixed::ZERO)
            + bw
            + insets.scrollbar_bottom.max(Fixed::ZERO);
        Rect {
            x: x + left,
            y: y + top,
            w: (w - left - right).max(Fixed::ZERO),
            h: (h - top - bottom).max(Fixed::ZERO),
        }
    }
}

/// Flat contiguous retained layout tree in BFS level order.
///
/// Invariant when built via BFS:
/// - Root occupies index `0` (`SnapshotTree::ROOT`).
/// - For every node `p`, direct children occupy `nodes[first_child .. first_child + child_count]`.
/// - `first_child` is initialized sequentially (`first_child(0) == 1`, `first_child(p) == end(p - 1)`
///   even for leaves), making `first_child + child_count` monotonically non-decreasing so
///   [`SnapshotTree::parent_of`] runs in O(log N) without storing a `parent` pointer.
#[derive(Default)]
pub(crate) struct SnapshotTree {
    pub(crate) nodes: Vec<SnapshotNode>,
    entity_to_node: Vec<u32>,
    dfs_to_node: Vec<u32>,
}

impl SnapshotTree {
    pub(crate) const ROOT: u32 = 0;

    pub(crate) fn with_capacity(node_cap: usize, entity_index_cap: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(node_cap),
            entity_to_node: Vec::with_capacity(entity_index_cap),
            dfs_to_node: Vec::with_capacity(node_cap),
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub(crate) fn root(&self) -> Option<&SnapshotNode> {
        self.nodes.first()
    }

    #[inline]
    pub(crate) fn node(&self, idx: u32) -> &SnapshotNode {
        &self.nodes[idx as usize]
    }

    #[inline]
    pub(crate) fn node_mut(&mut self, idx: u32) -> &mut SnapshotNode {
        &mut self.nodes[idx as usize]
    }

    #[inline]
    pub(crate) fn get(&self, idx: u32) -> Option<&SnapshotNode> {
        self.nodes.get(idx as usize)
    }

    #[inline]
    pub(crate) fn children(&self, idx: u32) -> &[SnapshotNode] {
        let range = self.nodes[idx as usize].child_range();
        &self.nodes[range]
    }

    #[inline]
    pub(crate) fn child_indices(&self, idx: u32) -> Range<u32> {
        self.nodes[idx as usize].child_indices()
    }

    #[inline]
    pub(crate) fn child_at(&self, parent_idx: u32, child_offset: usize) -> Option<u32> {
        let parent = self.nodes.get(parent_idx as usize)?;
        if child_offset >= parent.child_count() {
            return None;
        }
        let child_idx = parent.first_child.checked_add(child_offset as u32)?;
        ((child_idx as usize) < self.nodes.len()).then_some(child_idx)
    }

    /// Look up the active BFS node index for `entity` in O(1), checking full generation identity.
    #[inline]
    pub(crate) fn node_index(&self, entity: Entity) -> Option<u32> {
        let idx = *self.entity_to_node.get(entity.id as usize)?;
        (self.nodes.get(idx as usize).map(|n| n.entity) == Some(entity)).then_some(idx)
    }

    /// Look up an entity inside an arbitrary slice of nodes using the current `entity_to_node`
    /// mapping (used during structural swap rebuilds while `entity_to_node` still indexes the
    /// previous active slice).
    #[inline]
    pub(crate) fn mapped_index_in(&self, nodes: &[SnapshotNode], entity: Entity) -> Option<u32> {
        let idx = *self.entity_to_node.get(entity.id as usize)?;
        (nodes.get(idx as usize).map(|n| n.entity) == Some(entity)).then_some(idx)
    }

    /// Map a DFS preorder position (`0..len()`) to its BFS node index in O(1).
    #[inline]
    pub(crate) fn node_at_dfs(&self, dfs_pos: usize) -> Option<u32> {
        self.dfs_to_node.get(dfs_pos).copied()
    }

    /// DFS preorder sequence of BFS node indices.
    #[inline]
    pub(crate) fn dfs_to_node(&self) -> &[u32] {
        &self.dfs_to_node
    }

    /// Locate `(parent_idx, child_offset)` of any non-root node in O(log N) via the
    /// monotonic child-end invariant of BFS level-order storage.
    #[inline]
    pub(crate) fn parent_of(&self, node_idx: u32) -> Option<(u32, usize)> {
        let target = node_idx as usize;
        if target == 0 || target >= self.nodes.len() {
            return None;
        }
        let parent_idx = self.nodes[..target].partition_point(|n| {
            n.first_child.saturating_add(u32::from(n.child_count)) <= node_idx
        });
        let parent = self.nodes.get(parent_idx)?;
        if parent.child_count > 0
            && node_idx >= parent.first_child
            && node_idx < parent.first_child + u32::from(parent.child_count)
        {
            Some((parent_idx as u32, (node_idx - parent.first_child) as usize))
        } else {
            None
        }
    }

    /// Total nodes in the subtree rooted at `root_idx` (inclusive).
    pub(crate) fn subtree_count(&self, root_idx: u32) -> usize {
        if root_idx == Self::ROOT {
            return self.nodes.len();
        }
        let Some(root) = self.nodes.get(root_idx as usize) else {
            return 0;
        };
        if root.is_leaf() {
            return 1;
        }
        const INLINE: usize = 16;
        let mut inline = [0u32; INLINE];
        let mut inline_len = 1usize;
        inline[0] = root_idx;
        let mut overflow: Vec<u32> = Vec::new();
        let mut count = 0usize;
        while let Some(idx) = if let Some(v) = overflow.pop() {
            Some(v)
        } else if inline_len > 0 {
            inline_len -= 1;
            Some(inline[inline_len])
        } else {
            None
        } {
            let Some(node) = self.nodes.get(idx as usize) else {
                continue;
            };
            count += 1;
            for child_idx in node.child_indices() {
                let Some(child) = self.nodes.get(child_idx as usize) else {
                    continue;
                };
                if child.is_leaf() {
                    count += 1;
                } else if inline_len < INLINE {
                    inline[inline_len] = child_idx;
                    inline_len += 1;
                } else {
                    overflow.push(child_idx);
                }
            }
        }
        count
    }

    /// Rebuild `entity_to_node` and `dfs_to_node` from `self.nodes`.
    ///
    /// Uses a 16-frame inline stack (128 B) with lazy overflow so normal trees
    /// allocate zero heap memory when capacities are already warm.
    pub(crate) fn rebuild_indices(&mut self) {
        let max_id = self
            .nodes
            .iter()
            .map(|n| n.entity.id as usize)
            .max()
            .map_or(0, |m| m + 1);
        self.entity_to_node.clear();
        self.entity_to_node.resize(max_id, u32::MAX);
        for (idx, node) in self.nodes.iter().enumerate() {
            self.entity_to_node[node.entity.id as usize] = idx as u32;
        }

        self.dfs_to_node.clear();
        if self.nodes.is_empty() {
            return;
        }
        if self.dfs_to_node.capacity() < self.nodes.len() {
            self.dfs_to_node.reserve(self.nodes.len());
        }

        #[derive(Clone, Copy)]
        struct Frame {
            node_idx: u32,
            cursor: u32,
        }
        const INLINE: usize = 16;
        let mut inline = [Frame {
            node_idx: 0,
            cursor: 0,
        }; INLINE];
        let mut inline_len = 0usize;
        let mut overflow: Vec<Frame> = Vec::new();

        self.dfs_to_node.push(Self::ROOT);
        if self.nodes[0].child_count > 0 {
            inline[0] = Frame {
                node_idx: Self::ROOT,
                cursor: 0,
            };
            inline_len = 1;
        }

        loop {
            let top = if let Some(frame) = overflow.last_mut() {
                frame
            } else if inline_len > 0 {
                &mut inline[inline_len - 1]
            } else {
                break;
            };
            let parent = self.nodes[top.node_idx as usize];
            if top.cursor < u32::from(parent.child_count) {
                let child_idx = parent.first_child + top.cursor;
                top.cursor += 1;
                self.dfs_to_node.push(child_idx);
                if self.nodes[child_idx as usize].child_count > 0 {
                    let next = Frame {
                        node_idx: child_idx,
                        cursor: 0,
                    };
                    if overflow.is_empty() && inline_len < INLINE {
                        inline[inline_len] = next;
                        inline_len += 1;
                    } else {
                        overflow.push(next);
                    }
                }
            } else if !overflow.is_empty() {
                overflow.pop();
            } else {
                inline_len -= 1;
            }
        }
    }

    #[cfg(any(test, kani))]
    pub(crate) fn from_nodes(nodes: Vec<SnapshotNode>) -> Self {
        let mut tree = Self {
            nodes,
            entity_to_node: Vec::new(),
            dfs_to_node: Vec::new(),
        };
        tree.rebuild_indices();
        tree
    }
}

/// Root descriptor of a parked (authored-hidden) subtree inside [`ParkedArena`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ParkedRoot {
    pub(crate) entity: Entity,
    pub(crate) start: u32,
    pub(crate) len: u32,
}

/// Flat contiguous arena storing all parked (authored-hidden) layout subtrees.
///
/// Zero heap allocations when no hidden branches exist (`capacity() == 0`).
#[derive(Default)]
pub(crate) struct ParkedArena {
    pub(crate) nodes: Vec<SnapshotNode>,
    pub(crate) roots: Vec<ParkedRoot>,
}

impl ParkedArena {
    pub(crate) fn with_capacity(node_cap: usize, root_cap: usize) -> Self {
        if root_cap == 0 {
            return Self::default();
        }
        Self {
            nodes: Vec::with_capacity(node_cap),
            roots: Vec::with_capacity(root_cap),
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.roots.len()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        self.roots.capacity()
    }

    #[inline]
    pub(crate) fn roots(&self) -> &[ParkedRoot] {
        &self.roots
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        self.roots.clear();
    }

    pub(crate) fn find_node(&self, entity: Entity) -> Option<&SnapshotNode> {
        self.nodes.iter().find(|n| n.entity == entity)
    }

    #[cfg(test)]
    pub(crate) fn subtree(&self, root: ParkedRoot) -> &[SnapshotNode] {
        let start = root.start as usize;
        let end = start + root.len as usize;
        &self.nodes[start..end]
    }

    #[cfg(test)]
    pub(crate) fn root_children(&self, root_idx: usize) -> &[SnapshotNode] {
        let root = self.roots[root_idx];
        let slice = self.subtree(root);
        let first = slice[0].first_child as usize;
        let count = slice[0].child_count();
        &slice[first..first + count]
    }

    /// Order-sensitive fingerprint covering every parked root and node identity so
    /// swaps that keep `roots.len()` unchanged are still detected accurately.
    pub(crate) fn fingerprint(&self) -> (usize, usize, u64) {
        let mut h = 0x9e37_79b9_7f4a_7c15_u64;
        for root in &self.roots {
            let word = u64::from(root.entity.id) | (u64::from(root.entity.generation) << 32);
            h = mix_hash(h, word);
            h = mix_hash(h, u64::from(root.len));
        }
        for node in &self.nodes {
            let word = u64::from(node.entity.id) | (u64::from(node.entity.generation) << 32);
            h = mix_hash(h, word);
        }
        (self.roots.len(), self.nodes.len(), h)
    }
}

static DEFAULT_LAYOUT_STYLE: LayoutStyle = LayoutStyle {
    direction: super::node::FlexDirection::Row,
    wrap: super::node::FlexWrap::NoWrap,
    justify: super::node::JustifyContent::FlexStart,
    align: super::node::AlignItems::FlexStart,
    padding: Padding::ZERO,
    row_gap: Dimension::Auto,
    column_gap: Dimension::Auto,
    width: Dimension::Auto,
    min_width: Dimension::Auto,
    max_width: Dimension::Auto,
    height: Dimension::Auto,
    min_height: Dimension::Auto,
    max_height: Dimension::Auto,
    grow: Fixed::ZERO,
    shrink: Fixed::ZERO,
    position: Position::Flex,
    left: Dimension::Auto,
    top: Dimension::Auto,
};

/// Borrowed-or-overridden effective [`LayoutStyle`] avoiding 128-byte copies on the common path.
pub(crate) enum ResolvedStyle<'w> {
    Ref(&'w LayoutStyle),
    Owned(LayoutStyle),
}

impl Deref for ResolvedStyle<'_> {
    type Target = LayoutStyle;

    #[inline(always)]
    fn deref(&self) -> &LayoutStyle {
        match self {
            Self::Ref(style) => style,
            Self::Owned(style) => style,
        }
    }
}

/// Child corner geometry queried by [`FollowContour`] fitting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ChildCorner {
    #[default]
    Sharp,
    Fixed(Fixed),
    Concentric(ConcentricRadius),
}

pub(crate) trait StyleLookup {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_>;

    /// Non-style layout insets (`border_width` and reserved scrollbar gutters).
    #[inline]
    fn insets(&self, _entity: Entity) -> LayoutInsets {
        LayoutInsets::ZERO
    }

    /// Outward safe-area expansion insets for a node carrying [`IgnoreSafeArea`].
    #[inline]
    fn safe_expand(&self, _node_idx: usize) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    /// Physical edge insets (`screen_insets`) where an auto-expanded contour node stops
    /// instead of bleeding into occluded outer bezel pixels (`ZERO` for explicit `IgnoreSafeArea`).
    #[inline]
    fn safe_expand_stop(&self, _node_idx: usize) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    /// Whether tree-propagated safe-area state is active for this layout pass.
    #[inline]
    fn has_safe_table(&self) -> bool {
        false
    }

    /// Toggle whether style lookups use pre-expansion measure insets (`true` during
    /// bottom-up measurement) or post-expansion placement insets (`false` during child
    /// placement and post-layout geometry queries).
    #[inline]
    fn set_safe_measuring(&self, _measuring: bool) {}

    /// Commit the actual per-edge expansion applied to `node_idx` (zero on non-abutting edges)
    /// and propagate resulting unconsumed safe-area insets to its direct children before they
    /// are laid out. Returns `true` when this node's own pre-expansion measure insets
    /// changed relative to the preceding measure pass.
    #[inline]
    fn commit_safe_expand(&self, _node_idx: usize, _actual_expand: SafeAreaInsets) -> bool {
        false
    }

    /// Active rounded display contour when `FollowContour` is present on a rounded display.
    #[inline]
    fn display_contour(&self) -> Option<DisplayContour> {
        None
    }

    /// Top-left logical origin of the visible glass aperture (`(screen_insets.left, screen_insets.top)`).
    #[inline]
    fn contour_origin(&self) -> Point {
        Point::ZERO
    }

    /// [`FollowContour`] configuration attached to `node_idx`, if active.
    #[inline]
    fn follow_contour(&self, _node_idx: usize) -> Option<FollowContour> {
        None
    }

    /// Whether `node_idx` or any ancestor scrolls horizontally.
    #[inline]
    fn node_in_scroll_x(&self, _node_idx: usize) -> bool {
        false
    }

    /// Whether `node_idx` or any ancestor scrolls vertically.
    #[inline]
    fn node_in_scroll_y(&self, _node_idx: usize) -> bool {
        false
    }

    /// Enclosing rounded corner radius inherited by `node_idx` (for standalone leaf concentricity).
    #[inline]
    fn node_outer_radius(&self, _node_idx: usize) -> Fixed {
        Fixed::ZERO
    }

    /// Enclosing rounded corner radius inherited by direct children of `node_idx`.
    #[inline]
    fn children_outer_radius(&self, _node_idx: usize) -> Fixed {
        Fixed::ZERO
    }

    /// Cumulative ancestor scroll offset subtracted from `node_idx` to reach viewport coordinates.
    #[inline]
    fn viewport_scroll(&self, _node_idx: usize) -> Point {
        Point::ZERO
    }

    /// Cumulative scroll offset subtracted from direct children of `node_idx` to reach viewport coordinates.
    #[inline]
    fn children_viewport_scroll(&self, _node_idx: usize) -> Point {
        Point::ZERO
    }

    /// Corner rounding source for `entity`.
    #[inline]
    fn child_corner(&self, _entity: Entity) -> ChildCorner {
        ChildCorner::Sharp
    }
}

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
    const fn any(&self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }

    #[inline]
    const fn from_padding(padding: Option<SafeAreaPadding>) -> Self {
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
    const fn for_root(ignore: Option<IgnoreSafeArea>, padding: Option<SafeAreaPadding>) -> Self {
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

        // Only trigger a re-measure pass when ancestor-restored unconsumed insets changed
        // this node's own measure-phase padding (`measure_available`). A node's own outward
        // expansion (`actual_expand`) already grew its placed rect outside its parent's safe
        // box, so re-measuring with `place_available` would double-count that inset.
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

            // Initial pre-placement pass assumes zero speculative expansion so non-abutting
            // edges never receive phantom padding; abutting edges are committed during placement.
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

#[derive(Clone, Copy)]
struct RawSafeFallback<'w> {
    padding: Option<&'w SparseSet<SafeAreaPadding>>,
    ignore: Option<&'w SparseSet<IgnoreSafeArea>>,
    root: Option<Entity>,
    insets: SafeAreaInsets,
}

/// Fast zero-allocation effective `LayoutStyle` reader backed directly by `World` storages.
#[derive(Clone, Copy)]
pub(crate) struct LayoutStyleReader<'w> {
    world: &'w World,
    styles: Option<&'w SparseSet<Style>>,
    concentric: Option<&'w SparseSet<ConcentricRadius>>,
    raw_safe: Option<RawSafeFallback<'w>>,
    safe_table: Option<&'w SafeAreaTable>,
    view_overrides: &'w [crate::ui::view::LayoutStyleHook],
    scroll_gutter: Option<&'w super::ScrollGutterDriver>,
}

impl<'w> LayoutStyleReader<'w> {
    #[inline]
    pub(crate) fn new(world: &'w World) -> Self {
        Self::build(world, None)
    }

    #[inline]
    pub(crate) fn with_safe_table(world: &'w World, table: &'w SafeAreaTable) -> Self {
        let safe_table = (!table.is_empty()).then_some(table);
        Self::build(world, safe_table)
    }

    #[inline]
    fn build(world: &'w World, safe_table: Option<&'w SafeAreaTable>) -> Self {
        let styles = world.storage::<Style>();
        let concentric = world.storage::<ConcentricRadius>();
        let raw_safe = if safe_table.is_some() {
            None
        } else {
            world
                .resource::<SafeAreaSignal>()
                .map(SafeAreaSignal::get_untracked)
                .filter(|insets| !insets.is_zero())
                .map(|insets| RawSafeFallback {
                    padding: world.storage::<SafeAreaPadding>(),
                    ignore: world.storage::<IgnoreSafeArea>(),
                    root: world.resource::<crate::ui::WidgetRoot>().map(|r| r.0),
                    insets,
                })
        };
        let view_overrides = world
            .resource::<crate::ui::view::ViewRegistry>()
            .map_or(&[][..], |registry| {
                registry.active_layout_style_hooks(world)
            });
        let scroll_gutter = world
            .resource::<super::ScrollGutterRuntime>()
            .map(|rt| rt.0);
        Self {
            world,
            styles,
            concentric,
            raw_safe,
            safe_table,
            view_overrides,
            scroll_gutter,
        }
    }

    #[inline]
    pub(crate) fn style(&self, entity: Entity) -> ResolvedStyle<'w> {
        let Some(style) = self.styles.and_then(|s| s.get(entity)) else {
            return ResolvedStyle::Ref(&DEFAULT_LAYOUT_STYLE);
        };
        if self.safe_table.is_none()
            && self.raw_safe.is_none()
            && self.view_overrides.is_empty()
            && !style.layout.has_em()
        {
            return ResolvedStyle::Ref(&style.layout);
        }
        self.style_with_overrides(entity, &style.layout)
    }

    #[inline]
    pub(crate) fn style_from(
        &self,
        entity: Entity,
        authored: &'w LayoutStyle,
    ) -> ResolvedStyle<'w> {
        if self.safe_table.is_none()
            && self.raw_safe.is_none()
            && self.view_overrides.is_empty()
            && !authored.has_em()
        {
            return ResolvedStyle::Ref(authored);
        }
        self.style_with_overrides(entity, authored)
    }

    #[inline]
    pub(crate) fn insets(&self, entity: Entity) -> LayoutInsets {
        let style = self.styles.and_then(|s| s.get(entity));
        let border = style.map_or(Fixed::ZERO, Style::border_inset);
        let (scrollbar_right, scrollbar_bottom) = match self.scroll_gutter {
            Some(driver) => (driver.gutter_insets_for)(self.world, entity, style),
            None => (Fixed::ZERO, Fixed::ZERO),
        };
        LayoutInsets {
            border,
            scrollbar_right,
            scrollbar_bottom,
        }
    }

    #[cold]
    fn style_with_overrides(&self, entity: Entity, authored: &'w LayoutStyle) -> ResolvedStyle<'w> {
        let has_em = authored.has_em();
        let safe = if let Some(table) = self.safe_table {
            table.padding_for(entity)
        } else if let Some(raw) = self.raw_safe {
            let pad = raw.padding.and_then(|s| s.get(entity).copied());
            let policy = if raw.root == Some(entity) {
                EdgeSafePolicy::for_root(raw.ignore.and_then(|s| s.get(entity).copied()), pad)
            } else {
                EdgeSafePolicy::from_padding(pad)
            };
            policy.any().then_some((policy, raw.insets))
        } else {
            None
        };
        let has_view_override = !self.view_overrides.is_empty()
            && self
                .view_overrides
                .iter()
                .any(|hook| self.world.has_type_ref(entity, &hook.component));
        if !has_em && safe.is_none() && !has_view_override {
            return ResolvedStyle::Ref(authored);
        }
        let mut layout = *authored;
        if has_em {
            let fallback = Style::default();
            let style = self.styles.and_then(|s| s.get(entity)).unwrap_or(&fallback);
            let lh =
                crate::ui::render_system::resolve_inherited_line_height(self.world, entity, style);
            layout.resolve_em(lh);
        }
        if has_view_override {
            for hook in self.view_overrides {
                if self.world.has_type_ref(entity, &hook.component) {
                    (hook.apply)(self.world, entity, &mut layout);
                }
            }
        }
        if let Some((policy, insets)) = safe {
            if let Some(mode) = policy.top {
                layout.padding.top = safe_area_padding(layout.padding.top, insets.top, mode);
            }
            if let Some(mode) = policy.right {
                layout.padding.right = safe_area_padding(layout.padding.right, insets.right, mode);
            }
            if let Some(mode) = policy.bottom {
                layout.padding.bottom =
                    safe_area_padding(layout.padding.bottom, insets.bottom, mode);
            }
            if let Some(mode) = policy.left {
                layout.padding.left = safe_area_padding(layout.padding.left, insets.left, mode);
            }
        }
        ResolvedStyle::Owned(layout)
    }
}

impl StyleLookup for LayoutStyleReader<'_> {
    #[inline]
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        LayoutStyleReader::style(self, entity)
    }

    #[inline]
    fn insets(&self, entity: Entity) -> LayoutInsets {
        LayoutStyleReader::insets(self, entity)
    }

    #[inline]
    fn safe_expand(&self, node_idx: usize) -> SafeAreaInsets {
        self.safe_table
            .map_or(SafeAreaInsets::ZERO, |table| table.expand(node_idx))
    }

    #[inline]
    fn safe_expand_stop(&self, node_idx: usize) -> SafeAreaInsets {
        self.safe_table
            .map_or(SafeAreaInsets::ZERO, |table| table.expand_stop(node_idx))
    }

    #[inline]
    fn has_safe_table(&self) -> bool {
        self.safe_table.is_some()
    }

    #[inline]
    fn set_safe_measuring(&self, measuring: bool) {
        if let Some(table) = self.safe_table {
            table.set_measuring(measuring);
        }
    }

    #[inline]
    fn commit_safe_expand(&self, node_idx: usize, actual_expand: SafeAreaInsets) -> bool {
        self.safe_table
            .is_some_and(|table| table.commit_expand(node_idx, actual_expand))
    }

    #[inline]
    fn display_contour(&self) -> Option<DisplayContour> {
        self.safe_table.and_then(SafeAreaTable::display_contour)
    }

    #[inline]
    fn contour_origin(&self) -> Point {
        self.safe_table
            .map_or(Point::ZERO, SafeAreaTable::contour_origin)
    }

    #[inline]
    fn follow_contour(&self, node_idx: usize) -> Option<FollowContour> {
        self.safe_table
            .and_then(|table| table.follow_contour(node_idx))
    }

    #[inline]
    fn node_in_scroll_x(&self, node_idx: usize) -> bool {
        self.safe_table
            .is_some_and(|table| table.node_in_scroll_x(node_idx))
    }

    #[inline]
    fn node_in_scroll_y(&self, node_idx: usize) -> bool {
        self.safe_table
            .is_some_and(|table| table.node_in_scroll_y(node_idx))
    }

    #[inline]
    fn node_outer_radius(&self, node_idx: usize) -> Fixed {
        self.safe_table
            .map_or(Fixed::ZERO, |table| table.node_outer_radius(node_idx))
    }

    #[inline]
    fn children_outer_radius(&self, node_idx: usize) -> Fixed {
        self.safe_table
            .map_or(Fixed::ZERO, |table| table.children_outer_radius(node_idx))
    }

    #[inline]
    fn viewport_scroll(&self, node_idx: usize) -> Point {
        self.safe_table
            .map_or(Point::ZERO, |table| table.viewport_scroll(node_idx))
    }

    #[inline]
    fn children_viewport_scroll(&self, node_idx: usize) -> Point {
        self.safe_table.map_or(Point::ZERO, |table| {
            table.children_viewport_scroll(node_idx)
        })
    }

    #[inline]
    fn child_corner(&self, entity: Entity) -> ChildCorner {
        if let Some(c) = self.concentric.and_then(|s| s.get(entity).copied()) {
            ChildCorner::Concentric(c)
        } else {
            let r = self
                .styles
                .and_then(|s| s.get(entity))
                .map_or(Fixed::ZERO, |s| s.border_radius);
            if r.is_positive() {
                ChildCorner::Fixed(r)
            } else {
                ChildCorner::Sharp
            }
        }
    }
}

fn safe_area_padding(authored: Dimension, inset: Fixed, mode: SafeAreaMode) -> Dimension {
    match authored {
        Dimension::Px(value) => match mode {
            SafeAreaMode::Minimum => Dimension::Px(value.max(inset)),
            SafeAreaMode::Additive => Dimension::Px(value + inset),
        },
        Dimension::Auto | Dimension::Content => Dimension::Px(inset),
        Dimension::Percent(_) | Dimension::Em(_) => authored,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/layout/snapshot.rs"]
mod tests;
