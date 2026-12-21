use crate::anim::Tween;
use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::dirty::Dirty;
use crate::ui::widgets::tabbar::{INDICATOR_TWEEN_MS, TabBar, TabBarPrev, TabIndicatorTween};
use crate::ui::{Hidden, Parent};

/// Marker placed on each tab's content widget. The `tab_pages_system`
/// keeps `Hidden` synced: only the entity whose `index` matches the
/// referenced `TabBar`'s `selected` is rendered.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabContent {
    pub tab_bar: Entity,
    pub index: u8,
}

impl crate::ecs::Component for TabContent {}

pub(crate) fn tab_pages_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    drive_indicator_tweens(world);
    world.for_each_stable::<TabBar>(|world, bar| sync_indicator(world, bar, true));
    apply_visibility(world, None);
    Ok(())
}

crate::ecs::system::framework_system!(pub tab_pages_system, TabPages, expect = [TabBar]);

fn drive_indicator_tweens(world: &mut World) {
    let dt = world
        .resource::<crate::ecs::DeltaTimeMs>()
        .map_or(16, |d| d.0);
    // Removing a finished tween moves the last entry into its slot.
    // Visit the tail first so that entry has already advanced this tick.
    let key = core::any::TypeId::of::<TabIndicatorTween>();
    for index in (0..world.component_count(key)).rev() {
        let e = world.component_entities(key)[index];
        let (value, done) = {
            let Some(t) = world.get_mut::<TabIndicatorTween>(e) else {
                continue;
            };
            t.tween.tick(dt);
            (t.tween.value(), t.tween.is_finished())
        };
        if let Some(tb) = world.get_mut::<TabBar>(e) {
            tb.indicator_offset = value;
        }
        world.insert(e, Dirty);
        if done {
            world.remove::<TabIndicatorTween>(e);
        }
    }
}

// A binding can commit after systems have run. Keep the indicator and
// page visibility in step with that final selection before layout.
pub(crate) fn selection_committed(world: &mut World, bar: Entity, seed: bool) {
    sync_indicator(world, bar, seed);
    apply_visibility(world, Some(bar));
}

fn sync_indicator(world: &mut World, bar: Entity, seed: bool) {
    let Some(tab) = world.get::<TabBar>(bar) else {
        return;
    };
    let current = tab.selected;
    let previous = world.get::<TabBarPrev>(bar).map(|p| p.selected);
    if tab.count == 0 {
        if tab.indicator_offset != Fixed::ZERO {
            world.get_mut::<TabBar>(bar).unwrap().indicator_offset = Fixed::ZERO;
        }
        if previous.is_some() {
            world.remove::<TabBarPrev>(bar);
            world.remove::<TabIndicatorTween>(bar);
        }
        return;
    }
    let limit = Fixed::from_int(i32::from(tab.count - 1));
    let from = tab.indicator_offset.clamp(Fixed::ZERO, limit);
    if previous == Some(current) && from == tab.indicator_offset {
        return;
    }
    let to = Fixed::from_int(i32::from(current));
    let snap = (previous.is_none() && seed) || from == to;
    world.get_mut::<TabBar>(bar).unwrap().indicator_offset = if snap { to } else { from };
    if snap {
        world.remove::<TabIndicatorTween>(bar);
    } else {
        world.insert(
            bar,
            TabIndicatorTween {
                tween: Tween::ease_to(from, to, INDICATOR_TWEEN_MS),
            },
        );
    }
    world.insert(bar, TabBarPrev { selected: current });
}

fn apply_visibility(world: &mut World, changed_bar: Option<Entity>) {
    world.for_each_stable::<TabContent>(|world, e| {
        let Some(tc) = world.get::<TabContent>(e) else {
            return;
        };
        let bar = tc.tab_bar;
        if changed_bar.is_some_and(|target| target != bar) {
            return;
        }
        let Some(tab) = world.get::<TabBar>(bar) else {
            return;
        };
        let want_hidden = tab.count == 0 || tc.index != tab.selected;
        let is_hidden = world.get::<Hidden>(e).is_some();
        match (want_hidden, is_hidden) {
            (true, false) => {
                world.insert(e, Hidden);
                // The walker skips Hidden, so a Dirty here would never
                // get swept; clear the subtree's leftover markers and
                // push Dirty up to the parent whose rect still covers
                // the freshly-hidden area.
                world.clear_subtree_dirty(e);
                if let Some(parent) = world.get::<Parent>(e).map(|p| p.0) {
                    world.insert(parent, Dirty);
                }
            }
            (false, true) => {
                world.remove::<Hidden>(e);
                // Mark the whole subtree, not just `e`. While `e` was
                // Hidden any global event (theme swap, viewport
                // resize) that walked from the root via
                // `World::mark_subtree_dirty` skipped the subtree, leaving
                // descendants and any cached offscreen buffers with
                // stale data. Marking the subtree on unhide bumps
                // every `OffscreenGeneration` inside.
                world.mark_subtree_dirty(e);
            }
            _ => {}
        }
    });
}

#[crate::view(component = TabContent, name = "TabPages", systems = [tab_pages_system::system()])]
fn tab_pages_view() {}

pub(crate) use tab_pages_view::declaration as view_declaration;
pub use tab_pages_view::view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/tab_pages.rs"]
mod tests;
