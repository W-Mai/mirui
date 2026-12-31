//! Flat retained layout snapshot representation (`SnapshotTree`, 64-byte `SnapshotNode`,
//! `ParkedArena`) and lightweight flat offline builder (`LayoutTree`).
//!
//! Active nodes are stored contiguously in BFS level order so every parent's
//! direct children occupy a single slice `nodes[first_child .. first_child + child_count]`.

use alloc::vec::Vec;
use core::ops::Range;

use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};

use super::lookup::{LayoutEnv, ResolvedStyle, StyleLookup};
use super::style::{
    AspectRatio, DEFAULT_LAYOUT_STYLE, LayoutFlags, LayoutStyle, Padding, Position,
    hash_layout_style_with_extras, mix_hash,
};

#[cfg(any(test, kani))]
use super::style::hash_layout_style;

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

/// Compact 64-byte retained layout node stored in [`SnapshotTree`].
///
/// Field layout is zero-padded across both 32-bit and 64-bit targets:
/// `style_hash`(8) + `entity`(8) + `rect`(16) + 6x`Fixed`(24) + `first_child`(4)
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

    #[cfg(any(test, kani))]
    #[inline]
    pub(crate) fn new_with_insets(
        entity: Entity,
        style: &LayoutStyle,
        insets: LayoutInsets,
    ) -> Self {
        Self::new_with_extras(entity, style, insets, None)
    }

    #[inline]
    pub(crate) fn new_with_extras(
        entity: Entity,
        style: &LayoutStyle,
        insets: LayoutInsets,
        aspect_ratio: Option<Fixed>,
    ) -> Self {
        Self::new_with_hash(
            entity,
            style,
            hash_layout_style_with_extras(style, insets, aspect_ratio),
        )
    }

    #[inline]
    pub(crate) fn new_with_hash(entity: Entity, style: &LayoutStyle, style_hash: u64) -> Self {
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
        node.set_style_with_hash(style, style_hash);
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

    /// Resolve horizontal padding + border + scrollbar insets using `ref_w` when known
    /// (so `Dimension::Percent` padding participates in content measurement when the
    /// container's own width is statically known).
    #[inline]
    pub(crate) fn resolved_inset_x(
        padding: Padding,
        insets: LayoutInsets,
        ref_w: Option<Fixed>,
    ) -> Fixed {
        let edge = |d: Dimension| match (d, ref_w) {
            (Dimension::Px(v), _) => v.max(Fixed::ZERO),
            (Dimension::Percent(_), Some(w)) => {
                d.resolve(w).unwrap_or(Fixed::ZERO).max(Fixed::ZERO)
            }
            _ => Fixed::ZERO,
        };
        edge(padding.left)
            + edge(padding.right)
            + insets.border.max(Fixed::ZERO) * Fixed::from_int(2)
            + insets.scrollbar_right.max(Fixed::ZERO)
    }

    /// Resolve vertical padding + border + scrollbar insets using `ref_h` when known.
    #[inline]
    pub(crate) fn resolved_inset_y(
        padding: Padding,
        insets: LayoutInsets,
        ref_h: Option<Fixed>,
    ) -> Fixed {
        let edge = |d: Dimension| match (d, ref_h) {
            (Dimension::Px(v), _) => v.max(Fixed::ZERO),
            (Dimension::Percent(_), Some(h)) => {
                d.resolve(h).unwrap_or(Fixed::ZERO).max(Fixed::ZERO)
            }
            _ => Fixed::ZERO,
        };
        edge(padding.top)
            + edge(padding.bottom)
            + insets.border.max(Fixed::ZERO) * Fixed::from_int(2)
            + insets.scrollbar_bottom.max(Fixed::ZERO)
    }

    #[cfg(kani)]
    #[inline]
    pub(crate) fn static_inset_x(padding: Padding, insets: LayoutInsets) -> Fixed {
        Self::resolved_inset_x(padding, insets, None)
    }

    #[cfg(kani)]
    #[inline]
    pub(crate) fn static_inset_y(padding: Padding, insets: LayoutInsets) -> Fixed {
        Self::resolved_inset_y(padding, insets, None)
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

    #[cfg(any(test, kani))]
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

/// Stable handle for a node inside a standalone [`LayoutTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayoutId(u32);

impl LayoutId {
    /// Handle of the root node in every [`LayoutTree`].
    pub const ROOT: Self = Self(0);

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy)]
struct TreeEntry {
    style: LayoutStyle,
    insets: LayoutInsets,
    aspect_ratio: Option<Fixed>,
    intrinsic_w: Option<Fixed>,
    intrinsic_h: Option<Fixed>,
    clamp_auto_width: bool,
    scrolls_x: bool,
    parent: Option<u32>,
}

struct TreeStyleLookup<'a> {
    entries: &'a [TreeEntry],
}

impl StyleLookup for TreeStyleLookup<'_> {
    #[inline]
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        self.entries
            .get(entity.id as usize)
            .map_or(ResolvedStyle::Ref(&DEFAULT_LAYOUT_STYLE), |e| {
                ResolvedStyle::Ref(&e.style)
            })
    }

    #[inline]
    fn insets(&self, entity: Entity) -> LayoutInsets {
        self.entries
            .get(entity.id as usize)
            .map_or(LayoutInsets::ZERO, |e| e.insets)
    }

    #[inline]
    fn aspect_ratio(&self, entity: Entity) -> Option<Fixed> {
        self.entries
            .get(entity.id as usize)
            .and_then(|e| e.aspect_ratio)
    }
}

/// Standalone flat layout tree backed directly by the single [`SnapshotTree`] solver.
///
/// Intended for offline layout tools, benchmarks, and unit tests without spinning up
/// a full `World`. Once [`LayoutTree::prepare`] has been called (or after the first
/// [`LayoutTree::compute`]), repeated `compute` calls allocate zero heap memory.
pub struct LayoutTree {
    entries: Vec<TreeEntry>,
    child_links: Vec<(u32, u32)>,
    snapshot: SnapshotTree,
    dirty: bool,
}

impl LayoutTree {
    /// Create a standalone tree whose root has `style`.
    pub fn new(root_style: LayoutStyle) -> Self {
        let mut tree = Self {
            entries: Vec::new(),
            child_links: Vec::new(),
            snapshot: SnapshotTree::default(),
            dirty: true,
        };
        tree.entries.push(TreeEntry {
            style: root_style,
            insets: LayoutInsets::ZERO,
            aspect_ratio: None,
            intrinsic_w: None,
            intrinsic_h: None,
            clamp_auto_width: false,
            scrolls_x: false,
            parent: None,
        });
        tree
    }

    /// Root handle (`LayoutId::ROOT`).
    #[inline]
    pub const fn root(&self) -> LayoutId {
        LayoutId::ROOT
    }

    /// Append a child under `parent` and return its handle.
    pub fn add_child(&mut self, parent: LayoutId, style: LayoutStyle) -> LayoutId {
        debug_assert!((parent.0 as usize) < self.entries.len());
        let id = self.entries.len() as u32;
        self.entries.push(TreeEntry {
            style,
            insets: LayoutInsets::ZERO,
            aspect_ratio: None,
            intrinsic_w: None,
            intrinsic_h: None,
            clamp_auto_width: false,
            scrolls_x: false,
            parent: Some(parent.0),
        });
        self.child_links.push((parent.0, id));
        self.dirty = true;
        LayoutId(id)
    }

    /// Total number of nodes in the tree.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read a node's [`LayoutStyle`].
    #[inline]
    pub fn style(&self, id: LayoutId) -> &LayoutStyle {
        &self.entries[id.index()].style
    }

    /// Mutate a node's [`LayoutStyle`] in place without invalidating structure.
    #[inline]
    pub fn style_mut(&mut self, id: LayoutId) -> &mut LayoutStyle {
        let entry = &mut self.entries[id.index()];
        if !self.dirty
            && let Some(node_idx) = self.snapshot.node_index(Self::entity(id.0))
        {
            // Keep style_hash refreshed lazily on next prepare/compute.
            let _ = node_idx;
            self.dirty = true;
        }
        &mut entry.style
    }

    /// Configure explicit intrinsic content dimensions (for leaf text / widgets in tests).
    #[inline]
    pub fn set_intrinsic_size(&mut self, id: LayoutId, width: Fixed, height: Fixed) {
        let entry = &mut self.entries[id.index()];
        entry.intrinsic_w = Some(width);
        entry.intrinsic_h = Some(height);
        self.dirty = true;
    }

    /// Configure optional per-axis intrinsic dimensions.
    #[inline]
    pub fn set_intrinsic_opt(&mut self, id: LayoutId, width: Option<Fixed>, height: Option<Fixed>) {
        let entry = &mut self.entries[id.index()];
        entry.intrinsic_w = width;
        entry.intrinsic_h = height;
        self.dirty = true;
    }

    /// Configure optional sparse [`AspectRatio`] constraint on `id`.
    #[inline]
    pub fn set_aspect_ratio(&mut self, id: LayoutId, ratio: AspectRatio) {
        self.entries[id.index()].aspect_ratio = ratio.is_active().then_some(ratio.0);
        self.dirty = true;
    }

    /// Configure border inset on `id`.
    #[inline]
    pub fn set_border_inset(&mut self, id: LayoutId, border: Fixed) {
        self.entries[id.index()].insets.border = border;
        self.dirty = true;
    }

    /// Configure reserved scrollbar gutter insets on `id`.
    #[inline]
    pub fn set_scrollbar_insets(&mut self, id: LayoutId, right: Fixed, bottom: Fixed) {
        let insets = &mut self.entries[id.index()].insets;
        insets.scrollbar_right = right;
        insets.scrollbar_bottom = bottom;
        self.dirty = true;
    }

    /// Mark `id` as compressible auto-width text leaf (`CLAMP_AUTO_WIDTH`).
    #[inline]
    pub fn set_clamp_auto_width(&mut self, id: LayoutId, enabled: bool) {
        self.entries[id.index()].clamp_auto_width = enabled;
        self.dirty = true;
    }

    /// Mark `id` as horizontally scrollable (`SCROLLS_X`).
    #[inline]
    pub fn set_scrolls_x(&mut self, id: LayoutId, enabled: bool) {
        self.entries[id.index()].scrolls_x = enabled;
        self.dirty = true;
    }

    /// Materialize the flat BFS [`SnapshotTree`] so subsequent [`Self::compute`] calls
    /// execute with zero heap allocations.
    pub fn prepare(&mut self) {
        if !self.dirty {
            return;
        }
        let n = self.entries.len();
        self.snapshot.nodes.clear();
        if self.snapshot.nodes.capacity() < n {
            self.snapshot.nodes.reserve(n - self.snapshot.nodes.len());
        }
        let make_node = |id: u32, entries: &[TreeEntry]| {
            let e = &entries[id as usize];
            let mut node =
                SnapshotNode::new_with_extras(Self::entity(id), &e.style, e.insets, e.aspect_ratio);
            node.set_intrinsic_width(e.intrinsic_w);
            node.set_intrinsic_height_opt(e.intrinsic_h);
            node.flags
                .set(LayoutFlags::CLAMP_AUTO_WIDTH, e.clamp_auto_width);
            node.flags.set(LayoutFlags::SCROLLS_X, e.scrolls_x);
            node
        };
        if n == 0 {
            self.dirty = false;
            return;
        }
        self.snapshot.nodes.push(make_node(0, &self.entries));
        let mut cursor = 0usize;
        while cursor < self.snapshot.nodes.len() {
            let parent_id = self.snapshot.nodes[cursor].entity.id;
            let first_child = self.snapshot.nodes.len() as u32;
            for &(p, c) in &self.child_links {
                if p == parent_id {
                    self.snapshot.nodes.push(make_node(c, &self.entries));
                }
            }
            let count = (self.snapshot.nodes.len() as u32) - first_child;
            self.snapshot.nodes[cursor].first_child = first_child;
            self.snapshot.nodes[cursor].child_count = u16::try_from(count).unwrap_or(u16::MAX);
            cursor += 1;
        }
        self.snapshot.rebuild_indices();
        self.dirty = false;
    }

    /// Run full Flexbox layout on this tree using the single [`SnapshotTree`] solver.
    pub fn compute(&mut self, x: Fixed, y: Fixed, avail_w: Fixed, avail_h: Fixed) {
        self.prepare();
        let lookup = TreeStyleLookup {
            entries: &self.entries,
        };
        super::solver::compute_snapshot_layout(
            &mut self.snapshot,
            &lookup,
            LayoutEnv::NONE,
            x,
            y,
            avail_w,
            avail_h,
        );
    }

    /// Computed rectangle for `id` after [`Self::compute`].
    #[inline]
    pub fn rect(&self, id: LayoutId) -> Rect {
        self.snapshot
            .node_index(Self::entity(id.0))
            .map_or(Rect::ZERO, |idx| self.snapshot.node(idx).rect)
    }

    /// Direct children of `id` in insertion order.
    pub fn children(&self, id: LayoutId) -> impl Iterator<Item = LayoutId> + '_ {
        self.child_links
            .iter()
            .filter_map(move |&(p, c)| (p == id.0).then_some(LayoutId(c)))
    }

    /// Parent of `id`, if not root.
    #[inline]
    pub fn parent(&self, id: LayoutId) -> Option<LayoutId> {
        self.entries[id.index()].parent.map(LayoutId)
    }

    /// Run `solve_fixed_box_snapshot_leaf` for unit tests and Kani proofs.
    #[cfg(any(test, kani))]
    pub(crate) fn solve_fixed_box_leaf(
        &mut self,
        parent: LayoutId,
        child_offset: usize,
        next_style: LayoutStyle,
    ) -> Option<Rect> {
        self.prepare();
        let parent_idx = self.snapshot.node_index(Self::entity(parent.0))?;
        let lookup = TreeStyleLookup {
            entries: &self.entries,
        };
        super::solver::fast_leaf::solve_fixed_box_snapshot_leaf(
            &self.snapshot,
            parent_idx,
            child_offset,
            &lookup,
            next_style,
        )
    }

    /// Run `solve_fixed_box_intrinsic_snapshot_leaf` for unit tests.
    #[cfg(test)]
    pub(crate) fn solve_fixed_box_intrinsic_leaf(
        &mut self,
        parent: LayoutId,
        child_offset: usize,
        intrinsic_w: Fixed,
        intrinsic_h: Fixed,
        depends_w: bool,
    ) -> Option<Rect> {
        self.prepare();
        let parent_idx = self.snapshot.node_index(Self::entity(parent.0))?;
        let lookup = TreeStyleLookup {
            entries: &self.entries,
        };
        super::solver::fast_leaf::solve_fixed_box_intrinsic_snapshot_leaf(
            &self.snapshot,
            parent_idx,
            child_offset,
            &lookup,
            intrinsic_w,
            intrinsic_h,
            depends_w,
        )
    }

    #[inline]
    const fn entity(id: u32) -> Entity {
        Entity { id, generation: 0 }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/layout/snapshot.rs"]
mod tests;
