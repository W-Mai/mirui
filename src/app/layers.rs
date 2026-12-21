//! Same-display multi-layer root management (`Bottom`, `Main`, `Top`, `System`).
//!
//! Layers share one [`World`] and render in bottom-to-top z-order while pointer
//! hit-testing resolves top-to-bottom. When at most one layer is installed (the
//! common single-root case), no synthetic stage entity is spawned and the hot
//! path carries zero extra entities or layout nodes.

use crate::ecs::{Entity, World};

/// Ordered display layers hosted by one [`App`][crate::app::App].
///
/// Rendering walks `Bottom -> Main -> Top -> System`. Pointer hit-testing and
/// modal focus traps resolve in reverse order (`System -> Top -> Main -> Bottom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AppLayer {
    /// Background layer rendered beneath [`AppLayer::Main`].
    Bottom = 0,
    /// Primary application root (the target of [`App::spawn_root`][crate::app::App::spawn_root]).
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
///
/// Maintained automatically by [`App::set_root`][crate::app::App::set_root],
/// [`App::set_layer`][crate::app::App::set_layer], and
/// [`App::clear_layer`][crate::app::App::clear_layer].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppLayers {
    slots: [Option<Entity>; 4],
    stage: Option<Entity>,
}

impl AppLayers {
    /// Return the entity registered for `layer`, if any.
    #[inline]
    pub const fn get(&self, layer: AppLayer) -> Option<Entity> {
        self.slots[layer.index()]
    }

    /// Return `true` if any layer outside [`AppLayer::Main`] is installed.
    #[inline]
    pub const fn has_extra_layers(&self) -> bool {
        self.slots[AppLayer::Bottom.index()].is_some()
            || self.slots[AppLayer::Top.index()].is_some()
            || self.slots[AppLayer::System.index()].is_some()
    }

    /// Count populated layers.
    #[inline]
    pub const fn active_count(&self) -> usize {
        (self.slots[0].is_some() as usize)
            + (self.slots[1].is_some() as usize)
            + (self.slots[2].is_some() as usize)
            + (self.slots[3].is_some() as usize)
    }

    /// Return `true` if `entity` is any active layer root or the internal stage container.
    #[inline]
    pub fn contains_root(&self, entity: Entity) -> bool {
        self.stage == Some(entity) || self.slots.contains(&Some(entity))
    }

    /// Iterate populated `(AppLayer, Entity)` pairs in painter order (`Bottom -> System`).
    #[inline]
    pub fn bottom_up(&self) -> impl Iterator<Item = (AppLayer, Entity)> + '_ {
        AppLayer::ALL
            .into_iter()
            .filter_map(|layer| self.slots[layer.index()].map(|entity| (layer, entity)))
    }

    /// Iterate populated `(AppLayer, Entity)` pairs in priority order (`System -> Bottom`).
    #[inline]
    pub fn top_down(&self) -> impl Iterator<Item = (AppLayer, Entity)> + '_ {
        AppLayer::TOP_DOWN
            .into_iter()
            .filter_map(|layer| self.slots[layer.index()].map(|entity| (layer, entity)))
    }

    /// Return the single root passed to layout, dirty tracking, rendering, and hit-testing.
    ///
    /// Returns the internal stage container when two or more layers are active,
    /// or the sole populated layer root directly when at most one layer is set.
    #[inline]
    pub fn render_root(&self) -> Option<Entity> {
        if let Some(stage) = self.stage {
            return Some(stage);
        }
        self.slots.iter().copied().flatten().next()
    }

    /// Resolve the active render root from `world`, falling back to [`crate::ui::WidgetRoot`]
    /// when a world-only harness did not install [`AppLayers`].
    #[inline]
    pub(crate) fn render_root_in(world: &World) -> Option<Entity> {
        if let Some(layers) = world.resource::<Self>()
            && let Some(root) = layers.render_root()
        {
            return Some(root);
        }
        world.resource::<crate::ui::WidgetRoot>().map(|root| root.0)
    }

    /// Mark every active layer subtree dirty in `world`.
    pub(crate) fn mark_all_dirty(world: &mut World) {
        if let Some(root) = Self::render_root_in(world) {
            world.mark_subtree_dirty(root);
        }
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
                    self.stage = Some(entity);
                    entity
                }
            };
            let mut children = alloc::vec::Vec::with_capacity(self.active_count());
            for layer in AppLayer::ALL {
                if let Some(entity) = self.slots[layer.index()] {
                    children.push(entity);
                }
            }
            // Deliberately leave `Parent` unset on layer roots so input
            // bubbling and branch checks remain strictly isolated per layer.
            world.insert(stage, crate::ui::Children(children));
            world.invalidate(stage);
        } else if let Some(stage) = self.stage.take() {
            if world.is_alive(stage) {
                world.remove::<crate::ui::Children>(stage);
                world.despawn(stage);
            }
            if let Some(sole) = self.render_root() {
                world.mark_subtree_dirty(sole);
            }
        }
        world.insert_resource(*self);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/app/layers.rs"]
mod tests;
