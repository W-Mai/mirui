use crate::ecs::{ComponentKey, Entity, World};
use crate::types::{Rect, Transform, Transform3D};
use crate::ui::OffscreenRender;
use crate::ui::theme::WidgetState;
use crate::ui::view::ViewRegistry;
use alloc::vec::Vec;
use core::cell::Cell;

use super::PaintCoverage;

pub(super) struct PreparedPaint {
    coverage: Vec<Cell<Option<PaintCoverage>>>,
    // The first row records type presence; remaining rows record node membership.
    // Both are invalidated together at the existing paint-batch boundary.
    views: Vec<Cell<usize>>,
    view_count: usize,
    /// The registry's paint revision the rows were laid out for.
    paint_revision: u64,
    view_revisions: Vec<Cell<ViewMembership>>,
    affine: Vec<Cell<Option<Transform>>>,
    nodes: Vec<PreparedNode>,
    subtree_bounds: Vec<Cell<Rect>>,
    subtree_bounds_ready: Cell<bool>,
}

#[derive(Clone, Copy)]
struct ViewMembership {
    revision: u64,
    // A checked lookup hint, not an identity or an invalidation version.
    watch_index: usize,
}

#[derive(Default)]
struct PreparedNode {
    subtree_end: usize,
    visibility: Cell<PaintVisibility>,
    state: Cell<Option<WidgetState>>,
    offscreen: Cell<Option<Option<OffscreenRender>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PaintVisibility {
    #[default]
    Unknown,
    Hidden,
    // Visibility is known; clipping remains lazy.
    Visible,
    Unclipped,
    Clipped,
}

impl PaintVisibility {
    fn resolve_clip(world: &World, entity: Entity) -> Self {
        if crate::ui::widgets::follow_bounds::clip(world, entity).is_some() {
            Self::Clipped
        } else {
            Self::Unclipped
        }
    }

    fn resolve_with(
        world: &World,
        entity: Entity,
        lookup: &crate::ui::branch::VisibilityLookup,
    ) -> Self {
        if lookup.is_effectively_hidden(entity) {
            Self::Hidden
        } else {
            Self::resolve_clip(world, entity)
        }
    }
}

impl PreparedPaint {
    pub(super) fn prepare_subtrees(
        &mut self,
        tree: &crate::ui::layout::SnapshotTree,
        structure_changed: bool,
    ) {
        if tree.is_empty() || (!structure_changed && self.subtree_end(0) == Some(self.nodes.len()))
        {
            return;
        }
        fn visit(
            tree: &crate::ui::layout::SnapshotTree,
            node_idx: u32,
            entries: &mut [PreparedNode],
            index: &mut usize,
        ) {
            let start = *index;
            *index += 1;
            for child_idx in tree.child_indices(node_idx) {
                visit(tree, child_idx, entries, index);
            }
            entries[start].subtree_end = *index;
        }
        visit(
            tree,
            crate::ui::layout::SnapshotTree::ROOT,
            &mut self.nodes,
            &mut 0,
        );
    }

    pub(super) fn subtree_end(&self, index: usize) -> Option<usize> {
        let end = self.nodes.get(index)?.subtree_end;
        (end > index && end <= self.nodes.len()).then_some(end)
    }

    #[inline]
    pub(super) fn set_subtree_bounds(&self, index: usize, bounds: Rect) {
        if let Some(slot) = self.subtree_bounds.get(index) {
            slot.set(bounds);
        }
    }

    #[inline]
    pub(super) fn mark_subtree_bounds_ready(&self) {
        self.subtree_bounds_ready.set(true);
    }

    #[inline]
    pub(super) fn invalidate_subtree_bounds(&self) {
        self.subtree_bounds_ready.set(false);
    }

    #[inline]
    pub(super) fn subtree_bounds(&self, index: usize) -> Option<Rect> {
        if !self.subtree_bounds_ready.get() {
            return None;
        }
        self.subtree_bounds.get(index).map(Cell::get)
    }

    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            coverage: Vec::with_capacity(capacity),
            views: Vec::new(),
            view_count: 0,
            paint_revision: 0,
            view_revisions: Vec::new(),
            affine: Vec::new(),
            nodes: Vec::with_capacity(capacity),
            subtree_bounds: Vec::with_capacity(capacity),
            subtree_bounds_ready: Cell::new(false),
        }
    }

    /// Lay the rows out for `len` nodes and a paint order of `view_count`
    /// views at the registry's `paint_revision`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn resize(&mut self, len: usize, view_count: usize, paint_revision: u64) {
        self.resize_for_world(len, view_count, paint_revision, true);
    }

    /// Lay the rows out for `len` nodes, allocating the per-node affine cache
    /// lazily only once the world actually contains transform components.
    ///
    /// When `stable_entities` is true and the existing row layout already matches
    /// `(len, registry)`, preserves cached per-entity view bitmasks across
    /// layout recomputes (still verifying every paint view's membership revision
    /// via `clear_for_frame`).
    pub(super) fn prepare_for_layout(
        &mut self,
        world: &World,
        registry: Option<&ViewRegistry>,
        len: usize,
        has_transforms: bool,
        stable_entities: bool,
    ) {
        let view_count = registry.map_or(0, |r| r.paint_iter().len());
        let paint_revision = registry.map_or(0, ViewRegistry::paint_revision);
        let affine_ready = !has_transforms || self.affine.len() == len;
        if stable_entities
            && self.nodes.len() == len
            && self.coverage.len() == len
            && self.subtree_bounds.len() == len
            && affine_ready
            && let Some(registry) = registry
            && self.laid_out_for(registry)
        {
            self.clear_for_frame(world, registry);
            return;
        }
        self.resize_for_world(len, view_count, paint_revision, has_transforms);
    }

    /// Lay the rows out for `len` nodes, allocating the per-node affine cache
    /// lazily only once the world actually contains transform components.
    pub(super) fn resize_for_world(
        &mut self,
        len: usize,
        view_count: usize,
        paint_revision: u64,
        has_transforms: bool,
    ) {
        self.paint_revision = paint_revision;
        self.coverage.resize_with(len, || Cell::new(None));
        if has_transforms || !self.affine.is_empty() {
            let affine_capacity = self.coverage.capacity().max(len);
            if self.affine.capacity() < affine_capacity {
                self.affine
                    .reserve_exact(affine_capacity - self.affine.len());
            }
            self.affine.resize_with(len, || Cell::new(None));
        }
        self.nodes.resize_with(len, PreparedNode::default);
        self.subtree_bounds
            .resize_with(len, || Cell::new(Rect::ZERO));
        self.view_count = view_count;
        self.view_revisions.resize_with(view_count, || {
            Cell::new(ViewMembership {
                revision: 0,
                watch_index: usize::MAX,
            })
        });
        let view_capacity = (self.coverage.capacity() + 1) * self.view_stride();
        if self.views.capacity() < view_capacity {
            self.views.reserve_exact(view_capacity - self.views.len());
        }
        self.views
            .resize_with((len + 1) * self.view_stride(), || Cell::new(0));
        self.clear();
    }

    pub(super) fn clear(&self) {
        self.clear_frame();
        for entry in &self.views {
            entry.set(0);
        }
    }

    pub(super) fn clear_frame(&self) {
        self.subtree_bounds_ready.set(false);
        self.clear_coverage();
        for entry in &self.affine {
            entry.set(None);
        }
        for entry in &self.nodes {
            entry.visibility.set(PaintVisibility::Unknown);
            entry.state.set(None);
            entry.offscreen.set(None);
        }
    }

    pub(super) fn clear_states(&self) {
        for entry in &self.nodes {
            entry.state.set(None);
        }
    }

    /// Synchronize cached component membership revisions against `registry`.
    /// Returns `true` when any paint view's membership changed since last frame.
    fn sync_view_memberships(&self, world: &World, registry: &ViewRegistry) -> bool {
        let mut membership_changed = false;
        for (index, view) in registry.paint_iter().enumerate() {
            let previous = self.view_revisions[index].get();
            let (watch_index, revision) =
                view.component_filter_ref()
                    .map_or((usize::MAX, 0), |key| match key {
                        ComponentKey::Type(type_id) => world
                            .component_membership_revision_by_id(*type_id, previous.watch_index),
                        ComponentKey::Dynamic(id) => {
                            (usize::MAX, world.dynamic_membership_revision(*id))
                        }
                    });
            self.view_revisions[index].set(ViewMembership {
                revision,
                watch_index,
            });
            membership_changed |= previous.revision != revision;
        }
        membership_changed
    }

    /// Keep cached geometry and view data when geometry and paint memberships are unchanged.
    /// Returns `true` when `PreparedPaint` remained valid for reuse without a full clear.
    pub(super) fn refresh_for_paint_only(
        &self,
        world: &World,
        registry: &ViewRegistry,
        keep_states: bool,
    ) -> bool {
        if !self.laid_out_for(registry) || self.sync_view_memberships(world, registry) {
            self.clear();
            return false;
        }
        if !keep_states {
            self.clear_states();
        }
        true
    }

    pub(super) fn clear_for_frame(&self, world: &World, registry: &ViewRegistry) {
        self.clear_frame();
        if !self.laid_out_for(registry) || self.sync_view_memberships(world, registry) {
            for entry in &self.views {
                entry.set(0);
            }
        }
    }

    pub(super) fn clear_coverage(&self) {
        for entry in &self.coverage {
            entry.set(None);
        }
    }

    #[inline]
    pub(super) fn clear_coverage_at(&self, position: usize) {
        if let Some(slot) = self.coverage.get(position) {
            slot.set(None);
        }
    }

    /// Whether the rows are laid out for `registry`'s paint order.
    fn laid_out_for(&self, registry: &ViewRegistry) -> bool {
        self.view_count == registry.paint_iter().len()
            && self.paint_revision == registry.paint_revision()
    }

    fn view_stride(&self) -> usize {
        1 + self.view_count.div_ceil(usize::BITS as usize)
    }

    pub(super) fn matching_views(
        &self,
        world: &World,
        registry: &ViewRegistry,
        entity: Entity,
        position: usize,
    ) -> Option<PreparedViews<'_>> {
        if !self.laid_out_for(registry) {
            return None;
        }
        let stride = self.view_stride();
        let present = self.views.get(..stride)?;
        let row = self
            .views
            .get((position + 1) * stride..(position + 2) * stride)?;
        if present[0].get() == 0 {
            for (index, view) in registry.paint_iter().enumerate() {
                if view
                    .component_filter_ref()
                    .is_none_or(|kind| world.has_any_by_key_ref(kind))
                {
                    let word = &present[1 + index / usize::BITS as usize];
                    word.set(word.get() | (1 << (index % usize::BITS as usize)));
                }
            }
            present[0].set(1);
        }
        if row[0].get() == 0 {
            let present = PreparedViews {
                words: &present[1..],
            };
            let mut next = present.next_index(0);
            while let Some(index) = next {
                let view = registry.paint_at(index)?;
                if view
                    .component_filter_ref()
                    .is_none_or(|kind| world.has_type_ref(entity, kind))
                {
                    let word = &row[1 + index / usize::BITS as usize];
                    word.set(word.get() | (1 << (index % usize::BITS as usize)));
                }
                next = present.next_index(index + 1);
            }
            row[0].set(1);
        }
        Some(PreparedViews { words: &row[1..] })
    }

    pub(super) fn get(&self, position: usize) -> Option<PaintCoverage> {
        self.coverage.get(position).and_then(Cell::get)
    }

    pub(super) fn cached_visibility(&self, position: usize) -> Option<PaintVisibility> {
        let visibility = self.nodes.get(position)?.visibility.get();
        (visibility != PaintVisibility::Unknown).then_some(visibility)
    }

    pub(super) fn set(&self, position: usize, coverage: PaintCoverage) {
        if let Some(entry) = self.coverage.get(position) {
            entry.set(Some(coverage));
        }
    }
}

pub(super) fn hidden(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> bool {
    let entry = preparation
        .and_then(|prepared| prepared.nodes.get(position))
        .map(|node| &node.visibility);
    match entry.map(Cell::get) {
        Some(PaintVisibility::Hidden) => true,
        Some(PaintVisibility::Visible | PaintVisibility::Unclipped | PaintVisibility::Clipped) => {
            false
        }
        Some(PaintVisibility::Unknown) | None => {
            let hidden = crate::ui::branch::is_effectively_hidden(world, entity);
            if let Some(entry) = entry {
                entry.set(if hidden {
                    PaintVisibility::Hidden
                } else {
                    PaintVisibility::Visible
                });
            }
            hidden
        }
    }
}

/// Visibility with a pre-hoisted `VisibilityLookup` (the render walk avoids
/// per-node `is_effectively_hidden` storage probes on cache misses).
pub(super) fn visibility_with(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
    lookup: &crate::ui::branch::VisibilityLookup,
) -> PaintVisibility {
    let entry = preparation
        .and_then(|prepared| prepared.nodes.get(position))
        .map(|node| &node.visibility);
    let visibility = match entry.map(Cell::get) {
        Some(PaintVisibility::Unknown) | None => {
            PaintVisibility::resolve_with(world, entity, lookup)
        }
        Some(PaintVisibility::Visible) => PaintVisibility::resolve_clip(world, entity),
        Some(visibility) => return visibility,
    };
    if let Some(entry) = entry {
        entry.set(visibility);
    }
    visibility
}

pub(super) fn state(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> WidgetState {
    let entry = preparation
        .and_then(|prepared| prepared.nodes.get(position))
        .map(|node| &node.state);
    if let Some(state) = entry.and_then(Cell::get) {
        return state;
    }
    let state = super::resolve_widget_state(world, entity);
    if let Some(entry) = entry {
        entry.set(Some(state));
    }
    state
}

pub(super) fn offscreen(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> Option<OffscreenRender> {
    let entry = preparation
        .and_then(|prepared| prepared.nodes.get(position))
        .map(|node| &node.offscreen);
    if let Some(config) = entry.and_then(Cell::get) {
        return config;
    }
    let config = crate::ui::offscreen::config(world, entity);
    if let Some(entry) = entry {
        entry.set(Some(config));
    }
    config
}

pub(super) fn transforms(
    parent_affine: &Transform,
    parent_projective: &Transform3D,
    world: &World,
    entity: Entity,
    rect: Rect,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> (Transform, Transform3D) {
    let mut affine = Transform::IDENTITY;
    let mut projective = Transform3D::IDENTITY;
    transforms_into(
        parent_affine,
        parent_projective,
        world,
        entity,
        &rect,
        position,
        preparation,
        &mut affine,
        &mut projective,
    );
    (affine, projective)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transforms_into(
    parent_affine: &Transform,
    parent_projective: &Transform3D,
    world: &World,
    entity: Entity,
    rect: &Rect,
    position: usize,
    preparation: Option<&PreparedPaint>,
    out_affine: &mut Transform,
    out_projective: &mut Transform3D,
) {
    let entry = preparation.and_then(|prepared| prepared.affine.get(position));
    if let Some(affine) = entry.and_then(Cell::get) {
        *out_affine = affine;
        *out_projective = Transform3D::IDENTITY;
        return;
    }
    resolve_transforms_slow(
        parent_affine,
        parent_projective,
        world,
        entity,
        rect,
        entry,
        out_affine,
        out_projective,
    );
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn resolve_transforms_slow(
    parent_affine: &Transform,
    parent_projective: &Transform3D,
    world: &World,
    entity: Entity,
    rect: &Rect,
    entry: Option<&Cell<Option<Transform>>>,
    out_affine: &mut Transform,
    out_projective: &mut Transform3D,
) {
    let (affine, projective) =
        super::render_transforms(*parent_affine, *parent_projective, world, entity, *rect);
    if projective.is_identity()
        && let Some(entry) = entry
    {
        entry.set(Some(affine));
    }
    *out_affine = affine;
    *out_projective = projective;
}

pub(super) struct PreparedViews<'a> {
    words: &'a [Cell<usize>],
}

impl PreparedViews<'_> {
    pub(super) fn next_index(&self, start: usize) -> Option<usize> {
        let bits = usize::BITS as usize;
        let mut word = start / bits;
        let mut available = self.words.get(word)?.get() & (usize::MAX << (start % bits));
        loop {
            if available != 0 {
                return Some(word * bits + available.trailing_zeros() as usize);
            }
            word += 1;
            available = self.words.get(word)?.get();
        }
    }

    #[cfg(test)]
    fn contains(&self, index: usize) -> bool {
        self.words[index / usize::BITS as usize].get() & (1 << (index % usize::BITS as usize)) != 0
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/render_system/prepared_paint/subtree_tests.rs"]
mod subtree_tests;
#[cfg(test)]
#[path = "../../../tests/unit/ui/render_system/prepared_paint/tests.rs"]
mod tests;
