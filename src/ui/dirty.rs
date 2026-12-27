//! Dirty tracking — per-entity, no parent→child propagation. A parent's
//! `Dirty` only contributes its own rect; descendants are unaffected
//! unless they're marked too. Use `World::mark_subtree_dirty` when a global
//! change (theme swap, viewport resize) needs every entity flagged. Transform
//! damage follows descendants during collection without invalidating their content.

use crate::ecs::{Entity, SparseSet, World};
use crate::types::{Fixed, Rect};
use alloc::vec::Vec;

mod coverage;
mod math;
mod physical;
mod regions;
pub(crate) use math::VisualDirty;
pub(crate) use regions::RegionSet;
#[cfg(test)]
#[path = "../../tests/unit/ui/dirty/baseline_tests.rs"]
mod baseline_tests;
#[cfg(test)]
#[path = "../../tests/unit/ui/dirty/traversal_tests.rs"]
mod traversal_tests;
pub(crate) use coverage::PaintCoverage;

/// Dirty flag component — marks an entity as needing redraw.
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct Dirty;

impl crate::ecs::Component for Dirty {}

impl crate::ecs::Component for VisualDirty {}

impl VisualDirty {
    pub(crate) fn prepare(world: &mut World, entity: Entity) -> Option<Self> {
        let layout = world.remove::<Dirty>(entity).is_some();
        let previous = world.get::<Self>(entity).copied();
        let (reported, stored) = Self::prepare_transition(previous, layout);
        if let Some(next) = stored {
            if let Some(slot) = world.get_mut::<Self>(entity) {
                *slot = next;
            } else {
                world.insert(entity, next);
            }
        }
        reported
    }

    pub(crate) fn acknowledge(world: &mut World, entity: Entity) {
        if world
            .get::<Self>(entity)
            .copied()
            .is_some_and(Self::should_clear_on_acknowledge)
        {
            world.remove::<Self>(entity);
        }
    }
}

struct DirtyTraversalStack(Option<Vec<Entity>>);

struct DirtyTraversal<'a> {
    world: &'a mut World,
    stack: Vec<Entity>,
}

impl<'a> DirtyTraversal<'a> {
    fn new(world: &'a mut World, root: Entity) -> Self {
        if world.resource::<DirtyTraversalStack>().is_none() {
            world.insert_resource(DirtyTraversalStack(Some(Vec::new())));
        }
        let stack = world
            .resource_mut::<DirtyTraversalStack>()
            .and_then(|storage| storage.0.take())
            .expect("dirty traversal cannot be nested");
        let mut traversal = Self { world, stack };
        traversal.stack.push(root);
        traversal
    }

    fn walk(mut self, mark: bool) {
        use crate::ui::Children;
        while let Some(entity) = self.stack.pop() {
            if mark && crate::ui::branch::is_effectively_hidden(self.world, entity) {
                continue;
            }
            if mark {
                self.world.insert(entity, Dirty);
            } else {
                self.world.remove::<Dirty>(entity);
                self.world.remove::<VisualDirty>(entity);
            }
            if let Some(children) = self.world.get::<Children>(entity) {
                self.stack.extend(children.0.iter().copied());
            }
        }
    }

    fn prepare(mut self) -> (usize, usize, u32) {
        use crate::ui::Children;
        let mut missing_computed = 0usize;
        let mut missing_prev = 0usize;
        let mut max_entity_id = 0u32;
        while let Some(entity) = self.stack.pop() {
            if self.world.has::<super::Widget>(entity) && self.world.has::<super::Style>(entity) {
                max_entity_id = max_entity_id.max(entity.id);
                missing_computed += usize::from(!self.world.has::<super::ComputedRect>(entity));
                missing_prev += usize::from(!self.world.has::<PaintedCoverage>(entity));
            }
            self.world.insert(entity, Dirty);
            if let Some(children) = self.world.get::<Children>(entity) {
                self.stack.extend(children.0.iter().copied());
            }
        }
        (missing_computed, missing_prev, max_entity_id)
    }

    fn visit(mut self, attached_only: bool, mut visit: impl FnMut(&mut World, Entity)) {
        while let Some(entity) = self.stack.pop() {
            visit(self.world, entity);
            if let Some(children) = self.world.get::<super::Children>(entity) {
                self.stack
                    .extend(children.0.iter().copied().filter(|&child| {
                        !attached_only
                            || self
                                .world
                                .get::<super::Parent>(child)
                                .is_some_and(|p| p.0 == entity)
                    }));
            }
        }
    }
}

impl Drop for DirtyTraversal<'_> {
    fn drop(&mut self) {
        self.stack.clear();
        self.world
            .resource_mut::<DirtyTraversalStack>()
            .expect("dirty traversal storage is missing")
            .0 = Some(core::mem::take(&mut self.stack));
    }
}

pub(crate) const EXACT_DIRTY_REGION_CAPACITY: usize = 8;

pub(crate) struct ExactDirtyRegions {
    regions: RegionSet<EXACT_DIRTY_REGION_CAPACITY>,
    prepared: bool,
    revision: u64,
}

impl Default for ExactDirtyRegions {
    fn default() -> Self {
        Self {
            regions: RegionSet::new(),
            prepared: false,
            revision: 0,
        }
    }
}

impl ExactDirtyRegions {
    fn mark(&mut self, rect: Rect) {
        self.revision = self.revision.wrapping_add(1);
        self.prepared = false;
        self.regions.insert(rect);
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.regions.as_slice().is_empty()
    }

    pub(crate) fn prepare_into(&mut self, target: &mut Vec<Rect>) {
        target.extend_from_slice(self.regions.as_slice());
        self.prepared = true;
    }

    pub(crate) fn acknowledge(&mut self) {
        if self.prepared {
            self.regions.clear();
            self.prepared = false;
        }
    }
}

impl World {
    pub(crate) fn invalidate_painted_coverage(&mut self, entity: Entity) {
        if let Some(painted) = self.get::<PaintedCoverage>(entity).copied() {
            for rect in painted.0.regions() {
                self.invalidate_rect(rect);
            }
        }
    }

    pub(crate) fn invalidate_subtree_paint(&mut self, root: Entity) {
        DirtyTraversal::new(self, root).visit(false, Self::invalidate_painted_coverage);
    }

    pub(crate) fn invalidate_subtree_visual(&mut self, root: Entity) {
        DirtyTraversal::new(self, root).visit(false, Self::invalidate_visual);
    }

    pub(crate) fn clear_subtree_paint(&mut self, root: Entity) {
        DirtyTraversal::new(self, root).visit(false, |world, entity| {
            if let Some(painted) = world.get_mut::<PaintedCoverage>(entity) {
                painted.0 = PaintCoverage::EMPTY;
            }
        });
    }

    pub(crate) fn reserve_dirty_traversal_stack(&mut self) {
        let required = self.live_entity_count();
        if self.resource::<DirtyTraversalStack>().is_none() {
            self.insert_resource(DirtyTraversalStack(Some(Vec::new())));
        }
        let stack = self
            .resource_mut::<DirtyTraversalStack>()
            .and_then(|storage| storage.0.as_mut())
            .expect("dirty traversal cannot be nested");
        if stack.capacity() < required {
            stack.reserve_exact(required.saturating_sub(stack.len()));
        }
    }

    pub(crate) fn prepare_cached_branch_dirty(&mut self, parent: Entity, branches: &[Vec<Entity>]) {
        if self.resource::<ExactDirtyRegions>().is_none() {
            self.insert_resource(ExactDirtyRegions::default());
        }
        self.invalidate(parent);
        let mut missing_computed = 0usize;
        let mut missing_prev = 0usize;
        let mut max_entity_id = 0u32;
        for roots in branches {
            for &root in roots {
                let (branch_computed, branch_prev, branch_max_entity_id) =
                    DirtyTraversal::new(self, root).prepare();
                missing_computed = missing_computed.saturating_add(branch_computed);
                missing_prev = missing_prev.saturating_add(branch_prev);
                max_entity_id = max_entity_id.max(branch_max_entity_id);
            }
        }
        if missing_computed > 0 {
            self.reserve_component_storage::<super::ComputedRect>(max_entity_id, missing_computed);
        }
        if missing_prev > 0 {
            self.reserve_component_storage::<PaintedCoverage>(max_entity_id, missing_prev);
        }
    }

    /// Invalidates an entity's layout and visual output.
    pub fn invalidate(&mut self, entity: Entity) {
        self.insert(entity, Dirty);
    }

    /// Invalidates an entity's visual output while preserving its layout.
    pub fn invalidate_visual(&mut self, entity: Entity) {
        let pending = self
            .get::<VisualDirty>(entity)
            .copied()
            .unwrap_or(VisualDirty::New);
        self.insert(entity, pending.with_content());
    }

    pub(crate) fn invalidate_transform(&mut self, entity: Entity) {
        let pending = self
            .get::<VisualDirty>(entity)
            .copied()
            .unwrap_or(VisualDirty::Transform);
        self.insert(entity, pending.with_transform());
    }

    /// Invalidates a logical rectangle without invalidating layout.
    ///
    /// Use this when retained geometry changes inside known bounds and the
    /// current layout snapshot remains valid.
    pub fn invalidate_rect(&mut self, rect: Rect) {
        if let Some(regions) = self.resource_mut::<ExactDirtyRegions>() {
            regions.mark(rect);
            return;
        }
        let mut regions = ExactDirtyRegions::default();
        regions.mark(rect);
        self.insert_resource(regions);
    }

    /// Mark a widget-local logical rectangle as damaged by mapping it through
    /// the entity's scroll-adjusted layout rect, 2D/3D transforms, and ancestor
    /// clips into `ExactDirtyRegions` (zero heap allocations).
    /// Also invalidates any `OffscreenRender` / `MirrorOf` texture cache along
    /// the entity's ancestor chain.
    pub fn invalidate_local_rect(&mut self, entity: Entity, rect: Rect) {
        if rect.w <= Fixed::ZERO
            || rect.h <= Fixed::ZERO
            || !self.is_alive(entity)
            || crate::ui::branch::is_hidden_in_tree(self, entity)
        {
            return;
        }
        let Some((layout_rect, affine, projective)) =
            super::geometry::widget_render_geometry(self, entity)
        else {
            return;
        };
        let shifted = Rect {
            x: layout_rect.x + rect.x,
            y: layout_rect.y + rect.y,
            w: rect.w,
            h: rect.h,
        };
        let mut bounds = super::geometry::transformed_clip_bounds(shifted, affine, projective);
        let limit = self.live_entity_count();
        let mut current = Some(entity);
        for _ in 0..=limit {
            let Some(node) = current else {
                break;
            };
            if super::offscreen::config(self, node).is_some() {
                if let Some(generation) = self.get_mut::<super::OffscreenGeneration>(node) {
                    generation.0 = generation.0.wrapping_add(1);
                } else {
                    self.insert(node, super::OffscreenGeneration(1));
                }
                if let Some(outputs) = self.resource::<super::Outputs<super::WidgetTexture>>() {
                    outputs.invalidate(node);
                }
            }
            if let Some(clip) = super::widgets::follow_bounds::clip(self, node) {
                bounds = bounds.and_then(|rect| rect.intersect(&clip));
            }
            let style = self.get::<super::Style>(node);
            if node != entity
                && (self.has::<crate::input::event::scroll::ScrollOffset>(node)
                    || style.is_some_and(|style| style.clip_children))
            {
                let clip = super::geometry::widget_render_geometry(self, node).and_then(
                    |(anc_rect, anc_affine, anc_projective)| {
                        let viewport_rect = super::widgets::scrollbar::scroll_viewport_rect(
                            self, node, anc_rect, style,
                        );
                        super::geometry::transformed_clip_bounds(
                            viewport_rect,
                            anc_affine,
                            anc_projective,
                        )
                    },
                );
                bounds = bounds.and_then(|rect| clip.and_then(|clip| rect.intersect(&clip)));
            }
            current = self.get::<super::Parent>(node).map(|parent| parent.0);
        }
        if let Some(bounds) = bounds
            && bounds.w > Fixed::ZERO
            && bounds.h > Fixed::ZERO
        {
            self.invalidate_rect(bounds);
        }
    }

    pub(crate) fn visit_attached_subtree(
        &mut self,
        root: Entity,
        visit: impl FnMut(&mut World, Entity),
    ) {
        DirtyTraversal::new(self, root).visit(true, visit);
    }

    pub fn mark_subtree_dirty(&mut self, root: Entity) {
        DirtyTraversal::new(self, root).walk(true);
    }

    /// Sweep layout and visual dirty markers from a subtree before hiding it.
    pub fn clear_subtree_dirty(&mut self, root: Entity) {
        DirtyTraversal::new(self, root).walk(false);
    }
}

#[mirui::native(name = "dirty")]
impl crate::ecs::commands::DeferredCommands<'_> {
    /// Queue a logical dirty rectangle without invalidating layout.
    pub fn invalidate_rect(&mut self, rect: Rect) {
        self.apply_resource(rect, |world, rect| {
            world.invalidate_rect(rect);
        });
    }

    /// Queue a widget-local logical dirty rectangle without invalidating layout.
    pub fn invalidate_local_rect(&mut self, entity: Entity, rect: Rect) {
        self.apply(entity, rect, |world, entity, rect| {
            world.invalidate_local_rect(entity, rect);
            Ok(())
        });
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve deferred logical dirty rectangles.
    pub const fn invalidate_rect(self, count: usize) -> Self {
        self.resource_value::<Rect>(count)
    }

    /// Reserve deferred widget-local dirty rectangles.
    pub const fn invalidate_local_rect(self, count: usize) -> Self {
        self.entity_value::<Rect>(count)
    }
}

pub(crate) fn has_visible_dirty<T: 'static>(world: &World, root: Entity) -> bool {
    let Some(storage) = world.storage::<T>().filter(|storage| !storage.is_empty()) else {
        return false;
    };
    let vis = crate::ui::branch::VisibilityLookup::new(world);
    let parents = world.storage::<crate::ui::Parent>();
    storage.entities().iter().copied().any(|entity| {
        #[cfg(feature = "perf")]
        crate::core::perf::probe_visible_dirty_candidate();
        is_visible_descendant(&vis, parents, root, entity)
    })
}

fn is_visible_descendant(
    vis: &crate::ui::branch::VisibilityLookup<'_>,
    parents: Option<&SparseSet<crate::ui::Parent>>,
    root: Entity,
    mut entity: Entity,
) -> bool {
    loop {
        #[cfg(feature = "perf")]
        crate::core::perf::probe_visible_dirty_ancestor_step();
        if vis.is_effectively_hidden(entity) {
            return false;
        }
        if entity == root {
            return true;
        }
        let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
            // Parent links are optional for manually built worlds. Preserve
            // their existing conservative dirty behavior.
            return true;
        };
        entity = parent.0;
    }
}

/// Stores the visible paint bounds within the committed clip after a successful render.
#[derive(Clone, Copy)]
pub(crate) struct PaintedCoverage(pub PaintCoverage);

/// Optional per-entity expansion of the dirty-region rect that the
/// walker writes when `Dirty` triggers. Effects whose paint area
/// extends past the entity's logical layout rect attach this so the
/// walker re-paints the full visual bounds when the source moves.
/// Each field is in *logical* pixels and adds to the corresponding
/// side. A `Default` value (all zeros) is a no-op.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaintInflate {
    pub left: Fixed,
    pub top: Fixed,
    pub right: Fixed,
    pub bottom: Fixed,
}

impl PaintInflate {
    pub const fn uniform(px: Fixed) -> Self {
        Self {
            left: px,
            top: px,
            right: px,
            bottom: px,
        }
    }
}

/// One framebuffer self-blit op. `area` is the container's logical
/// rect, `(dx, dy)` is the shift in logical pixels. The walker emits
/// these in DFS post-order: a nested inner shift runs in the child's
/// local frame, then the outer shift carries the moved pixels along.
#[derive(Clone, Debug)]
pub struct RegionShift {
    pub area: Rect,
    pub dx: Fixed,
    pub dy: Fixed,
}

/// Plan returned by the dirty walker: `rects` to redraw + `shifts`
/// to memmove in place inside the framebuffer.
#[derive(Debug, Default)]
pub struct DirtyRegions {
    pub rects: Vec<Rect>,
    pub shifts: Vec<RegionShift>,
    pub(crate) shifts_from_prev: bool,
    scratch: Vec<Rect>,
}

pub(crate) struct PhysicalDamage {
    rects: [crate::types::PhysicalRect; super::render_system::DIRTY_PLAN_RECT_CAPACITY],
    len: usize,
}

impl PhysicalDamage {
    pub(crate) fn as_slice(&self) -> &[crate::types::PhysicalRect] {
        &self.rects[..self.len]
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/dirty/physical_damage_tests.rs"]
mod physical_damage_tests;

impl Clone for DirtyRegions {
    fn clone(&self) -> Self {
        Self {
            rects: self.rects.clone(),
            shifts: self.shifts.clone(),
            shifts_from_prev: self.shifts_from_prev,
            scratch: Vec::new(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.rects.clear();
        self.rects.extend_from_slice(&source.rects);
        self.shifts.clear();
        self.shifts.extend_from_slice(&source.shifts);
        self.shifts_from_prev = source.shifts_from_prev;
    }
}

impl DirtyRegions {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_rect_capacity(capacity: usize) -> Self {
        Self {
            rects: Vec::with_capacity(capacity),
            shifts: Vec::new(),
            shifts_from_prev: false,
            scratch: Vec::with_capacity(capacity),
        }
    }

    pub(crate) fn with_rects_only(capacity: usize) -> Self {
        Self {
            rects: Vec::with_capacity(capacity),
            shifts: Vec::new(),
            shifts_from_prev: false,
            scratch: Vec::new(),
        }
    }

    pub fn mark(&mut self, rect: Rect) {
        self.rects.push(rect);
    }

    pub fn clear(&mut self) {
        self.rects.clear();
        self.shifts.clear();
        self.shifts_from_prev = false;
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.shifts.is_empty()
    }

    pub(crate) fn coalesce_overlaps(&mut self) {
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.rects);
        regions::normalize(&mut self.scratch, &mut self.rects);
    }

    #[inline(never)]
    pub(crate) fn physical_redraw(
        &mut self,
        viewport: crate::types::Viewport,
        full: bool,
        strategy: crate::surface::RedrawStrategy,
    ) -> PhysicalDamage {
        use crate::types::PhysicalRect;
        let mut result = PhysicalDamage {
            rects: [PhysicalRect::EMPTY; super::render_system::DIRTY_PLAN_RECT_CAPACITY],
            len: 0,
        };
        if full {
            let (width, height) = viewport.physical_size();
            if width != 0 && height != 0 {
                result.rects[0] = PhysicalRect::from_size(width, height);
                result.len = 1;
            }
            return result;
        }
        if self.rects.is_empty() {
            return result;
        }
        if self.rects.len() == 1 {
            if let Some(area) = viewport.physical_rect(self.rects[0]) {
                result.rects[0] = area;
                result.len = 1;
            }
            return result;
        }
        if strategy == crate::surface::RedrawStrategy::BoundingBox {
            if let Some(union) = self
                .rects
                .iter()
                .filter_map(|rect| viewport.physical_rect(*rect))
                .reduce(PhysicalRect::union)
            {
                result.rects[0] = union;
                result.len = 1;
            }
            return result;
        }
        self.scratch.clear();
        for rect in &self.rects {
            if let Some(area) = viewport.physical_rect(*rect) {
                self.scratch
                    .push(Rect::new(area.x(), area.y(), area.width(), area.height()));
            }
        }
        let mut normalized = [Rect::ZERO; super::render_system::DIRTY_PLAN_RECT_CAPACITY];
        result.len = regions::normalize_into(&mut self.scratch, &mut normalized);
        for (dst, rect) in result.rects.iter_mut().zip(&normalized[..result.len]) {
            *dst = PhysicalRect::new(
                rect.x.to_int() as u16,
                rect.y.to_int() as u16,
                rect.w.to_int() as u16,
                rect.h.to_int() as u16,
            )
            .expect("normalized target-clipped rectangle");
        }
        result.coalesce_redraw();
        result
    }

    /// Fold every shift's area into a redraw rect; the resulting plan
    /// has no shifts. Use when the active renderer can't self-blit.
    pub fn flatten_shifts(mut self) -> Self {
        for sop in self.shifts.drain(..) {
            self.rects.push(sop.area);
        }
        self.shifts_from_prev = false;
        self
    }

    /// Iterate nonempty redraw and scroll-transfer areas in logical pixels without allocating or consuming the plan. Areas may overlap.
    pub fn affected_regions(&self) -> impl Iterator<Item = Rect> + '_ {
        self.rects
            .iter()
            .copied()
            .chain(self.shifts.iter().map(|shift| shift.area))
            .filter(|rect| rect.w > Fixed::ZERO && rect.h > Fixed::ZERO)
    }

    /// Bounding rect over redraw and scroll-transfer areas, or `None` when no nonempty area remains.
    pub fn bounding_rect(&self) -> Option<Rect> {
        self.affected_regions()
            .reduce(|left, right| left.union(&right))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/dirty/tests.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/ui/dirty.rs"]
mod kani_proofs;
