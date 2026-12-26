//! Flat retained layout snapshot representation (`SnapshotTree` + 64-byte `SnapshotNode`).
//!
//! Active nodes are stored contiguously in BFS level order so every parent's
//! direct children occupy a single slice `nodes[first_child .. first_child + child_count]`.
//! Style values remain in `World` (`SparseSet<Style>`) and are validated via a
//! deterministic 64-bit `style_hash` rather than duplicating `LayoutStyle` per node.

use alloc::vec::Vec;
use core::ops::{Deref, Range};

use crate::ecs::sparse_set::SparseSet;
use crate::ecs::{Entity, World};
use crate::surface::{SafeAreaInsets, SafeAreaSignal};
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::widgets::follow_bounds::{FollowBounds, FollowState};
use crate::ui::{RespectSafeArea, SafeAreaMode, Style};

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

pub(crate) trait StyleLookup {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_>;

    #[inline]
    fn insets(&self, _entity: Entity) -> LayoutInsets {
        LayoutInsets::ZERO
    }
}

/// Fast zero-allocation effective `LayoutStyle` reader backed directly by `World` storages.
#[derive(Clone, Copy)]
pub(crate) struct LayoutStyleReader<'w> {
    world: &'w World,
    styles: Option<&'w SparseSet<Style>>,
    follow_bounds: Option<(&'w SparseSet<FollowBounds>, &'w SparseSet<FollowState>)>,
    safe_area: Option<(&'w SparseSet<RespectSafeArea>, SafeAreaInsets)>,
    view_overrides: &'w [crate::ui::view::LayoutStyleHook],
    scrollbar: Option<&'w crate::ui::widgets::scrollbar::ScrollbarDriver>,
}

impl<'w> LayoutStyleReader<'w> {
    #[inline]
    pub(crate) fn new(world: &'w World) -> Self {
        let styles = world.storage::<Style>();
        let follow_bounds = match world.storage::<FollowBounds>().filter(|s| !s.is_empty()) {
            Some(fb) => world
                .storage::<FollowState>()
                .filter(|s| !s.is_empty())
                .map(|fs| (fb, fs)),
            None => None,
        };
        let safe_area = world
            .storage::<RespectSafeArea>()
            .filter(|s| !s.is_empty())
            .and_then(|rsa| {
                world
                    .resource::<SafeAreaSignal>()
                    .map(|sig| (rsa, sig.get_untracked()))
            });
        let view_overrides = world
            .resource::<crate::ui::view::ViewRegistry>()
            .map_or(&[][..], |registry| {
                registry.active_layout_style_hooks(world)
            });
        let scrollbar = world
            .resource::<crate::ui::widgets::scrollbar::ScrollbarRuntime>()
            .map(|rt| rt.0);
        Self {
            world,
            styles,
            follow_bounds,
            safe_area,
            view_overrides,
            scrollbar,
        }
    }

    #[inline]
    pub(crate) fn style(&self, entity: Entity) -> ResolvedStyle<'w> {
        let Some(style) = self.styles.and_then(|s| s.get(entity)) else {
            return ResolvedStyle::Ref(&DEFAULT_LAYOUT_STYLE);
        };
        if self.follow_bounds.is_none()
            && self.safe_area.is_none()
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
        if self.follow_bounds.is_none()
            && self.safe_area.is_none()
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
        let (scrollbar_right, scrollbar_bottom) = match self.scrollbar {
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
        let follow = self
            .follow_bounds
            .filter(|(fb, _)| fb.contains(entity))
            .and_then(|(_, fs)| fs.get(entity));
        let safe = self
            .safe_area
            .and_then(|(rsa, insets)| rsa.get(entity).copied().map(|policy| (policy, insets)));
        let has_view_override = !self.view_overrides.is_empty()
            && self
                .view_overrides
                .iter()
                .any(|hook| self.world.has_type_ref(entity, &hook.component));
        if !has_em && follow.is_none() && safe.is_none() && !has_view_override {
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
        if let Some(state) = follow {
            crate::ui::widgets::follow_bounds::apply_follow_state(state, &mut layout);
        }
        if has_view_override {
            for hook in self.view_overrides {
                if self.world.has_type_ref(entity, &hook.component) {
                    (hook.apply)(self.world, entity, &mut layout);
                }
            }
        }
        if let Some((policy, insets)) = safe {
            if policy.top {
                layout.padding.top = safe_area_padding(layout.padding.top, insets.top, policy.mode);
            }
            if policy.right {
                layout.padding.right =
                    safe_area_padding(layout.padding.right, insets.right, policy.mode);
            }
            if policy.bottom {
                layout.padding.bottom =
                    safe_area_padding(layout.padding.bottom, insets.bottom, policy.mode);
            }
            if policy.left {
                layout.padding.left =
                    safe_area_padding(layout.padding.left, insets.left, policy.mode);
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
