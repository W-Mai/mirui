mod local_fast;
mod sync;

pub(super) use local_fast::try_update_local_leaf_geometry;
pub(super) use sync::build_snapshot_tree;
#[cfg(test)]
pub(super) use sync::{
    LayoutTreeChanges, collect_entities_preorder, refresh_layout_tree, refresh_stable_layout_tree,
};

use local_fast::{LocalLeafCandidate, MAX_LOCAL_LEAF_DIRTY, prepare_local_layout};
use sync::{
    LayoutTreeChanges as SyncTreeChanges, begin_text_frame_from_tree,
    build_initial_layout_snapshot, clear_hidden_root_layout, prune_parked_layout_nodes,
    rebuild_snapshot_entities, refresh_stable_layout_tree as sync_refresh_stable_tree,
    refresh_structural_layout_tree, reserve_initial_layout_storage, world_has_font_metric_leaf,
    world_has_transforms,
};

use super::text_layout::{
    TextInputReuse, TextLayoutFailure, layout_text_tree, prepare_text_geometry,
    publish_text_geometry,
};
use super::{output_plan, prepared_paint::PreparedPaint};
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollConfig, ScrollOffset};
use crate::text::TextGeometry;
use crate::types::{Fixed, Rect, Viewport};
use crate::ui::layout::{
    LayoutStyleReader, ParkedArena, SnapshotNode, SnapshotTree, compute_snapshot_layout,
};
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Children, Outputs, Parent, Style, Widget};
use alloc::{boxed::Box, vec::Vec};

#[cfg(test)]
use super::local_layout_tests;

pub(crate) fn display_pixel_aspect(world: &World) -> Fixed {
    world.resource::<crate::surface::DisplayInfo>().map_or(
        Fixed::ONE,
        crate::surface::DisplayInfo::effective_pixel_aspect,
    )
}

pub(crate) fn resolve_inherited_line_height(world: &World, entity: Entity, style: &Style) -> Fixed {
    let typography = ui::Typography::inherited(world, entity, style);
    let lh = crate::render::font::resolve_or_default(world, typography.font_stack.primary())
        .map_or_else(
            || Fixed::from_int(i32::from(typography.font_size.unwrap_or(16))),
            |font| {
                let ppem = font.ppem_for(typography.font_size);
                font.metrics(ppem).line_height
            },
        );
    lh.max(Fixed::ONE)
}

pub(crate) fn resolve_padding_line_height(world: &World, entity: Entity, style: &Style) -> Fixed {
    if style.layout.padding.has_em() {
        resolve_inherited_line_height(world, entity, style)
    } else {
        Fixed::ONE
    }
}

#[inline]
pub(super) fn current_screen_radius(world: &World) -> Fixed {
    world
        .resource::<crate::surface::ScreenRadiusSignal>()
        .map_or(
            Fixed::ZERO,
            crate::surface::ScreenRadiusSignal::get_untracked,
        )
}

#[inline]
pub(super) fn current_screen_insets(world: &World) -> crate::surface::SafeAreaInsets {
    world
        .resource::<crate::surface::ScreenInsetsSignal>()
        .map_or(
            crate::surface::SafeAreaInsets::ZERO,
            crate::surface::ScreenInsetsSignal::get_untracked,
        )
        .clamp_non_negative()
}

#[inline]
pub(super) fn current_safe_area_insets(world: &World) -> crate::surface::SafeAreaInsets {
    world.resource::<crate::surface::SafeAreaSignal>().map_or(
        crate::surface::SafeAreaInsets::ZERO,
        crate::surface::SafeAreaSignal::get_untracked,
    )
}

#[inline]
pub(super) fn current_i18n_fingerprint(
    world: &World,
) -> Option<(crate::core::i18n::Locale, u64, usize, usize)> {
    world
        .resource::<crate::core::i18n::I18n>()
        .map(crate::core::i18n::I18n::layout_fingerprint)
}

#[derive(Default)]
pub(super) struct FontInputs {
    revision: Option<alloc::rc::Rc<core::cell::Cell<u64>>>,
    observed: u64,
    providers: u64,
    pixel_aspect: Fixed,
}

impl FontInputs {
    pub(super) fn capture(world: &World) -> Self {
        use core::hash::{Hash, Hasher};
        let fonts = world.resource::<crate::render::font::FontManager>();
        let revision = fonts.map(|fonts| fonts.revision_cell());
        let observed = revision.as_ref().map_or(0, |revision| revision.get());
        // Providers may advance independently of their manager. Inspect the
        // resident faces once per preparation, without resolving tokens or
        // changing cache recency. Order-independent accumulation survives LRU
        // reordering; manager revisions cover token-to-value replacement.
        let mut providers = 0_u64;
        if let Some(fonts) = fonts {
            fonts.visit_resident(|font| {
                let mut hash = rustc_hash::FxHasher::default();
                (
                    font.face_id().value(),
                    font.revision(),
                    font.size,
                    font.storage_identity(),
                )
                    .hash(&mut hash);
                providers = providers.wrapping_add(hash.finish());
            });
        }
        Self {
            revision,
            observed,
            providers,
            pixel_aspect: display_pixel_aspect(world),
        }
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        self.observed == other.observed
            && self.providers == other.providers
            && self.pixel_aspect == other.pixel_aspect
            && match (&self.revision, &other.revision) {
                (None, None) => true,
                (Some(a), Some(b)) => alloc::rc::Rc::ptr_eq(a, b),
                _ => false,
            }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct TextInputRevisions {
    pub(super) content: u64,
    pub(super) style_metrics: u64,
}

impl TextInputRevisions {
    pub(super) fn capture(world: &mut World) -> Option<Self> {
        use crate::ecs::world::ComponentChangeKind;
        use crate::ui::widgets::Text;

        let style_metrics = match world.filtered_component_revision::<Style>() {
            Some(revision) => revision,
            None => {
                if !world_has_font_metric_leaf(world) {
                    return None;
                }
                world.watch_component_revision::<Text>();
                world.watch_filtered_component_revision::<Style>(|kind| match kind {
                    ComponentChangeKind::Component => true,
                    ComponentChangeKind::InheritedStyle(fields) => {
                        ui::style::metrics_changed(fields)
                    }
                    _ => false,
                });
                world.filtered_component_revision::<Style>()?
            }
        };
        Some(Self {
            content: world.tracked_component_revision::<Text>()?,
            style_metrics,
        })
    }
}

pub(super) type MaintenanceRevisions = [u64; 13];

/// Consolidated global input fingerprint captured when a [`LayoutSnapshot`] commits.
///
/// Replaces scattered viewport / safe-area / contour / maintenance / scroll / font
/// guard chains across `damage.rs`, `prepare_input_geometry`, `reconcile_layout_snapshot`,
/// `compute_layout_snapshot`, and `prepare_local_layout` with a single source of truth.
#[derive(Default)]
pub(super) struct LayoutInputStamp {
    pub(super) logical_w: u16,
    pub(super) logical_h: u16,
    pub(super) screen_radius: Fixed,
    pub(super) screen_insets: crate::surface::SafeAreaInsets,
    pub(super) safe_area_insets: crate::surface::SafeAreaInsets,
    pub(super) i18n_fingerprint: Option<(crate::core::i18n::Locale, u64, usize, usize)>,
    pub(super) style_revision: u64,
    pub(super) contour_scroll_hash: u64,
    pub(super) scroll_config_revision: [u64; 2],
    pub(super) maintenance_revisions: MaintenanceRevisions,
    pub(super) font_inputs: FontInputs,
    pub(super) text_inputs: Option<TextInputRevisions>,
}

impl LayoutInputStamp {
    pub(super) fn initial(world: &World, logical_w: u16, logical_h: u16) -> Self {
        Self {
            logical_w,
            logical_h,
            screen_radius: current_screen_radius(world),
            screen_insets: current_screen_insets(world),
            safe_area_insets: current_safe_area_insets(world),
            i18n_fingerprint: current_i18n_fingerprint(world),
            ..Self::default()
        }
    }

    pub(super) fn watch_maintenance(world: &mut World) {
        world.watch_component_revision::<Children>();
        world.watch_component_revision::<Parent>();
        world.watch_component_revision::<ui::Hidden>();
        world.watch_component_revision::<ui::branch::CachedBranchVisibility>();
        world.watch_component_revision::<Widget>();
        world.watch_component_revision::<Style>();
        world.watch_component_revision::<ui::SafeAreaPadding>();
        world.watch_component_revision::<ui::IgnoreSafeArea>();
        world.watch_component_revision::<ui::ConcentricRadius>();
        world.watch_component_revision::<ui::FollowContour>();
        world.watch_component_revision::<ui::AspectRatio>();
    }

    pub(super) fn capture_maintenance(world: &World) -> MaintenanceRevisions {
        let [grid_cfg, grid_item] = ui::layout::grid_revisions(world);
        [
            world.component_revision::<Children>(),
            world.component_revision::<Parent>(),
            world.component_revision::<ui::Hidden>(),
            world.component_revision::<ui::branch::CachedBranchVisibility>(),
            world.component_membership_revision::<Widget>(),
            world.component_membership_revision::<Style>(),
            world.component_revision::<ui::SafeAreaPadding>(),
            world.component_revision::<ui::IgnoreSafeArea>(),
            world.component_revision::<ui::ConcentricRadius>(),
            world.component_revision::<ui::FollowContour>(),
            world.component_revision::<ui::AspectRatio>(),
            grid_cfg,
            grid_item,
        ]
    }

    pub(super) fn capture_scroll_config(world: &World) -> [u64; 2] {
        // Changing the position is visual only. Adding or removing a viewport
        // also changes the layout of horizontal content and nested ranges.
        [
            world.component_revision::<ScrollConfig>(),
            world.component_membership_revision::<ScrollOffset>(),
        ]
    }

    #[inline]
    pub(super) fn viewport_matches(&self, logical_w: u16, logical_h: u16) -> bool {
        self.logical_w == logical_w && self.logical_h == logical_h
    }

    #[inline]
    pub(super) fn display_geometry_current(&self, world: &World) -> bool {
        self.screen_radius == current_screen_radius(world)
            && self.screen_insets == current_screen_insets(world)
            && self.safe_area_insets == current_safe_area_insets(world)
    }

    #[inline]
    pub(super) fn maintenance_current(&self, world: &World) -> bool {
        self.maintenance_revisions == Self::capture_maintenance(world)
    }

    #[inline]
    pub(super) fn scroll_config_current(&self, world: &World) -> bool {
        self.scroll_config_revision == Self::capture_scroll_config(world)
    }

    #[inline]
    pub(super) fn contour_scroll_current(
        &self,
        world: &World,
        safe_area: &ui::layout::SafeAreaTable,
    ) -> bool {
        self.contour_scroll_hash == safe_area.contour_scroll_hash(world)
    }
}

pub(crate) struct LayoutSnapshot {
    pub(super) root: Entity,
    pub(super) valid: bool,
    pub(super) bindings_pending: bool,
    pub(super) inputs: LayoutInputStamp,
    pub(crate) layout_tree: SnapshotTree,
    pub(crate) safe_area: ui::layout::SafeAreaTable,
    pub(super) concentric_frames: Vec<(Rect, Fixed, crate::types::Point)>,
    pub(super) staging_nodes: Vec<SnapshotNode>,
    pub(super) parked: ParkedArena,
    pub(super) reachable: Vec<Entity>,
    pub(crate) entities: Vec<Entity>,
    entity_to_pos: Vec<u32>,
    pub(super) node_rects: Vec<Rect>,
    pub(super) visual_dirty_updates: Vec<(Entity, crate::ui::dirty::PaintCoverage)>,
    pub(super) seeded_geometry_revision: Option<u64>,
    pub(super) seeded_non_style_geometry_revision: Option<u64>,
    pub(super) seeded_output_scale: Fixed,
    pub(super) seeded_paint_revision: u64,
    pub(super) prepared_state_revision: u64,
    pub(super) seeded_has_transforms_or_clips: bool,
    pub(super) paint_only_frame: bool,
    pub(super) paint_only_dirty_revision: u64,
    pub(crate) paths: ui::layout::paths::LayoutPaths,
    pub(crate) layout_participants: ui::prepared_layout::LayoutParticipants,
    pub(super) painted_damage: Vec<Entity>,
    pub(super) prepared_paint: PreparedPaint,
    local_leaf_candidates: Vec<LocalLeafCandidate>,
    local_leaf_outcomes: Vec<super::text_layout::InPlaceTextOutcome>,
}

impl LayoutSnapshot {
    pub(crate) fn trim_memory(&mut self) {
        self.staging_nodes = Vec::new();
        self.reachable = Vec::new();
        self.visual_dirty_updates = Vec::new();
        self.local_leaf_candidates = Vec::new();
        self.local_leaf_outcomes = Vec::new();
        self.paint_only_frame = false;
        self.safe_area.release();
        self.concentric_frames = Vec::new();
        self.paths.release();
        self.layout_participants.release();
    }

    pub(super) fn invalidate_geometry_plan(&mut self) {
        self.paths.invalidate();
        self.layout_participants.invalidate();
    }

    #[inline(never)]
    pub(crate) fn prepare_geometry_plan(&mut self, world: &mut World) {
        self.layout_participants.prepare(world, &self.entities);
        let outputs = world.resource::<Outputs<ui::LayoutGeometry>>();
        if !outputs.is_some_and(Outputs::has_requests) && !self.layout_participants.has_geometry() {
            self.paths.release();
            return;
        }
        let relation_revision = world
            .resource::<ui::outputs::relations::OutputRelations>()
            .map_or(
                0,
                ui::outputs::relations::OutputRelations::structure_revision,
            );
        self.paths.prepare(
            &self.layout_tree,
            self.entities.len(),
            [relation_revision, self.layout_participants.revision(), 0],
            |entity| {
                outputs.is_some_and(|outputs| outputs.is_requested(entity))
                    || self.layout_participants.needs_geometry(entity)
            },
        );
    }

    pub(super) fn matches(&self, root: Entity, logical_w: u16, logical_h: u16) -> bool {
        self.valid && self.root == root && self.inputs.viewport_matches(logical_w, logical_h)
    }

    pub(super) fn maintenance_current(&self, world: &World) -> bool {
        self.valid && self.inputs.maintenance_current(world)
    }

    pub(super) fn scroll_config_current(&self, world: &World) -> bool {
        self.inputs.scroll_config_current(world)
    }

    pub(super) fn contour_scroll_current(&self, world: &World) -> bool {
        self.inputs.contour_scroll_current(world, &self.safe_area)
    }

    /// True when the snapshot's active entity set, viewport, display curvature/bezel,
    /// contour scroll, and pending-binding status allow incremental local solving
    /// (safe-area changes still refresh every node's style hash and fall back to full
    /// solve whenever `SafeAreaTable` expands or applies contour geometry).
    pub(super) fn can_local_solve(
        &self,
        world: &World,
        root: Entity,
        logical_w: u16,
        logical_h: u16,
    ) -> bool {
        self.matches(root, logical_w, logical_h)
            && self.maintenance_current(world)
            && self.inputs.screen_radius == current_screen_radius(world)
            && self.inputs.screen_insets == current_screen_insets(world)
            && !self.bindings_pending
            && self.contour_scroll_current(world)
    }

    /// True when the snapshot's active entity set, viewport, display geometry,
    /// safe-area insets, and pending-binding status all match `world`.
    pub(super) fn geometry_stable(
        &self,
        world: &World,
        root: Entity,
        logical_w: u16,
        logical_h: u16,
    ) -> bool {
        self.matches(root, logical_w, logical_h)
            && self.maintenance_current(world)
            && self.inputs.display_geometry_current(world)
            && !self.bindings_pending
    }

    /// True when all non-font layout inputs (viewport, display geometry,
    /// safe-area/contour scroll, maintenance, bindings, and scroll config) match `world`.
    pub(super) fn layout_inputs_current(
        &self,
        world: &World,
        root: Entity,
        logical_w: u16,
        logical_h: u16,
    ) -> bool {
        self.geometry_stable(world, root, logical_w, logical_h)
            && self.contour_scroll_current(world)
            && self.scroll_config_current(world)
    }

    /// True when the full snapshot can be reused without re-solving layout or text.
    pub(super) fn fully_reusable(
        &self,
        world: &World,
        root: Entity,
        logical_w: u16,
        logical_h: u16,
        font_inputs: &FontInputs,
        text_inputs: Option<TextInputRevisions>,
    ) -> bool {
        self.layout_inputs_current(world, root, logical_w, logical_h)
            && self.inputs.font_inputs.matches(font_inputs)
            && self.inputs.text_inputs == text_inputs
    }

    /// True when only scroll offsets affecting `FollowContour` changed since commit,
    /// allowing an O(nodes) contour-only re-solve with zero style/text refresh.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn contour_scroll_only(
        &self,
        world: &World,
        root: Entity,
        logical_w: u16,
        logical_h: u16,
        font_inputs: &FontInputs,
        text_inputs: Option<TextInputRevisions>,
        i18n_fingerprint: Option<(crate::core::i18n::Locale, u64, usize, usize)>,
        style_revision: u64,
    ) -> bool {
        self.geometry_stable(world, root, logical_w, logical_h)
            && !self.contour_scroll_current(world)
            && self.scroll_config_current(world)
            && self.inputs.font_inputs.matches(font_inputs)
            && self.inputs.text_inputs == text_inputs
            && self.inputs.i18n_fingerprint == i18n_fingerprint
            && self.inputs.style_revision == style_revision
            && !world.has_any_by_id(core::any::TypeId::of::<crate::ui::widgets::StaticGlyphRun>())
            && world
                .resource::<ViewRegistry>()
                .is_none_or(|registry| registry.active_layout_style_hooks(world).is_empty())
            && !ui::dirty::has_visible_dirty::<ui::dirty::Dirty>(world, root)
    }

    pub(super) fn publish_scroll_bounds(&mut self, world: &mut World) {
        crate::input::event::scroll::bounds::publish(world, &self.entities);
        self.inputs.scroll_config_revision = LayoutInputStamp::capture_scroll_config(world);
    }

    pub(super) fn rebuild_entity_index(&mut self) {
        let max_id = self
            .entities
            .iter()
            .map(|e| e.id as usize)
            .max()
            .map_or(0, |m| m + 1);
        self.entity_to_pos.clear();
        self.entity_to_pos.resize(max_id, u32::MAX);
        for (pos, entity) in self.entities.iter().enumerate() {
            self.entity_to_pos[entity.id as usize] = pos as u32;
        }
    }

    #[inline]
    pub(super) fn position_of(&self, entity: Entity) -> Option<usize> {
        let pos = *self.entity_to_pos.get(entity.id as usize)? as usize;
        (self.entities.get(pos) == Some(&entity)).then_some(pos)
    }

    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
        self.seeded_geometry_revision = None;
        self.paint_only_frame = false;
        self.invalidate_geometry_plan();
    }
}

#[inline(never)]
pub(super) fn compute_layout_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    incremental: bool,
) -> Result<Option<Box<LayoutSnapshot>>, TextLayoutFailure> {
    world.watch_component_revision::<ScrollConfig>();
    world.watch_component_revision::<ScrollOffset>();
    LayoutInputStamp::watch_maintenance(world);
    output_plan::invalidate_geometry(world);
    let mut previous = world.take_resource_box::<LayoutSnapshot>();
    let font_inputs = FontInputs::capture(world);
    let text_inputs = TextInputRevisions::capture(world);
    if ui::branch::is_authored_hidden(world, root) {
        clear_hidden_root_layout(world);
        return Ok(None);
    }
    if incremental
        && let Some(snapshot) = &mut previous
        && snapshot.inputs.font_inputs.matches(&font_inputs)
    {
        match prepare_local_layout(world, snapshot, root, logical_w, logical_h, text_inputs) {
            Ok(true) => return Ok(previous),
            Ok(false) => {}
            Err(error) => {
                snapshot.invalidate();
                if let Some(snapshot) = previous {
                    world.put_resource_box(snapshot);
                }
                return Err(error);
            }
        }
    }
    let stable_entities = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.root == root && snapshot.maintenance_current(world));
    let stable_geometry = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.geometry_stable(world, root, logical_w, logical_h));
    let local_solve = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.can_local_solve(world, root, logical_w, logical_h));
    let font_inputs_match = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.inputs.font_inputs.matches(&font_inputs));
    let text_inputs_match = previous
        .as_ref()
        .and_then(|snapshot| snapshot.inputs.text_inputs)
        == text_inputs;
    let i18n_fingerprint = current_i18n_fingerprint(world);
    let i18n_matches = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.inputs.i18n_fingerprint == i18n_fingerprint);
    let reuse_inputs = if incremental && stable_geometry && font_inputs_match && i18n_matches {
        if text_inputs.is_some() && text_inputs_match {
            TextInputReuse::UnchangedInputs
        } else {
            TextInputReuse::CleanNodes
        }
    } else {
        TextInputReuse::Disabled
    };
    let scroll_config_changed = !previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.scroll_config_current(world));
    let style_revision = world.component_revision::<Style>();
    let contour_scroll_only = incremental
        && previous.as_ref().is_some_and(|snapshot| {
            snapshot.contour_scroll_only(
                world,
                root,
                logical_w,
                logical_h,
                &font_inputs,
                text_inputs,
                i18n_fingerprint,
                style_revision,
            )
        });
    let initial_demand = (!previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.root == root))
    .then(|| reserve_initial_layout_storage(world, root));
    let mut scratch_entities = if stable_entities {
        if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
            let snapshot = previous.as_ref().unwrap();
            cache
                .storage_mut()
                .layouts
                .begin_frame_with_owner_filter(|owner| {
                    let entity = Entity {
                        id: owner as u32,
                        generation: (owner >> 32) as u32,
                    };
                    snapshot.position_of(entity).is_some()
                        && world.get::<Widget>(entity).is_some()
                        && world.get::<Style>(entity).is_some()
                });
        }
        None
    } else {
        let mut entities = previous
            .as_mut()
            .map(|snapshot| core::mem::take(&mut snapshot.entities))
            .unwrap_or_default();
        if let Some(demand) = &initial_demand {
            entities.reserve(demand.nodes);
        }
        begin_text_frame_from_tree(world, root, &mut entities);
        Some(entities)
    };
    let mut changes = SyncTreeChanges {
        scroll_config_changed,
        reuse_inputs,
        solve: if local_solve {
            ui::layout::solve::SolveScope::Unchanged
        } else {
            ui::layout::solve::SolveScope::Full
        },
        ..Default::default()
    };
    let mut safe_area_prepared = false;
    let mut snapshot = crate::core::perf::perf_detail_span!("layout.build_tree", {
        match previous {
            Some(mut snapshot) if snapshot.root == root => {
                let refreshed = if contour_scroll_only {
                    snapshot
                        .safe_area
                        .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
                    safe_area_prepared = true;
                    Ok(true)
                } else if stable_entities {
                    snapshot
                        .safe_area
                        .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
                    safe_area_prepared = true;
                    sync_refresh_stable_tree(
                        world,
                        &mut snapshot.layout_tree,
                        &snapshot.safe_area,
                        &mut changes,
                    )
                    .map(|()| true)
                } else {
                    refresh_structural_layout_tree(
                        world,
                        root,
                        logical_w,
                        logical_h,
                        &mut snapshot,
                        &mut changes,
                    )
                };
                match refreshed {
                    Ok(true) => {}
                    Ok(false) => return Ok(None),
                    Err(failure) => {
                        snapshot.valid = false;
                        if let Some(entities) = scratch_entities.take() {
                            snapshot.entities = entities;
                        }
                        world.put_resource_box(snapshot);
                        return Err(failure);
                    }
                }
                if let Some(entities) = scratch_entities.take() {
                    snapshot.entities = entities;
                }
                snapshot
            }
            _ => {
                let Some(snapshot) = build_initial_layout_snapshot(
                    world,
                    root,
                    logical_w,
                    logical_h,
                    initial_demand.as_ref(),
                    scratch_entities.take().unwrap_or_default(),
                    &mut changes.parked,
                )?
                else {
                    return Ok(None);
                };
                snapshot
            }
        }
    });
    crate::core::perf::perf_detail_span!("layout.initial_compute", {
        if !safe_area_prepared {
            snapshot
                .safe_area
                .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
        }
        let styles = if snapshot.safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, &snapshot.safe_area)
        };
        let solved_locally = local_solve
            && !changes.structure
            && !snapshot.safe_area.has_expand()
            && !snapshot.safe_area.has_contour()
            && snapshot.contour_scroll_current(world)
            && changes.solve.apply(&mut snapshot.layout_tree, &styles);
        #[cfg(test)]
        local_layout_tests::record_solve(solved_locally);
        if !solved_locally {
            compute_snapshot_layout(
                &mut snapshot.layout_tree,
                &styles,
                styles.env(Rect::new(0, 0, logical_w, logical_h)),
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            );
        }
    });
    if !stable_entities {
        crate::core::perf::perf_detail_span!("layout.collect_entities", {
            rebuild_snapshot_entities(&mut snapshot);
        });
    }
    snapshot.seeded_geometry_revision = None;
    snapshot.seeded_non_style_geometry_revision = None;
    snapshot.paint_only_frame = false;
    snapshot.prepared_paint.prepare_for_layout(
        world,
        world.resource::<ViewRegistry>(),
        snapshot.entities.len(),
        world_has_transforms(world),
        stable_entities,
    );
    snapshot
        .prepared_paint
        .prepare_subtrees(&snapshot.layout_tree, changes.structure);
    if !stable_entities || changes.parked {
        crate::core::perf::perf_detail_span!("layout.prune_parked", {
            prune_parked_layout_nodes(
                world,
                root,
                &snapshot.entities,
                &mut snapshot.parked,
                &mut snapshot.reachable,
            );
        });
    }
    let intrinsic_changed = crate::core::perf::perf_detail_span!("layout.text", {
        layout_text_tree(&mut snapshot.layout_tree, world, reuse_inputs)
    });
    let intrinsic_changed = match intrinsic_changed {
        Ok(changed) => changed,
        Err(failure) => {
            snapshot.valid = false;
            world.put_resource_box(snapshot);
            return Err(failure);
        }
    };
    if intrinsic_changed {
        crate::core::perf::perf_detail_span!("layout.final_compute", {
            #[cfg(test)]
            local_layout_tests::record_solve(false);
            let styles = if snapshot.safe_area.is_empty() {
                LayoutStyleReader::new(world)
            } else {
                LayoutStyleReader::with_safe_table(world, &snapshot.safe_area)
            };
            compute_snapshot_layout(
                &mut snapshot.layout_tree,
                &styles,
                styles.env(Rect::new(0, 0, logical_w, logical_h)),
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            )
        });
    }
    snapshot.inputs = LayoutInputStamp {
        logical_w,
        logical_h,
        screen_radius: current_screen_radius(world),
        screen_insets: current_screen_insets(world),
        safe_area_insets: current_safe_area_insets(world),
        i18n_fingerprint,
        style_revision,
        contour_scroll_hash: snapshot.safe_area.contour_scroll_hash(world),
        scroll_config_revision: LayoutInputStamp::capture_scroll_config(world),
        maintenance_revisions: LayoutInputStamp::capture_maintenance(world),
        font_inputs,
        text_inputs,
    };
    snapshot.valid = true;
    Ok(Some(snapshot))
}

pub(super) fn reset_paint_preparation(world: &World) {
    if let Some(snapshot) = world.resource::<LayoutSnapshot>() {
        if let Some(registry) = world.resource::<ViewRegistry>() {
            snapshot.prepared_paint.clear_for_frame(world, registry);
        } else {
            snapshot.prepared_paint.clear();
        }
    }
}

const MAX_LAYOUT_BINDING_UPDATES: usize = 32;

fn layout_update_budget(world: &World) -> usize {
    if ViewRegistry::has_layout_updates(world) {
        return MAX_LAYOUT_BINDING_UPDATES;
    }
    let binding_count = world
        .storage::<ui::layout_binding::LayoutBinding>()
        .map_or(0, |storage| storage.len())
        + crate::input::event::runtime::size_observer_count(world)
        + ui::view::ViewRegistry::prepared_layout_count(world);
    binding_count
        .saturating_add(1)
        .min(MAX_LAYOUT_BINDING_UPDATES)
}

pub(super) fn reconcile_layout_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    reuse_visual_layout: bool,
) -> Result<Option<Box<LayoutSnapshot>>, TextLayoutFailure> {
    let mut update_budget = layout_update_budget(world);
    let mut prepared_revision: Option<(u64, u64, MaintenanceRevisions)> = None;

    for pass in 0..=MAX_LAYOUT_BINDING_UPDATES {
        let layout_unchanged = if pass == 0 {
            reuse_visual_layout && !crate::input::event::hit_test::geometry_changes(world).0
        } else {
            !world.has_pending_component_changes()
                && prepared_revision
                    == Some((
                        world.component_revision::<crate::ui::dirty::Dirty>(),
                        world.revision_group(crate::ecs::world::RevisionGroup::Geometry),
                        LayoutInputStamp::capture_maintenance(world),
                    ))
        };
        let reuse = if layout_unchanged && !ui::branch::is_authored_hidden(world, root) {
            let font_inputs = FontInputs::capture(world);
            let text_inputs = TextInputRevisions::capture(world);
            world.resource::<LayoutSnapshot>().is_some_and(|snapshot| {
                snapshot.fully_reusable(
                    world,
                    root,
                    logical_w,
                    logical_h,
                    &font_inputs,
                    text_inputs,
                )
            })
        } else {
            false
        };
        let snapshot = if reuse {
            world.take_resource_box::<LayoutSnapshot>()
        } else {
            compute_layout_snapshot(
                world,
                root,
                logical_w,
                logical_h,
                reuse_visual_layout && pass == 0,
            )?
        };
        let Some(mut snapshot) = snapshot else {
            return Ok(None);
        };

        write_computed_rects(&snapshot.layout_tree, world);
        snapshot.prepare_geometry_plan(world);
        let participated = match snapshot.layout_participants.reconcile(
            world,
            &mut ui::prepared_layout::PreparedLayout {
                tree: &mut snapshot.layout_tree,
                entities: &snapshot.entities,
                paths: &snapshot.paths,
                viewport: Rect::new(0, 0, logical_w, logical_h),
            },
        ) {
            Ok(change) => change,
            Err(failure) => {
                world.put_resource_box(snapshot);
                return Err(failure);
            }
        };
        if participated.changed() {
            write_computed_rects(&snapshot.layout_tree, world);
        }
        resolve_concentric_radii(
            &snapshot.layout_tree,
            &mut snapshot.concentric_frames,
            logical_w,
            logical_h,
            world,
        );
        // A size callback can mount a subtree with its own layout bindings.
        // Recount only at the old limit. The cap applies to the whole frame.
        if pass == update_budget && pass < MAX_LAYOUT_BINDING_UPDATES {
            update_budget = layout_update_budget(world);
        }
        let invoke = pass < update_budget;
        let pre_callback_revision = if invoke
            && participated != ui::property::PropertyChange::Layout
            && world.resource::<ViewRegistry>().is_some()
        {
            if !world.geometry_watches_registered() {
                world.watch_component_revision::<crate::ui::dirty::Dirty>();
            }
            Some((
                world.component_revision::<crate::ui::dirty::Dirty>(),
                world.revision_group(crate::ecs::world::RevisionGroup::Geometry),
                LayoutInputStamp::capture_maintenance(world),
            ))
        } else {
            None
        };
        let sizes =
            match crate::input::event::runtime::capture_sizes(world, &snapshot.entities, invoke) {
                Ok(sizes) => sizes,
                Err(error) => {
                    crate::warn!(target: "mirui::layout", "size observation skipped: {:?}", error);
                    None
                }
            };
        world.put_resource_box(snapshot);
        let bindings_changed = ui::layout_binding::apply_layout_bindings(world, invoke);
        let views_changed = if invoke {
            ui::view::ViewRegistry::update_layout(world)
        } else {
            false
        };
        let mut changed = participated.changed() | bindings_changed | views_changed;
        if let Some(sizes) = sizes {
            changed |= sizes.changed;
            if invoke {
                sizes.dispatch(world, ui::lifecycle::prepare);
            }
        }
        if !changed || !invoke {
            if changed {
                crate::warn!(target: "mirui::layout", "layout bindings did not settle after {} updates", update_budget);
            }
            let mut snapshot = world.take_resource_box::<LayoutSnapshot>();
            if let Some(snapshot) = &mut snapshot {
                snapshot.bindings_pending = changed;
            }
            return Ok(snapshot);
        }
        prepared_revision = if !bindings_changed && !views_changed {
            pre_callback_revision
        } else {
            None
        };
        ui::flush_bindings(world);
        ui::view::ViewRegistry::invalidate_queries(world);
    }
    Ok(None)
}

pub(super) fn record_text_layout_failure(
    world: &mut World,
    root: Entity,
    failure: TextLayoutFailure,
) {
    if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
        outputs.reset_all();
    }
    if let Some(snapshot) = world.resource_mut::<LayoutSnapshot>() {
        snapshot.valid = false;
        snapshot.invalidate_geometry_plan();
    }
    crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    world.mark_subtree_dirty(root);
    world.insert_resource(failure);
}

/// Compute layout, reporting text capacity and shaping failures before drawing.
/// The last failure is also available as a [`TextLayoutFailure`] world resource.
pub fn try_update_layout(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
) -> Result<(), TextLayoutFailure> {
    update_layout(world, root, transform, false)
}

fn update_layout(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    reuse_visual_layout: bool,
) -> Result<(), TextLayoutFailure> {
    ui::view::ViewRegistry::invalidate_queries(world);
    let (logical_w, logical_h) = transform.logical_size();

    if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
        cache.storage_mut().paths.begin_layout();
    }

    let snapshot =
        match reconcile_layout_snapshot(world, root, logical_w, logical_h, reuse_visual_layout) {
            Ok(snapshot) => snapshot,
            Err(failure) => {
                record_text_layout_failure(world, root, failure);
                return Err(failure);
            }
        };
    let Some(mut snapshot) = snapshot else {
        if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
            outputs.reset_all();
        }
        crate::input::event::scroll::bounds::publish(world, &[]);
        world.remove_resource::<TextLayoutFailure>();
        ui::view::ViewRegistry::invalidate_queries(world);
        return Ok(());
    };
    if let Err(failure) = prepare_text_geometry(world, &snapshot.entities) {
        world.put_resource_box(snapshot);
        record_text_layout_failure(world, root, failure);
        return Err(failure);
    }
    ui::view::ViewRegistry::invalidate_queries(world);
    if let Err(failure) = publish_text_geometry(world, &snapshot.entities) {
        world.put_resource_box(snapshot);
        record_text_layout_failure(world, root, failure);
        return Err(failure);
    }
    // Use the final scroll offsets for both input and published geometry.
    snapshot.publish_scroll_bounds(world);
    crate::input::event::hit_test::update_hit_test_geometry(
        world,
        root,
        logical_w,
        logical_h,
        &snapshot.layout_tree,
        &snapshot.entities,
        &|index| snapshot.prepared_paint.subtree_end(index),
    );
    snapshot.prepare_geometry_plan(world);
    ui::layout_geometry::publish_with_safe_area(
        world,
        &snapshot.layout_tree,
        &snapshot.entities,
        &snapshot.paths,
        Rect::new(0, 0, logical_w, logical_h),
        Some(&snapshot.safe_area),
    );
    ui::view::ViewRegistry::propagate_output_publications(world);
    world.put_resource_box(snapshot);
    world.remove_resource::<TextLayoutFailure>();
    Ok(())
}

pub(crate) fn prepare_input_geometry(
    world: &mut World,
    root: Entity,
    viewport: &Viewport,
) -> Result<(), TextLayoutFailure> {
    use crate::input::event::hit_test;
    hit_test::prepare_geometry_tracking(world);
    if ui::branch::is_authored_hidden(world, root) {
        if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
            outputs.reset_all();
        }
        hit_test::invalidate_hit_test_geometry(world);
        return Ok(());
    }
    ui::view::ViewRegistry::invalidate_queries(world);
    let (width, height) = viewport.logical_size();
    let (_, visual_changed) = hit_test::geometry_changes(world);
    if visual_changed && ui::view::ViewRegistry::update_layout(world) {
        ui::flush_bindings(world);
        ui::view::ViewRegistry::invalidate_queries(world);
    }
    let (layout_changed, visual_changed) = hit_test::geometry_changes(world);
    let layout_current = world
        .resource::<LayoutSnapshot>()
        .is_some_and(|snapshot| snapshot.layout_inputs_current(world, root, width, height));
    if layout_changed
        || !layout_current
        || (visual_changed && ui::view::ViewRegistry::prepared_layout_count(world) != 0)
    {
        return update_layout(world, root, viewport, true);
    }
    if visual_changed || !hit_test::geometry_matches(world, root, width, height) {
        world.with_resource_box::<LayoutSnapshot, _>(|snapshot, world| {
            hit_test::update_hit_test_geometry(
                world,
                root,
                width,
                height,
                &snapshot.layout_tree,
                &snapshot.entities,
                &|index| snapshot.prepared_paint.subtree_end(index),
            );
            snapshot.prepare_geometry_plan(world);
            ui::layout_geometry::publish_with_safe_area(
                world,
                &snapshot.layout_tree,
                &snapshot.entities,
                &snapshot.paths,
                Rect::new(0, 0, width, height),
                Some(&snapshot.safe_area),
            );
        });
        ui::view::ViewRegistry::propagate_output_publications(world);
    }
    Ok(())
}

fn write_computed_rects(tree: &SnapshotTree, world: &mut World) {
    for node in &tree.nodes {
        let entity = node.entity;
        if world
            .get::<ui::ComputedRect>(entity)
            .is_none_or(|rect| rect.0 != node.rect)
        {
            world.insert(entity, ui::ComputedRect(node.rect));
            world.invalidate_visual(entity);
        }
    }
}

/// Resolve [`ConcentricRadius`][ui::ConcentricRadius] down the laid-out BFS tree starting
/// from the visible glass aperture `(viewport inset by screen_insets, surface.screen_radius())`,
/// writing [`ComputedBorderRadius`][ui::ComputedBorderRadius] only for entities that request
/// concentric geometry. Zero per-frame heap allocations.
pub(super) fn resolve_concentric_radii(
    tree: &SnapshotTree,
    frames: &mut Vec<(Rect, Fixed, crate::types::Point)>,
    logical_w: u16,
    logical_h: u16,
    world: &mut World,
) {
    let has_concentric = world
        .storage::<ui::ConcentricRadius>()
        .is_some_and(|s| !s.is_empty());
    let has_computed = world
        .storage::<ui::ComputedBorderRadius>()
        .is_some_and(|s| !s.is_empty());
    if !has_concentric && !has_computed {
        return;
    }
    let len = tree.nodes.len();
    if len == 0 {
        return;
    }
    let bezel = current_screen_insets(world);
    let viewport = Rect {
        x: bezel.left,
        y: bezel.top,
        w: (Fixed::from_int(i32::from(logical_w)) - bezel.left - bezel.right).max(Fixed::ZERO),
        h: (Fixed::from_int(i32::from(logical_h)) - bezel.top - bezel.bottom).max(Fixed::ZERO),
    };
    let screen_radius = current_screen_radius(world);
    frames.clear();
    frames.resize(len, (viewport, screen_radius, crate::types::Point::ZERO));

    for idx in 0..len {
        let (outer_rect, outer_radius, scroll_off) = frames[idx];
        let node = &tree.nodes[idx];
        let entity = node.entity;
        let rect = Rect {
            x: node.rect.x - scroll_off.x,
            y: node.rect.y - scroll_off.y,
            ..node.rect
        };
        let effective_radius =
            if let Some(concentric) = world.get::<ui::ConcentricRadius>(entity).copied() {
                let d_l = (rect.x - outer_rect.x).max(Fixed::ZERO);
                let d_t = (rect.y - outer_rect.y).max(Fixed::ZERO);
                let d_r = ((outer_rect.x + outer_rect.w) - (rect.x + rect.w)).max(Fixed::ZERO);
                let d_b = ((outer_rect.y + outer_rect.h) - (rect.y + rect.h)).max(Fixed::ZERO);
                let d_corner = d_l
                    .max(d_t)
                    .min(d_r.max(d_t))
                    .min(d_l.max(d_b))
                    .min(d_r.max(d_b));
                let raw = (outer_radius - d_corner).max(Fixed::ZERO);
                let min_r = concentric.min_radius.max(Fixed::ZERO);
                let mut resolved = raw.max(min_r);
                if concentric.max_radius > Fixed::ZERO {
                    resolved = resolved.min(concentric.max_radius);
                }
                let half_min_dim = rect.w.min(rect.h) / Fixed::from_int(2);
                if half_min_dim >= Fixed::ZERO {
                    resolved = resolved.min(half_min_dim);
                }
                if world
                    .get::<ui::ComputedBorderRadius>(entity)
                    .is_none_or(|prev| prev.0 != resolved)
                {
                    world.insert(entity, ui::ComputedBorderRadius(resolved));
                    world.invalidate_visual(entity);
                }
                resolved
            } else {
                if world.get::<ui::ComputedBorderRadius>(entity).is_some() {
                    world.remove::<ui::ComputedBorderRadius>(entity);
                    world.invalidate_visual(entity);
                }
                world
                    .get::<Style>(entity)
                    .map_or(Fixed::ZERO, |style| style.border_radius.max(Fixed::ZERO))
            };

        let child_scroll = world
            .get::<ScrollOffset>(entity)
            .copied()
            .map_or(scroll_off, |o| crate::types::Point {
                x: scroll_off.x + o.x,
                y: scroll_off.y + o.y,
            });
        let child_frame = if effective_radius > Fixed::ZERO {
            (rect, effective_radius, child_scroll)
        } else {
            (outer_rect, outer_radius, child_scroll)
        };
        for child_idx in node.child_indices() {
            if let Some(slot) = frames.get_mut(child_idx as usize) {
                *slot = child_frame;
            }
        }
    }
}

pub(crate) fn write_computed_rects_subtree(tree: &SnapshotTree, node_idx: u32, world: &mut World) {
    let Some(node) = tree.get(node_idx) else {
        return;
    };
    let entity = node.entity;
    let rect = node.rect;
    if world
        .get::<ui::ComputedRect>(entity)
        .is_none_or(|existing| existing.0 != rect)
    {
        world.insert(entity, ui::ComputedRect(rect));
        world.invalidate_visual(entity);
    }
    for child_idx in node.child_indices() {
        write_computed_rects_subtree(tree, child_idx, world);
    }
}
