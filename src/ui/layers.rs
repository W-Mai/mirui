//! Same-display multi-layer root management (`Bottom`, `Main`, `Top`, `System`).
//!
//! Layers share one [`World`] and render in bottom-to-top z-order while pointer
//! hit-testing resolves top-to-bottom. When at most one layer is installed (the
//! common single-root case), no synthetic stage entity is spawned and the hot
//! path carries zero extra entities or layout nodes.

use crate::ecs::{Entity, World};

/// Reserved capacity on the synthetic stage container's `Children` list:
/// up to 4 layer roots plus up to 2 input-feedback overlays (`OverlayRotary`,
/// `OverlayCursor`), avoiding reallocations during steady-state layer toggles.
const STAGE_CHILDREN_CAPACITY: usize = 6;

/// Ordered display layers hosted by one application.
///
/// Rendering walks `Bottom -> Main -> Top -> System`. Pointer hit-testing and
/// modal focus traps resolve in reverse order (`System -> Top -> Main -> Bottom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AppLayer {
    /// Background layer rendered beneath [`AppLayer::Main`].
    Bottom = 0,
    /// Primary application root.
    Main = 1,
    /// Overlay layer for modals, popups, tooltips, and drag ghosts.
    Top = 2,
    /// Highest-priority system overlay layer (e.g. IME, debug HUD, notifications).
    System = 3,
}

impl AppLayer {
    /// All layers ordered bottom-to-top (painter's order).
    pub const ALL: [Self; 4] = [Self::Bottom, Self::Main, Self::Top, Self::System];

    /// All layers ordered top-to-bottom (hit-test / focus-trap priority order).
    pub const TOP_DOWN: [Self; 4] = [Self::System, Self::Top, Self::Main, Self::Bottom];

    #[inline]
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// World resource recording the active same-display layer roots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AppLayers {
    slots: [Option<Entity>; 4],
    stage: Option<Entity>,
}

impl AppLayers {
    /// Return the entity registered for `layer`, if any.
    #[inline]
    pub(crate) const fn get(&self, layer: AppLayer) -> Option<Entity> {
        self.slots[layer.index()]
    }

    /// Return the synthetic multi-layer stage container entity, if allocated.
    #[inline]
    pub(crate) const fn stage(&self) -> Option<Entity> {
        self.stage
    }

    /// Count populated layers.
    #[inline]
    pub(crate) const fn active_count(&self) -> usize {
        (self.slots[0].is_some() as usize)
            + (self.slots[1].is_some() as usize)
            + (self.slots[2].is_some() as usize)
            + (self.slots[3].is_some() as usize)
    }

    /// Return `true` if at least one populated layer slot is currently alive in `world`.
    #[inline]
    pub(crate) fn has_live_roots(&self, world: &World) -> bool {
        self.slots
            .iter()
            .copied()
            .flatten()
            .any(|entity| world.is_alive(entity))
    }

    /// Iterate populated `(AppLayer, Entity)` pairs in painter order (`Bottom -> System`).
    #[inline]
    pub(crate) fn bottom_up(&self) -> impl Iterator<Item = (AppLayer, Entity)> + '_ {
        AppLayer::ALL
            .into_iter()
            .filter_map(|layer| self.slots[layer.index()].map(|entity| (layer, entity)))
    }

    /// Iterate populated `(AppLayer, Entity)` pairs in priority order (`System -> Bottom`).
    #[inline]
    pub(crate) fn top_down(&self) -> impl Iterator<Item = (AppLayer, Entity)> + '_ {
        AppLayer::TOP_DOWN
            .into_iter()
            .filter_map(|layer| self.slots[layer.index()].map(|entity| (layer, entity)))
    }

    /// Return the single root passed to layout, dirty tracking, rendering, and hit-testing.
    ///
    /// Returns the internal stage container when two or more layers are active,
    /// or the sole populated layer root directly when at most one layer is set.
    #[inline]
    pub(crate) fn render_root(&self) -> Option<Entity> {
        if self.active_count() >= 2 {
            return self.stage;
        }
        self.slots.iter().copied().flatten().next()
    }

    /// Resolve the live render root from `world`, counting only live layer slots
    /// and falling back to [`crate::ui::WidgetRoot`] when a world-only harness
    /// did not install [`AppLayers`].
    #[inline]
    pub(crate) fn render_root_in(world: &World) -> Option<Entity> {
        if let Some(layers) = world.resource::<Self>() {
            let mut live_count = 0usize;
            let mut sole = None;
            for entity in layers.slots.iter().copied().flatten() {
                if world.is_alive(entity) {
                    live_count += 1;
                    sole = Some(entity);
                }
            }
            if live_count >= 2 {
                return layers.stage.filter(|&stage| world.is_alive(stage));
            }
            if live_count == 1 {
                return sole;
            }
        }
        world
            .resource::<crate::ui::WidgetRoot>()
            .map(|root| root.0)
            .filter(|&root| world.is_alive(root))
    }

    /// Return all live layer roots in painter order (`Bottom -> System`),
    /// falling back to [`crate::ui::WidgetRoot`] when [`AppLayers`] is absent
    /// or has no live roots. Zero heap allocations.
    pub(crate) fn active_roots(world: &World) -> [Option<Entity>; 4] {
        if let Some(layers) = world.resource::<Self>() {
            let mut roots = layers.slots;
            let mut any = false;
            for slot in &mut roots {
                if let Some(entity) = *slot {
                    if world.is_alive(entity) {
                        any = true;
                    } else {
                        *slot = None;
                    }
                }
            }
            if any {
                return roots;
            }
        }
        if let Some(root) = world.resource::<crate::ui::WidgetRoot>()
            && world.is_alive(root.0)
        {
            return [None, Some(root.0), None, None];
        }
        [None; 4]
    }

    /// Return `true` when `entity` belongs to any live active layer root or the
    /// live multi-layer stage container (falling back to [`crate::ui::WidgetRoot`]
    /// when [`AppLayers`] is absent or empty). Performs zero heap allocations.
    pub(crate) fn contains_entity(world: &World, mut entity: Entity) -> bool {
        let roots = Self::active_roots(world);
        let live_count = roots.iter().filter(|slot| slot.is_some()).count();
        if live_count == 0 {
            return false;
        }
        let live_stage = (live_count >= 2)
            .then(|| {
                world
                    .resource::<Self>()
                    .and_then(Self::stage)
                    .filter(|&stage| world.is_alive(stage))
            })
            .flatten();
        let parents = world.storage::<crate::ui::Parent>();
        let limit = world.live_entity_count();
        for _ in 0..=limit {
            if roots.contains(&Some(entity)) || live_stage == Some(entity) {
                return true;
            }
            let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
                return false;
            };
            entity = parent.0;
        }
        false
    }

    /// Return `true` when `entity` belongs to an active layer root, or when
    /// `world` has neither [`AppLayers`] nor [`crate::ui::WidgetRoot`] installed.
    ///
    /// Standalone world-only unit tests frequently spawn widgets directly into
    /// a bare [`World`] without registering a root; treating a rootless world
    /// as unmanaged preserves that ergonomics while still enforcing strict
    /// mounted-layer membership whenever an application or test installs
    /// [`AppLayers`] or [`crate::ui::WidgetRoot`].
    #[inline]
    pub(crate) fn is_mounted_or_unmanaged(world: &World, entity: Entity) -> bool {
        if world.resource::<Self>().is_none() && world.resource::<crate::ui::WidgetRoot>().is_none()
        {
            return true;
        }
        Self::contains_entity(world, entity)
    }

    /// Mark every active layer subtree dirty in `world`.
    pub(crate) fn mark_all_dirty(world: &mut World) {
        if let Some(root) = Self::render_root_in(world) {
            world.mark_subtree_dirty(root);
        }
    }

    /// Return `true` if any stored layer slot or stage entity is no longer alive in `world`.
    pub(crate) fn has_dead(&self, world: &World) -> bool {
        self.slots
            .iter()
            .copied()
            .flatten()
            .any(|entity| !world.is_alive(entity))
            || self.stage.is_some_and(|stage| !world.is_alive(stage))
    }

    /// Remove any layer slot or stage entity that is no longer alive in `world`.
    pub(crate) fn prune_dead(&mut self, world: &World) -> bool {
        let mut pruned = false;
        for slot in &mut self.slots {
            if let Some(entity) = *slot
                && !world.is_alive(entity)
            {
                *slot = None;
                pruned = true;
            }
        }
        if let Some(stage) = self.stage
            && !world.is_alive(stage)
        {
            self.stage = None;
            pruned = true;
        }
        pruned
    }

    pub(crate) fn set_slot(&mut self, layer: AppLayer, entity: Entity) {
        for slot in &mut self.slots {
            if *slot == Some(entity) {
                *slot = None;
            }
        }
        self.slots[layer.index()] = Some(entity);
    }

    pub(crate) fn clear_slot(&mut self, layer: AppLayer) -> Option<Entity> {
        self.slots[layer.index()].take()
    }

    pub(crate) fn sync_stage(&mut self, world: &mut World) {
        self.prune_dead(world);
        if self.active_count() >= 2 {
            let stage = match self.stage {
                Some(existing) if world.is_alive(existing) => existing,
                _ => {
                    let entity = crate::ui::builder::WidgetBuilder::new(world)
                        .layout(crate::ui::layout::LayoutStyle {
                            direction: crate::ui::layout::FlexDirection::Stack,
                            align: crate::ui::layout::AlignItems::Stretch,
                            grow: crate::types::Fixed::ONE,
                            ..Default::default()
                        })
                        .id();
                    world.insert(entity, crate::ui::IgnoreHitTest);
                    world.insert(
                        entity,
                        crate::ui::Children(alloc::vec::Vec::with_capacity(
                            STAGE_CHILDREN_CAPACITY,
                        )),
                    );
                    self.stage = Some(entity);
                    entity
                }
            };
            // Deliberately leave `Parent` unset on layer roots so input
            // bubbling and branch checks remain strictly isolated per layer.
            if let Some(children) = world.get_mut::<crate::ui::Children>(stage) {
                children.0.clear();
                for layer in AppLayer::ALL {
                    if let Some(entity) = self.slots[layer.index()] {
                        children.0.push(entity);
                    }
                }
            } else {
                let mut children = alloc::vec::Vec::with_capacity(STAGE_CHILDREN_CAPACITY);
                for layer in AppLayer::ALL {
                    if let Some(entity) = self.slots[layer.index()] {
                        children.push(entity);
                    }
                }
                world.insert(stage, crate::ui::Children(children));
            }
            world.invalidate(stage);
        } else {
            // Keep an already-allocated stage entity parked with its `Children`
            // capacity intact so subsequent multi-layer toggles perform zero
            // heap allocations while single-layer rendering bypasses `stage`.
            if let Some(stage) = self.stage {
                if world.is_alive(stage) {
                    if let Some(children) = world.get_mut::<crate::ui::Children>(stage) {
                        children.0.clear();
                    }
                } else {
                    self.stage = None;
                }
            }
            if let Some(sole) = self.render_root() {
                world.mark_subtree_dirty(sole);
            }
        }
        world.insert_resource(*self);
        crate::input::feedback::sync_overlay_root(world, self.render_root());
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/layers.rs"]
mod tests;
