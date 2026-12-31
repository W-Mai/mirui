use super::{App, RenderViewport, hidden_root_clear_color, multi_layer_clear_color, plugins};
use crate::ecs::{FrameOperation, FramePhase, TimingOutcome, World};
use crate::render::factory::{
    ActiveFlush, FramePaintContext, PresentError, PresentPhase, RendererFactory,
};
use crate::render::renderer::{RenderError, RenderFeature, Renderer};
use crate::surface::{BackbufferPersistence, Surface};
use crate::types::{Fixed, PhysicalRect, Rect};
use crate::ui::dirty::{DirtyRegions, RegionSet, RegionShift};
use crate::ui::render_system::{self, DIRTY_PLAN_RECT_CAPACITY};
use crate::ui::view::ViewRegistry;

const DOUBLE_BUF_SHIFT_CAP: usize = 4;

/// Inline history of the previous frame's scroll transfers for age-2
/// double-buffered composition (zero heap allocations).
#[derive(Clone)]
pub(super) struct DoubleBufShifts {
    items: [RegionShift; DOUBLE_BUF_SHIFT_CAP],
    len: u8,
}

impl DoubleBufShifts {
    pub(super) const fn new() -> Self {
        const EMPTY: RegionShift = RegionShift {
            area: Rect::ZERO,
            dx: Fixed::ZERO,
            dy: Fixed::ZERO,
        };
        Self {
            items: [EMPTY, EMPTY, EMPTY, EMPTY],
            len: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.len = 0;
    }

    fn as_slice(&self) -> &[RegionShift] {
        &self.items[..usize::from(self.len)]
    }

    fn push(&mut self, shift: RegionShift) -> bool {
        let idx = usize::from(self.len);
        if idx >= DOUBLE_BUF_SHIFT_CAP {
            return false;
        }
        self.items[idx] = shift;
        self.len += 1;
        true
    }
}

fn shifts_are_disjoint(shifts: &[RegionShift]) -> bool {
    for i in 0..shifts.len() {
        for j in (i + 1)..shifts.len() {
            if shifts[i].area.intersect(&shifts[j].area).is_some() {
                return false;
            }
        }
    }
    true
}

fn can_compose_shifts(prev_shifts: &[RegionShift], cur_shifts: &[RegionShift]) -> bool {
    !(prev_shifts.is_empty() && cur_shifts.is_empty())
        && prev_shifts.len() <= DOUBLE_BUF_SHIFT_CAP
        && cur_shifts.len() <= DOUBLE_BUF_SHIFT_CAP
        && shifts_are_disjoint(prev_shifts)
        && shifts_are_disjoint(cur_shifts)
}

fn apply_double_buffered_shifts(
    plan: &mut DirtyRegions,
    shifts: &DoubleBufShifts,
    rects: &RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
    shifts_from_prev: bool,
) {
    plan.rects.clear();
    plan.rects.extend_from_slice(rects.as_slice());
    plan.shifts.clear();
    plan.shifts.extend_from_slice(shifts.as_slice());
    plan.shifts_from_prev = shifts_from_prev;
    plan.coalesce_overlaps();
}

/// Try to compose `(prev_shifts, prev_dirty)` from Frame `N-1` with Frame `N`'s
/// `(cur_shifts, cur_rects)` into a direct age-2 shift+dirty plan for Frame `N-2`'s
/// backbuffer. Returns `None` if shifts overlap or exceed area bounds, letting the
/// caller fall back cleanly to rect-only flattening.
fn try_compose_age2_shifts(
    prev_shifts: &[RegionShift],
    prev_dirty: &RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
    cur_shifts: &[RegionShift],
    cur_rects: &[Rect],
) -> Option<(DoubleBufShifts, RegionSet<DIRTY_PLAN_RECT_CAPACITY>)> {
    if !can_compose_shifts(prev_shifts, cur_shifts) {
        return None;
    }
    let mut composed = DoubleBufShifts::new();
    let mut cur_matched = [false; DOUBLE_BUF_SHIFT_CAP];
    for p in prev_shifts {
        let mut matched = false;
        for (ci, c) in cur_shifts.iter().enumerate() {
            if p.area == c.area {
                let dx = p.dx + c.dx;
                let dy = p.dy + c.dy;
                if dx.abs() >= p.area.w
                    || dy.abs() >= p.area.h
                    || (dx == Fixed::ZERO && dy == Fixed::ZERO)
                {
                    return None;
                }
                if !composed.push(RegionShift {
                    area: p.area,
                    dx,
                    dy,
                }) {
                    return None;
                }
                cur_matched[ci] = true;
                matched = true;
                break;
            } else if p.area.intersect(&c.area).is_some() {
                return None;
            }
        }
        if !matched && !composed.push(p.clone()) {
            return None;
        }
    }
    for (ci, c) in cur_shifts.iter().enumerate() {
        if !cur_matched[ci] && !composed.push(c.clone()) {
            return None;
        }
    }

    let mut rects = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
    for &rect in cur_rects {
        rects.insert(rect);
    }
    for &rect in prev_dirty.as_slice() {
        for mapped in render_system::map_painted_damage(rect, cur_shifts).as_slice() {
            rects.insert(*mapped);
        }
    }
    for sop in composed.as_slice() {
        render_system::push_scroll_strips_into_set(sop, &mut rects);
    }
    Some((composed, rects))
}

fn subtract_shifts_into(
    rect: Rect,
    shifts: &[RegionShift],
    out: &mut RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
) {
    use crate::ui::dirty::PaintCoverage;
    let mut current = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
    let mut next = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
    current.insert(rect);
    for sop in shifts {
        next.clear();
        for &fragment in current.as_slice() {
            let Some(inside) = fragment.intersect(&sop.area) else {
                next.insert(fragment);
                continue;
            };
            for outside in PaintCoverage::frame(fragment, inside).regions() {
                next.insert(outside);
            }
        }
        core::mem::swap(&mut current, &mut next);
        if current.as_slice().is_empty() {
            return;
        }
    }
    for &fragment in current.as_slice() {
        out.insert(fragment);
    }
}

/// Plan direct age-1 scroll transfers from the immediately preceding presented
/// framebuffer (`N - 1`) into the current double-buffered backbuffer (`N`).
///
/// Inside every active shift area, pixels come directly from Frame `N - 1`
/// (with newly exposed strips repainted cleanly), so prior-frame damage inside
/// those areas is overwritten and only prior-frame damage outside them must be
/// carried into `rects`.
fn try_plan_prev_frame_shifts(
    prev_shifts: &[RegionShift],
    prev_dirty: &RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
    cur_shifts: &[RegionShift],
    cur_rects: &[Rect],
) -> Option<(DoubleBufShifts, RegionSet<DIRTY_PLAN_RECT_CAPACITY>)> {
    if !can_compose_shifts(prev_shifts, cur_shifts) {
        return None;
    }
    let mut active = DoubleBufShifts::new();
    for c in cur_shifts {
        if !active.push(c.clone()) {
            return None;
        }
    }
    for p in prev_shifts {
        let disjoint = cur_shifts
            .iter()
            .all(|c| p.area.intersect(&c.area).is_none());
        if disjoint {
            let _ = active.push(RegionShift {
                area: p.area,
                dx: Fixed::ZERO,
                dy: Fixed::ZERO,
            });
        }
    }
    let mut rects = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
    for &rect in cur_rects {
        rects.insert(rect);
    }
    for sop in active.as_slice() {
        if sop.dx != Fixed::ZERO || sop.dy != Fixed::ZERO {
            render_system::push_scroll_strips_into_set(sop, &mut rects);
        }
    }
    for &rect in prev_dirty.as_slice() {
        subtract_shifts_into(rect, active.as_slice(), &mut rects);
    }
    for p in prev_shifts {
        subtract_shifts_into(p.area, active.as_slice(), &mut rects);
    }
    Some((active, rects))
}

/// RAII guard pairing [`crate::ui::PaintPhaseHosts::before_paint`] with
/// [`crate::ui::PaintPhaseHosts::after_paint`], ensuring `after_paint` runs
/// even on early errors or unwinds.
struct AfterPaintGuard<'a> {
    world: &'a mut World,
}

impl<'a> AfterPaintGuard<'a> {
    fn enter(world: &'a mut World) -> Self {
        crate::ui::PaintPhaseHosts::before_paint(world);
        Self { world }
    }

    #[inline]
    fn world(&self) -> &World {
        self.world
    }
}

impl Drop for AfterPaintGuard<'_> {
    fn drop(&mut self) {
        crate::ui::PaintPhaseHosts::after_paint(self.world);
    }
}

/// Stack-isolated double-buffered (buffer age 2) damage collector and merger.
///
/// Kept `#[inline(never)]` so its temporary `RegionSet` frames pop before
/// entering `present_frame`, keeping the peak render stack flat and allocating
/// zero heap bytes. When `supports_scroll_blit` is true and no `BackgroundBlur`
/// requires cross-boundary sampling, composes Frame `N-1` and Frame `N` scroll
/// shifts directly into an age-2 shift + minimal dirty rects instead of
/// flattening scroll regions into full-viewport repaints.
#[inline(never)]
fn merge_double_buffered_plan(
    world: &World,
    prev_frame_dirty: &RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
    prev_frame_shifts: &DoubleBufShifts,
    plan: &mut DirtyRegions,
    apply_merge: bool,
    supports_scroll_blit: bool,
    supports_prev_frame_scroll_blit: bool,
) -> (RegionSet<DIRTY_PLAN_RECT_CAPACITY>, DoubleBufShifts) {
    let has_blur =
        world.has_any_by_id(core::any::TypeId::of::<crate::ui::widgets::BackgroundBlur>());
    let retain_cur_shifts = supports_scroll_blit
        && !has_blur
        && !plan.shifts.is_empty()
        && plan.shifts.len() <= DOUBLE_BUF_SHIFT_CAP
        && shifts_are_disjoint(&plan.shifts);

    let mut next_prev_dirty = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
    let mut next_prev_shifts = DoubleBufShifts::new();
    for &rect in &plan.rects {
        next_prev_dirty.insert(rect);
    }
    if retain_cur_shifts {
        for sop in &plan.shifts {
            let _ = next_prev_shifts.push(sop.clone());
        }
    } else {
        let had_shifts = !plan.shifts.is_empty();
        for sop in &plan.shifts {
            next_prev_dirty.insert(sop.area);
        }
        if had_shifts {
            render_system::expand_background_blur_damage_in_set(world, &mut next_prev_dirty);
        }
    }

    if apply_merge {
        if supports_scroll_blit
            && !has_blur
            && (retain_cur_shifts || plan.shifts.is_empty())
            && (!prev_frame_shifts.as_slice().is_empty() || !plan.shifts.is_empty())
        {
            if supports_prev_frame_scroll_blit
                && let Some((prev_shifts, prev_rects)) = try_plan_prev_frame_shifts(
                    prev_frame_shifts.as_slice(),
                    prev_frame_dirty,
                    &plan.shifts,
                    &plan.rects,
                )
            {
                apply_double_buffered_shifts(plan, &prev_shifts, &prev_rects, true);
                return (next_prev_dirty, next_prev_shifts);
            }
            if let Some((composed_shifts, composed_rects)) = try_compose_age2_shifts(
                prev_frame_shifts.as_slice(),
                prev_frame_dirty,
                &plan.shifts,
                &plan.rects,
            ) {
                apply_double_buffered_shifts(plan, &composed_shifts, &composed_rects, false);
                return (next_prev_dirty, next_prev_shifts);
            }
        }

        let mut merged = RegionSet::<DIRTY_PLAN_RECT_CAPACITY>::new();
        for &rect in &plan.rects {
            merged.insert(rect);
        }
        for sop in &plan.shifts {
            merged.insert(sop.area);
        }
        for &rect in prev_frame_dirty.as_slice() {
            merged.insert(rect);
        }
        for sop in prev_frame_shifts.as_slice() {
            merged.insert(sop.area);
        }
        render_system::expand_background_blur_damage_in_set(world, &mut merged);
        plan.rects.clear();
        plan.rects.extend_from_slice(merged.as_slice());
        plan.shifts.clear();
        plan.shifts_from_prev = false;
        plan.coalesce_overlaps();
    }
    (next_prev_dirty, next_prev_shifts)
}

/// Update `prev_frame_dirty` and `prev_frame_shifts` in place for a double-buffered
/// present so no `RegionSet` copy remains live on `render_dirty_inner`'s stack across
/// `present_frame`. Callers set `needs_full_redraw = true` beforehand so a
/// failed present triggers a full redraw without reading `prev_frame_dirty`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn update_double_buffered_plan(
    world: &World,
    prev_frame_dirty: &mut RegionSet<DIRTY_PLAN_RECT_CAPACITY>,
    prev_frame_shifts: &mut DoubleBufShifts,
    plan: &mut DirtyRegions,
    apply_merge: bool,
    supports_scroll_blit: bool,
    supports_prev_frame_scroll_blit: bool,
) {
    let (next_dirty, next_shifts) = merge_double_buffered_plan(
        world,
        prev_frame_dirty,
        prev_frame_shifts,
        plan,
        apply_merge,
        supports_scroll_blit,
        supports_prev_frame_scroll_blit,
    );
    *prev_frame_dirty = next_dirty;
    *prev_frame_shifts = next_shifts;
}

#[inline(never)]
fn record_last_dirty_regions(world: &mut World, plan: &DirtyRegions) {
    if let Some(last) = world.resource_mut::<crate::ui::render_system::LastDirtyRegions>() {
        last.0.clone_from(plan);
    } else {
        world.insert_resource(crate::ui::render_system::LastDirtyRegions(plan.clone()));
    }
}

#[cold]
#[inline(never)]
fn flatten_unsupported_shifts(plan: &mut DirtyRegions) {
    let flattened = core::mem::take(plan).flatten_shifts();
    *plan = flattened;
    plan.coalesce_overlaps();
}

struct FullFramePrep {
    root: crate::ecs::Entity,
    transform: crate::types::Viewport,
    root_hidden: bool,
    layout_start: Option<u64>,
    layout_end: Option<u64>,
}

struct DirtyFramePrep {
    root: crate::ecs::Entity,
    transform: crate::types::Viewport,
    root_hidden: bool,
    persistence: BackbufferPersistence,
    global_full: bool,
    full_redraw: bool,
    layout_start: Option<u64>,
    layout_end: Option<u64>,
}

impl<B: Surface, F: RendererFactory<B>> App<B, F> {
    pub(super) fn prepare_dirty_storage(&mut self) {
        let slots = self.world.allocated_entity_slots();
        let live_entities = self.world.live_entity_count();
        if slots <= self.dirty_reserved_slots && live_entities <= self.dirty_reserved_live_entities
        {
            return;
        }
        let Some(max_entity_id) = slots.checked_sub(1) else {
            return;
        };
        let current = self
            .world
            .storage::<crate::ui::dirty::Dirty>()
            .map_or(0, |storage| storage.len());
        self.world
            .reserve_component_storage::<crate::ui::dirty::Dirty>(
                max_entity_id,
                live_entities.saturating_sub(current),
            );
        let visual = self
            .world
            .storage::<crate::ui::dirty::VisualDirty>()
            .map_or(0, |storage| storage.len());
        self.world
            .reserve_component_storage::<crate::ui::dirty::VisualDirty>(
                max_entity_id,
                live_entities.saturating_sub(visual),
            );
        self.dirty_reserved_slots = slots;
        self.dirty_reserved_live_entities = live_entities;
        self.world.reserve_dirty_traversal_stack();
    }

    pub(super) fn sync_surface_geometry(&mut self, viewport: crate::types::Viewport) -> bool {
        let old_viewport = self
            .world
            .resource::<RenderViewport>()
            .expect("App always owns a RenderViewport")
            .0;
        let viewport_changed = old_viewport != viewport;
        if viewport_changed {
            self.world
                .resource_mut::<RenderViewport>()
                .expect("App always owns a RenderViewport")
                .0 = viewport;
        }
        let safe_area = self.backend.safe_area_insets();
        let safe_area_signal = self
            .world
            .resource::<crate::surface::SafeAreaSignal>()
            .expect("App always owns SafeAreaSignal");
        let old_safe_area = safe_area_signal.get_untracked();
        let safe_area_changed = safe_area_signal.publish(safe_area);
        let screen_radius = self.backend.screen_radius().max(crate::types::Fixed::ZERO);
        let screen_radius_signal = self
            .world
            .resource::<crate::surface::ScreenRadiusSignal>()
            .expect("App always owns ScreenRadiusSignal");
        let old_screen_radius = screen_radius_signal.get_untracked();
        let screen_radius_changed = screen_radius_signal.publish(screen_radius);
        let screen_insets = self.backend.screen_insets().clamp_non_negative();
        let screen_insets_changed = self
            .world
            .resource::<crate::surface::ScreenInsetsSignal>()
            .is_some_and(|signal| signal.publish(screen_insets));
        let chrome_insets = self.backend.window_chrome_insets();
        let chrome_insets_changed = self
            .world
            .resource::<crate::surface::WindowChromeInsetsSignal>()
            .is_some_and(|signal| signal.publish(chrome_insets));
        let rotation = self.backend.display_rotation();
        let rotation_signal = self
            .world
            .resource::<crate::surface::DisplayRotationSignal>()
            .expect("App always owns DisplayRotationSignal");
        let old_rotation = rotation_signal.get_untracked();
        let rotation_changed = rotation_signal.publish(rotation);
        if let Some(info) = self.world.resource_mut::<crate::surface::DisplayInfo>() {
            *info = self.backend.display_info();
        }
        if viewport_changed
            || safe_area_changed
            || screen_radius_changed
            || screen_insets_changed
            || chrome_insets_changed
            || rotation_changed
        {
            self.on_surface_geometry_changed(
                old_viewport,
                viewport,
                viewport_changed,
                old_safe_area,
                safe_area,
                safe_area_changed,
                old_screen_radius,
                screen_radius,
                screen_radius_changed,
                old_rotation,
                rotation,
                rotation_changed,
            );
            return true;
        }
        false
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn on_surface_geometry_changed(
        &mut self,
        old_viewport: crate::types::Viewport,
        viewport: crate::types::Viewport,
        viewport_changed: bool,
        old_safe_area: crate::surface::SafeAreaInsets,
        safe_area: crate::surface::SafeAreaInsets,
        safe_area_changed: bool,
        old_screen_radius: crate::types::Fixed,
        screen_radius: crate::types::Fixed,
        screen_radius_changed: bool,
        old_rotation: crate::surface::DisplayRotation,
        rotation: crate::surface::DisplayRotation,
        rotation_changed: bool,
    ) {
        // Geometry from the previous viewport is stale, but its layout
        // storage can be reused when the same root is recomputed.
        if let Some(snapshot) = self
            .world
            .resource_mut::<crate::ui::render_system::LayoutSnapshot>()
        {
            snapshot.invalidate();
        }
        self.prune_dead_layers();
        if let Some(root) = self.render_root() {
            self.world.mark_subtree_dirty(root);
        }
        if viewport_changed || rotation_changed {
            self.invalidate_all_buffers();
        }
        if viewport_changed {
            self.notify_app(crate::input::event::lifecycle::ViewportChanged {
                old: old_viewport,
                new: viewport,
            });
        }
        if safe_area_changed {
            self.notify_app(crate::input::event::lifecycle::SafeAreaChanged {
                old: old_safe_area,
                new: safe_area,
            });
        }
        if screen_radius_changed {
            self.notify_app(crate::input::event::lifecycle::ScreenRadiusChanged {
                old: old_screen_radius,
                new: screen_radius,
            });
        }
        if rotation_changed {
            self.notify_app(crate::input::event::lifecycle::DisplayRotationChanged {
                old: old_rotation,
                new: rotation,
            });
        }
    }

    pub(super) fn prepare_render(
        &mut self,
        viewport: crate::types::Viewport,
    ) -> crate::types::Viewport {
        self.prepare_render_with_flush(viewport, false)
    }

    pub(super) fn prepare_render_with_flush(
        &mut self,
        viewport: crate::types::Viewport,
        already_flushed: bool,
    ) -> crate::types::Viewport {
        let viewport = if self.apply_pending_display_rotation() {
            self.backend.viewport()
        } else {
            viewport
        };
        if let Some(fonts) = self.world.resource::<crate::render::font::FontManager>() {
            fonts.fallback_value().get().on_frame_start();
            fonts.visit_resident(crate::render::font::Font::on_frame_start);
        }
        self.prepare_dirty_storage();
        let mut surface_changed = self.sync_surface_geometry(viewport);
        let mut pre_render_ran = false;
        for plugin in &mut self.plugins {
            plugin.pre_render(&mut self.world);
            pre_render_ran = true;
        }
        let final_viewport = if self.apply_pending_display_rotation() {
            let vp = self.backend.viewport();
            surface_changed |= self.sync_surface_geometry(vp);
            vp
        } else {
            let vp = self.backend.viewport();
            if vp != viewport {
                surface_changed |= self.sync_surface_geometry(vp);
            }
            vp
        };
        self.prepare_pending_paint(already_flushed && !surface_changed && !pre_render_ran);
        final_viewport
    }

    fn prepare_pending_paint(&mut self, skip_redundant_flush: bool) {
        if !skip_redundant_flush {
            self.flush_event_notifications();
            self.prepare_dirty_storage();
        }
        ViewRegistry::reconcile_observations(&mut self.world);
        crate::ui::flush_bindings(&mut self.world);
        if let Some(wake) = self
            .world
            .resource::<alloc::rc::Rc<crate::core::reactive::PaintWake>>()
        {
            let parent = self
                .world
                .resource::<plugins::resources::ResourceHostWake>()
                .map_or(core::task::Waker::noop(), |host| &host.0);
            wake.register(parent);
        }
        crate::ui::offscreen::reconcile_texture_outputs(&self.world);
    }

    /// Render one full frame.
    pub fn render(&mut self) -> Result<(), RenderError> {
        self.with_timing(FrameOperation::Draw, |app| {
            let result = app.render_full_inner();
            app.record_render_result(&result);
            result
        })
    }

    /// Render and present one frame, returning its pixels before the renderer releases the target. The texture retains the backend's pixel format and stride. No root returns `Ok(None)`; backends without a full-frame target (such as band surfaces) or unsupported readback return `RenderError::Unsupported(RenderFeature::Readback)` without substituting another renderer.
    ///
    /// Runs the same preparation and hooks as [`Self::render`], without advancing systems or polling input. A readback failure still completes presentation and records the successfully drawn frame. Unlike [`Self::snapshot_widget`], this reads the frame target instead of requesting a component's offscreen output.
    pub fn snapshot(
        &mut self,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        self.with_timing(FrameOperation::Draw, |app| {
            let result = app.render_frame(|renderer, viewport| {
                let (width, height) = viewport.physical_size();
                let area = viewport.logical_cover(PhysicalRect::from_size(width, height));
                renderer.prepare_readback(&area)?;
                let texture = renderer
                    .sample_target_region(&area)?
                    .ok_or(RenderError::BackendFailure)?;
                if (texture.width, texture.height) != viewport.physical_size()
                    || !texture.valid_storage()
                {
                    return Err(RenderError::BackendFailure);
                }
                Ok(texture)
            });
            app.record_render_result(&result);
            result
        })
    }

    #[inline(never)]
    fn prepare_full_frame(&mut self) -> Result<Option<FullFramePrep>, RenderError> {
        self.prune_dead_layers();
        let Some(root) = self.render_root() else {
            return Ok(None);
        };
        self.prepare_text_layout()
            .map_err(|_| RenderError::TextPreparation)?;
        self.apply_pending_display_rotation();
        let initial_transform = self.backend.viewport();
        self.prepare_text_raster_scratch(&initial_transform);
        let transform = self.prepare_render(initial_transform);
        if transform != initial_transform {
            self.prepare_text_raster_scratch(&transform);
        }
        if self.text_content_failure(true).is_some() {
            self.world.mark_subtree_dirty(root);
            return Err(RenderError::TextContent);
        }
        let root_hidden = crate::ui::branch::is_effectively_hidden(&self.world, root);

        let layout_start = self.timing_clock_ns();
        self.text_layout_started = true;

        let layout_result = {
            crate::trace_span!("frame.layout");
            render_system::try_collect_dirty_regions_into(
                &mut self.world,
                root,
                &transform,
                &mut self.dirty_plan,
            )
            .map_err(|_| RenderError::TextLayout)
        };
        let layout_end = self.timing_clock_ns();
        self.record_phase(FramePhase::Layout, layout_start, layout_end);
        layout_result?;

        Ok(Some(FullFramePrep {
            root,
            transform,
            root_hidden,
            layout_start,
            layout_end,
        }))
    }

    #[cold]
    #[inline(never)]
    fn handle_full_present_error(
        &mut self,
        root: crate::ecs::Entity,
        layout_end: Option<u64>,
        err: PresentError,
    ) -> RenderError {
        let PresentError {
            phase,
            error,
            timings,
        } = err;
        match phase {
            PresentPhase::Render => {
                self.record_phase(
                    FramePhase::Render,
                    layout_end,
                    timings.render_end_ns.or_else(|| self.timing_clock_ns()),
                );
            }
            PresentPhase::Flush => {
                let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
                self.record_phase(FramePhase::Render, layout_end, render_end);
                self.record_phase(
                    FramePhase::Flush,
                    render_end,
                    timings.flush_end_ns.or_else(|| self.timing_clock_ns()),
                );
            }
        }
        self.world.mark_subtree_dirty(root);
        error
    }

    #[inline(never)]
    fn finish_full_frame(
        &mut self,
        prep: &FullFramePrep,
        timings: crate::render::factory::PresentTimings,
        requests: crate::core::reactive::PaintRequestScope,
    ) {
        let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
        self.record_phase(FramePhase::Render, prep.layout_end, render_end);
        let render_ns = prep
            .layout_start
            .zip(render_end)
            .and_then(|(a, b)| b.checked_sub(a));

        requests.commit();
        self.record_acceptance();
        render_system::acknowledge_rendered_outputs(&self.world);
        let flush_end = timings.flush_end_ns.or_else(|| self.timing_clock_ns());
        self.record_phase(FramePhase::Flush, render_end, flush_end);

        // Seed PaintedCoverage so the next render_dirty frame's dirty union
        // covers pixels this full render actually wrote — otherwise
        // any widget that shrinks or moves between the full render
        // and the first dirty render leaves residue.
        render_system::acknowledge_painted_frame(&mut self.world, prep.root, &prep.transform);
        crate::ui::flush_bindings(&mut self.world);
        self.record_phase(FramePhase::SeedPrev, flush_end, self.timing_clock_ns());
        self.timing_outcome(TimingOutcome::Completed);
        self.dirty_plan.clear();
        self.needs_full_redraw = false;
        self.resource_wait_revision = None;
        self.painted_root_hidden = prep.root_hidden;
        self.prev_frame_full = true;
        self.prev_frame_dirty.clear();
        self.prev_frame_shifts.clear();

        {
            crate::trace_span!("frame.finalize");
            self.publish_cache_stats();
        }
        {
            crate::trace_span!("frame.post_render");
            for p in &mut self.plugins {
                p.post_render(&mut self.world, render_ns);
            }
        }
        self.sync_platform_input();
    }

    #[inline(never)]
    #[mirui::trace_fn("frame.full")]
    fn render_full_inner(&mut self) -> Result<(), RenderError> {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        let Some(prep) = self.prepare_full_frame()? else {
            return Ok(());
        };

        let requests = match render_system::prepare_paint_requests(&self.world) {
            Ok(requests) => requests,
            Err(error) => {
                self.record_phase(FramePhase::Render, prep.layout_end, self.timing_clock_ns());
                return Err(error);
            }
        };
        let clock_fn = self.timing_clock_fn();
        let active_flush = match ActiveFlush::begin(&mut self.backend) {
            Ok(active) => active,
            Err(error) => {
                self.timing.record_phase(
                    FramePhase::Render,
                    prep.layout_end,
                    clock_fn.map(|f| f()),
                );
                return Err(error);
            }
        };
        self.needs_full_redraw = true;
        self.dirty_plan.clear();
        let (lw, lh) = prep.transform.logical_size();
        self.dirty_plan.rects.push(Rect::new(0, 0, lw, lh));
        let (pw, ph) = prep.transform.physical_size();
        let area = PhysicalRect::from_size(pw, ph);
        let clear_color = if prep.root_hidden {
            hidden_root_clear_color(&self.world, prep.root)
        } else {
            multi_layer_clear_color(&self.world, &self.layers)
        };

        let present_result = {
            let after_paint = AfterPaintGuard::enter(&mut self.world);
            let mut paint_ctx = FramePaintContext::prepare(
                after_paint.world(),
                prep.root,
                prep.transform,
                &requests,
                prep.root_hidden,
                true,
                clear_color,
                &mut self.paint_scratch,
            );
            self.factory.present_frame(
                active_flush,
                &prep.transform,
                &self.dirty_plan,
                &[area],
                clock_fn,
                &mut paint_ctx,
            )
        };

        let timings = match present_result {
            Ok(timings) => timings,
            Err(err) => {
                return Err(self.handle_full_present_error(prep.root, prep.layout_end, err));
            }
        };

        self.finish_full_frame(&prep, timings, requests);
        Ok(())
    }

    #[mirui::trace_fn("frame.full")]
    pub(super) fn render_frame<R>(
        &mut self,
        finish: impl FnOnce(&mut dyn Renderer, &crate::types::Viewport) -> Result<R, RenderError>,
    ) -> Result<Option<R>, RenderError> {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        self.prune_dead_layers();
        let Some(root) = self.render_root() else {
            return Ok(None);
        };
        if !self.factory.supports_snapshot() {
            return Err(RenderError::Unsupported(RenderFeature::Readback));
        }
        self.prepare_text_layout()
            .map_err(|_| RenderError::TextPreparation)?;
        self.apply_pending_display_rotation();
        let initial_transform = self.backend.viewport();
        self.prepare_text_raster_scratch(&initial_transform);
        let transform = self.prepare_render(initial_transform);
        if transform != initial_transform {
            self.prepare_text_raster_scratch(&transform);
        }
        if self.text_content_failure(true).is_some() {
            self.world.mark_subtree_dirty(root);
            return Err(RenderError::TextContent);
        }
        let root_hidden = crate::ui::branch::is_effectively_hidden(&self.world, root);

        let layout_start = self.timing_clock_ns();
        self.text_layout_started = true;

        let layout_result = {
            crate::trace_span!("frame.layout");
            render_system::try_collect_dirty_regions_into(
                &mut self.world,
                root,
                &transform,
                &mut self.dirty_plan,
            )
            .map_err(|_| RenderError::TextLayout)
        };
        let layout_end = self.timing_clock_ns();
        self.record_phase(FramePhase::Layout, layout_start, layout_end);
        layout_result?;

        let requests = match render_system::prepare_paint_requests(&self.world) {
            Ok(requests) => requests,
            Err(error) => {
                self.record_phase(FramePhase::Render, layout_end, self.timing_clock_ns());
                return Err(error);
            }
        };
        let clock_fn = self.timing_clock_fn();
        let active_flush = match ActiveFlush::begin(&mut self.backend) {
            Ok(active) => active,
            Err(error) => {
                self.timing
                    .record_phase(FramePhase::Render, layout_end, clock_fn.map(|f| f()));
                return Err(error);
            }
        };
        self.needs_full_redraw = true;
        self.dirty_plan.clear();
        let (lw, lh) = transform.logical_size();
        self.dirty_plan.rects.push(Rect::new(0, 0, lw, lh));
        let (pw, ph) = transform.physical_size();
        let area = PhysicalRect::from_size(pw, ph);
        let clear_color = if root_hidden {
            hidden_root_clear_color(&self.world, root)
        } else {
            multi_layer_clear_color(&self.world, &self.layers)
        };

        let snapshot_result = {
            let after_paint = AfterPaintGuard::enter(&mut self.world);
            let mut paint_ctx = FramePaintContext::prepare(
                after_paint.world(),
                root,
                transform,
                &requests,
                root_hidden,
                true,
                clear_color,
                &mut self.paint_scratch,
            );
            self.factory.snapshot_frame(
                active_flush,
                &transform,
                &self.dirty_plan,
                area,
                clock_fn,
                &mut paint_ctx,
                finish,
            )
        };

        let (timings, frame_output) = match snapshot_result {
            Ok(ok) => ok,
            Err(PresentError {
                phase,
                error,
                timings,
            }) => {
                match phase {
                    PresentPhase::Render => {
                        self.record_phase(
                            FramePhase::Render,
                            layout_end,
                            timings.render_end_ns.or_else(|| self.timing_clock_ns()),
                        );
                    }
                    PresentPhase::Flush => {
                        let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
                        self.record_phase(FramePhase::Render, layout_end, render_end);
                        self.record_phase(
                            FramePhase::Flush,
                            render_end,
                            timings.flush_end_ns.or_else(|| self.timing_clock_ns()),
                        );
                    }
                }
                self.world.mark_subtree_dirty(root);
                return Err(error);
            }
        };

        let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
        self.record_phase(FramePhase::Render, layout_end, render_end);
        let render_ns = layout_start
            .zip(render_end)
            .and_then(|(a, b)| b.checked_sub(a));

        requests.commit();
        self.record_acceptance();
        render_system::acknowledge_rendered_outputs(&self.world);
        let flush_end = timings.flush_end_ns.or_else(|| self.timing_clock_ns());
        self.record_phase(FramePhase::Flush, render_end, flush_end);

        render_system::acknowledge_painted_frame(&mut self.world, root, &transform);
        crate::ui::flush_bindings(&mut self.world);
        self.record_phase(FramePhase::SeedPrev, flush_end, self.timing_clock_ns());
        self.timing_outcome(TimingOutcome::Completed);
        self.dirty_plan.clear();
        self.needs_full_redraw = false;
        self.resource_wait_revision = None;
        self.painted_root_hidden = root_hidden;
        self.prev_frame_full = true;
        self.prev_frame_dirty.clear();
        self.prev_frame_shifts.clear();

        {
            crate::trace_span!("frame.finalize");
            self.publish_cache_stats();
        }
        {
            crate::trace_span!("frame.post_render");
            for p in &mut self.plugins {
                p.post_render(&mut self.world, render_ns);
            }
        }
        self.sync_platform_input();
        frame_output.map(Some)
    }

    pub(super) fn publish_cache_stats(&mut self) {
        let backend = &self.backend;
        let factory = &self.factory;
        let fill = |out: &mut alloc::vec::Vec<crate::core::cache::CacheStatsSnapshot>| {
            let mut push = |_: &'static str, c: &dyn crate::core::cache::CacheInspect| {
                out.push(crate::core::cache::CacheStatsSnapshot::capture(c));
            };
            backend.visit_caches(&mut push);
            factory.visit_caches(&mut push);
        };
        if let Some(registry) = self
            .world
            .resource_mut::<crate::core::cache::CacheRegistry>()
        {
            registry.refresh_with(fill);
        } else {
            let mut registry = crate::core::cache::CacheRegistry::default();
            registry.refresh_with(fill);
            self.world.insert_resource(registry);
        }
    }

    /// Get the bounding rectangle of pending damage in logical pixels without acknowledging drawing.
    ///
    /// Uses the same preparation and error handling as [`Self::dirty_regions`]. Returns `Ok(None)` when there is no root or no damage.
    pub fn dirty_region(&mut self) -> Result<Option<Rect>, RenderError> {
        Ok(self.dirty_regions()?.bounding_rect())
    }

    /// Borrow pending redraw rectangles and scroll transfers in logical pixels.
    ///
    /// Prepares reactive state, surface geometry and layout without advancing systems, polling input or calling render hooks. Queries do not consume damage or advance painted geometry. Subsequent changes are included when drawing prepares its plan again; this is not a promise of the next surface flush rectangles.
    ///
    /// Returns an empty plan when there is no root or no damage. Preparation, content and layout failures use the same `RenderError` variants as rendering; layout details are available through [`Self::last_text_layout_failure`].
    pub fn dirty_regions(&mut self) -> Result<&DirtyRegions, RenderError> {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        self.prune_dead_layers();
        let Some(root) = self.render_root() else {
            self.dirty_plan.clear();
            return Ok(&self.dirty_plan);
        };
        self.prepare_text_layout()
            .map_err(|_| RenderError::TextPreparation)?;
        let transform = self.backend.viewport();
        self.prepare_dirty_storage();
        self.sync_surface_geometry(transform);
        self.prepare_pending_paint(false);
        if self.text_content_failure(true).is_some() {
            self.world.mark_subtree_dirty(root);
            return Err(RenderError::TextContent);
        }
        self.text_layout_started = true;
        render_system::try_collect_dirty_regions_into(
            &mut self.world,
            root,
            &transform,
            &mut self.dirty_plan,
        )
        .map_err(|_| RenderError::TextLayout)?;
        let root_hidden = crate::ui::branch::is_effectively_hidden(&self.world, root);
        let persistence = self.backend.persistence();
        let global_full = self.needs_full_redraw
            || (self.painted_root_hidden && !root_hidden)
            || self.backend.needs_redraw()
            || (!self.dirty_plan.is_empty() && root_hidden);
        let catchup_full = !global_full
            && !self.dirty_plan.is_empty()
            && persistence == BackbufferPersistence::DoubleBuffered
            && self.prev_frame_full;
        let full_redraw = global_full
            || catchup_full
            || (!self.dirty_plan.is_empty() && persistence == BackbufferPersistence::Transient);
        if full_redraw {
            self.dirty_plan.clear();
            let (width, height) = transform.logical_size();
            self.dirty_plan.rects.push(Rect::new(0, 0, width, height));
        } else if !self.dirty_plan.is_empty()
            && persistence == BackbufferPersistence::DoubleBuffered
        {
            let _ = merge_double_buffered_plan(
                &self.world,
                &self.prev_frame_dirty,
                &self.prev_frame_shifts,
                &mut self.dirty_plan,
                true,
                self.factory.supports_scroll_blit(),
                self.factory.supports_prev_frame_scroll_blit(&self.backend),
            );
        }
        Ok(&self.dirty_plan)
    }

    fn paint_revision(&self) -> (u64, u64, u64) {
        (
            self.world.component_revision::<crate::ui::dirty::Dirty>(),
            self.world
                .component_revision::<crate::ui::dirty::VisualDirty>(),
            self.world
                .resource::<crate::ui::dirty::ExactDirtyRegions>()
                .map_or(0, |regions| regions.revision()),
        )
    }

    /// Request a full repaint on the next draw, including a draw driven by
    /// [`Self::step`]. No frame is submitted by this call.
    pub fn request_redraw(&mut self) {
        self.invalidate_all_buffers();
    }

    /// Render only dirty regions. Falls back to full render if no dirty tracking.
    pub fn render_dirty(&mut self) -> Result<(), RenderError> {
        self.render_pending().map(|_| ())
    }

    pub(super) fn render_pending(&mut self) -> Result<bool, RenderError> {
        self.render_pending_with_flush(false)
    }

    pub(super) fn render_pending_with_flush(
        &mut self,
        already_flushed: bool,
    ) -> Result<bool, RenderError> {
        self.with_timing(FrameOperation::Draw, |app| {
            let result = app.render_dirty_inner(already_flushed);
            app.record_render_result(&result);
            result
        })
    }

    #[inline(never)]
    fn prepare_dirty_plan(
        &mut self,
        already_flushed: bool,
    ) -> Result<Option<DirtyFramePrep>, RenderError> {
        self.prune_dead_layers();
        let Some(root) = self.render_root() else {
            return Ok(None);
        };
        self.prepare_text_layout()
            .map_err(|_| RenderError::TextPreparation)?;
        self.apply_pending_display_rotation();
        let initial_transform = self.backend.viewport();
        self.prepare_text_raster_scratch(&initial_transform);
        let transform = self.prepare_render_with_flush(initial_transform, already_flushed);
        if transform != initial_transform {
            self.prepare_text_raster_scratch(&transform);
        }
        let revision = self.paint_revision();
        if self.resource_wait_revision == Some(revision) {
            return Err(RenderError::ResourcePending);
        }
        self.resource_wait_revision = None;
        if self.text_content_failure(true).is_some() {
            self.world.mark_subtree_dirty(root);
            return Err(RenderError::TextContent);
        }
        let root_hidden = crate::ui::branch::is_effectively_hidden(&self.world, root);

        let layout_start = self.timing_clock_ns();
        self.text_layout_started = true;

        let collected = crate::trace_span!("frame.collect_dirty", {
            render_system::try_collect_dirty_regions_into(
                &mut self.world,
                root,
                &transform,
                &mut self.dirty_plan,
            )
        });
        if collected.is_err() {
            self.record_phase(FramePhase::Layout, layout_start, self.timing_clock_ns());
            self.dirty_plan.clear();
            return Err(RenderError::TextLayout);
        }
        let persistence = self.backend.persistence();
        let has_damage = !self.dirty_plan.is_empty();
        let global_full = self.needs_full_redraw
            || (self.painted_root_hidden && !root_hidden)
            || self.backend.needs_redraw()
            || (has_damage && root_hidden);
        let catchup_full = !global_full
            && has_damage
            && persistence == BackbufferPersistence::DoubleBuffered
            && self.prev_frame_full;
        let full_redraw = global_full
            || catchup_full
            || (has_damage && persistence == BackbufferPersistence::Transient);

        let layout_end = self.timing_clock_ns();
        self.record_phase(FramePhase::Layout, layout_start, layout_end);

        Ok(Some(DirtyFramePrep {
            root,
            transform,
            root_hidden,
            persistence,
            global_full,
            full_redraw,
            layout_start,
            layout_end,
        }))
    }

    #[cold]
    #[inline(never)]
    fn handle_dirty_present_error(
        &mut self,
        root: crate::ecs::Entity,
        layout_end: Option<u64>,
        err: PresentError,
    ) -> RenderError {
        let PresentError {
            phase,
            error,
            timings,
        } = err;
        self.world.mark_subtree_dirty(root);
        match phase {
            PresentPhase::Render => {
                self.record_phase(
                    FramePhase::Render,
                    layout_end,
                    timings.render_end_ns.or_else(|| self.timing_clock_ns()),
                );
                if error == RenderError::ResourcePending {
                    self.resource_wait_revision = Some(self.paint_revision());
                }
            }
            PresentPhase::Flush => {
                let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
                self.record_phase(FramePhase::Render, layout_end, render_end);
                self.record_phase(
                    FramePhase::Flush,
                    render_end,
                    timings.flush_end_ns.or_else(|| self.timing_clock_ns()),
                );
            }
        }
        error
    }

    #[inline(never)]
    fn finish_dirty_frame(
        &mut self,
        prep: &DirtyFramePrep,
        timings: crate::render::factory::PresentTimings,
        requests: crate::core::reactive::PaintRequestScope,
        updated_double_buffered: bool,
    ) {
        let render_end = timings.render_end_ns.or_else(|| self.timing_clock_ns());
        self.record_phase(FramePhase::Render, prep.layout_end, render_end);
        let render_ns = prep
            .layout_start
            .zip(render_end)
            .and_then(|(a, b)| b.checked_sub(a));

        requests.commit();
        self.record_acceptance();
        render_system::acknowledge_rendered_outputs(&self.world);
        self.record_phase(
            FramePhase::Flush,
            render_end,
            timings.flush_end_ns.or_else(|| self.timing_clock_ns()),
        );
        let seed_start = self.timing_clock_ns();
        render_system::acknowledge_painted_frame(&mut self.world, prep.root, &prep.transform);
        crate::ui::flush_bindings(&mut self.world);
        self.record_phase(FramePhase::SeedPrev, seed_start, self.timing_clock_ns());
        self.timing_outcome(TimingOutcome::Completed);
        self.needs_full_redraw = false;
        self.resource_wait_revision = None;
        self.painted_root_hidden = prep.root_hidden;
        if prep.global_full {
            self.prev_frame_full = true;
            self.prev_frame_dirty.clear();
            self.prev_frame_shifts.clear();
        } else if updated_double_buffered {
            self.prev_frame_full = false;
        }

        {
            crate::trace_span!("frame.finalize");
            self.publish_cache_stats();
        }
        {
            crate::trace_span!("frame.post_render");
            for p in &mut self.plugins {
                p.post_render(&mut self.world, render_ns);
            }
        }
        self.sync_platform_input();
    }

    #[inline(never)]
    fn finish_idle_frame(&mut self, prep: &DirtyFramePrep) {
        // Idle frame: clear LastDirtyRegions so consumers (cursor
        // feedback, perf-plan-probe) can distinguish "this frame
        // produced no shift" from "stale plan from N frames ago".
        if let Some(last) = self
            .world
            .resource_mut::<crate::ui::render_system::LastDirtyRegions>()
        {
            last.0.clear();
        } else {
            self.world
                .insert_resource(crate::ui::render_system::LastDirtyRegions::default());
        }

        let render_end = self.timing_clock_ns();
        self.record_phase(FramePhase::Render, prep.layout_end, render_end);
        let render_ns = prep
            .layout_start
            .zip(render_end)
            .and_then(|(a, b)| b.checked_sub(a));
        self.timing_outcome(TimingOutcome::Idle);
        {
            crate::trace_span!("frame.finalize");
            self.publish_cache_stats();
        }
        {
            crate::trace_span!("frame.post_render");
            for p in &mut self.plugins {
                p.post_render(&mut self.world, render_ns);
            }
        }
        self.sync_platform_input();
    }

    #[inline(never)]
    #[mirui::trace_fn("frame.dirty")]
    fn render_dirty_inner(&mut self, already_flushed: bool) -> Result<bool, RenderError> {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        let Some(prep) = self.prepare_dirty_plan(already_flushed)? else {
            return Ok(false);
        };

        if !self.dirty_plan.is_empty() || prep.full_redraw {
            let requests = match render_system::prepare_paint_requests(&self.world) {
                Ok(requests) => requests,
                Err(error) => {
                    self.record_phase(FramePhase::Render, prep.layout_end, self.timing_clock_ns());
                    return Err(error);
                }
            };
            let clock_fn = self.timing_clock_fn();
            let active_flush = match ActiveFlush::begin(&mut self.backend) {
                Ok(active) => active,
                Err(error) => {
                    self.timing.record_phase(
                        FramePhase::Render,
                        prep.layout_end,
                        clock_fn.map(|f| f()),
                    );
                    return Err(error);
                }
            };
            self.needs_full_redraw = true;
            let updated_double_buffered = prep.persistence == BackbufferPersistence::DoubleBuffered
                && !self.dirty_plan.is_empty()
                && !prep.global_full;
            if updated_double_buffered {
                update_double_buffered_plan(
                    &self.world,
                    &mut self.prev_frame_dirty,
                    &mut self.prev_frame_shifts,
                    &mut self.dirty_plan,
                    !prep.full_redraw,
                    self.factory.supports_scroll_blit(),
                    self.factory
                        .supports_prev_frame_scroll_blit(active_flush.backend()),
                );
            }
            if prep.full_redraw {
                self.dirty_plan.clear();
                let (lw, lh) = prep.transform.logical_size();
                self.dirty_plan.rects.push(Rect::new(0, 0, lw, lh));
            }
            let redraw_strategy = active_flush.backend().redraw_strategy();

            // Collection already normalized the logical damage. Only expanding
            // scroll transfers adds rectangles that need another union pass.
            if !self.factory.supports_scroll_blit() && !self.dirty_plan.shifts.is_empty() {
                flatten_unsupported_shifts(&mut self.dirty_plan);
            }
            let physical =
                self.dirty_plan
                    .physical_redraw(prep.transform, prep.full_redraw, redraw_strategy);
            record_last_dirty_regions(&mut self.world, &self.dirty_plan);
            let clear_color = if prep.root_hidden {
                hidden_root_clear_color(&self.world, prep.root)
            } else {
                multi_layer_clear_color(&self.world, &self.layers)
            };

            let present_result = {
                let after_paint = AfterPaintGuard::enter(&mut self.world);
                let mut paint_ctx = FramePaintContext::prepare(
                    after_paint.world(),
                    prep.root,
                    prep.transform,
                    &requests,
                    prep.root_hidden,
                    false,
                    clear_color,
                    &mut self.paint_scratch,
                );
                self.factory.present_frame(
                    active_flush,
                    &prep.transform,
                    &self.dirty_plan,
                    physical.as_slice(),
                    clock_fn,
                    &mut paint_ctx,
                )
            };

            let timings = match present_result {
                Ok(timings) => timings,
                Err(err) => {
                    return Err(self.handle_dirty_present_error(prep.root, prep.layout_end, err));
                }
            };

            self.finish_dirty_frame(&prep, timings, requests, updated_double_buffered);
            return Ok(true);
        }

        self.finish_idle_frame(&prep);
        Ok(false)
    }
}

pub(super) fn clone_texture_owned(
    src: &crate::render::texture::Texture<'static>,
) -> Result<crate::render::texture::Texture<'static>, RenderError> {
    use crate::render::texture::Texture;
    let source = src.read_pixels()?;
    let mut owned = Texture::owned(source.width(), source.height(), src.format())?;
    owned.alpha_mode = src.alpha_mode;
    let mut target = owned.pixels_mut()?;
    if source.direct_format().is_none() {
        for y in 0..i32::from(source.height()) {
            for x in 0..i32::from(source.width()) {
                target.set_pixel(x, y, &source.get_pixel(x, y));
            }
        }
        return Ok(owned);
    }
    let stride = target.stride();
    for (row, destination) in target.bytes_mut().chunks_exact_mut(stride).enumerate() {
        let start = row * source.stride();
        destination.copy_from_slice(&source.bytes()[start..start + stride]);
    }
    Ok(owned)
}
