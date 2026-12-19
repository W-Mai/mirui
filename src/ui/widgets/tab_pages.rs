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
                crate::ui::retained::wake_display(world, e);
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
mod tests {
    use super::*;
    use crate::ecs::World;

    fn make_bar(world: &mut World, count: u8) -> Entity {
        let e = world.spawn_empty();
        world.insert(e, TabBar::new(count));
        e
    }

    fn make_content(world: &mut World, bar: Entity, index: u8) -> Entity {
        let e = world.spawn_empty();
        world.insert(
            e,
            TabContent {
                tab_bar: bar,
                index,
            },
        );
        e
    }

    #[test]
    fn warmed_pages_and_indicators_do_not_allocate_during_ticks() {
        use crate::test_support::tracked_allocations;

        let mut world = World::default();
        let bar = make_bar(&mut world, 2);
        let first = make_content(&mut world, bar, 0);
        let second = make_content(&mut world, bar, 1);
        tab_pages_system(&mut world).unwrap();
        let idle = tracked_allocations(|| tab_pages_system(&mut world).unwrap());
        world.get_mut::<TabBar>(bar).unwrap().selected = 1;
        tab_pages_system(&mut world).unwrap();
        tab_pages_system(&mut world).unwrap();
        let active = tracked_allocations(|| {
            for _ in 0..20 {
                tab_pages_system(&mut world).unwrap();
            }
        });
        assert!(world.has::<Hidden>(first));
        assert!(!world.has::<Hidden>(second));
        assert_eq!(
            world.get::<TabBar>(bar).unwrap().indicator_offset,
            Fixed::ONE
        );
        assert!(!world.has::<TabIndicatorTween>(bar));
        assert_eq!((idle, active), (0, 0));
    }

    #[test]
    fn finishing_indicators_do_not_skip_or_double_tick_other_bars() {
        let mut world = World::default();
        world.insert_resource(crate::ecs::DeltaTimeMs(16));
        let bars = core::array::from_fn::<_, 5, _>(|_| make_bar(&mut world, 2));
        tab_pages_system(&mut world).unwrap();
        for (index, bar) in bars.iter().copied().enumerate() {
            let duration = if index % 2 == 0 {
                16
            } else {
                INDICATOR_TWEEN_MS
            };
            world.insert(
                bar,
                TabIndicatorTween {
                    tween: Tween::ease_to(Fixed::ZERO, Fixed::ONE, duration),
                },
            );
        }
        let mut expected = Tween::ease_to(Fixed::ZERO, Fixed::ONE, INDICATOR_TWEEN_MS);
        expected.tick(16);
        tab_pages_system(&mut world).unwrap();
        for (index, bar) in bars.into_iter().enumerate() {
            let finished = index % 2 == 0;
            assert_eq!(world.has::<TabIndicatorTween>(bar), !finished);
            assert_eq!(
                world.get::<TabBar>(bar).unwrap().indicator_offset,
                if finished {
                    Fixed::ONE
                } else {
                    expected.value()
                },
            );
            assert!(world.has::<Dirty>(bar));
        }
    }

    #[test]
    fn first_tick_seeds_prev_and_jumps_indicator() {
        let mut world = World::default();
        let bar = make_bar(&mut world, 3);
        if let Some(tb) = world.get_mut::<TabBar>(bar) {
            tb.selected = 2;
        }
        tab_pages_system(&mut world).unwrap();
        let tb = world.get::<TabBar>(bar).unwrap();
        assert_eq!(tb.indicator_offset, Fixed::from_int(2));
        assert!(world.get::<TabIndicatorTween>(bar).is_none());
    }

    #[test]
    fn interrupted_selection_retargets_from_the_displayed_position_and_resets_at_zero() {
        let mut world = World::default();
        let bar = make_bar(&mut world, 3);
        tab_pages_system(&mut world).unwrap();
        world.get_mut::<TabBar>(bar).unwrap().selected = 2;
        selection_committed(&mut world, bar, false);
        tab_pages_system(&mut world).unwrap();
        let displayed = world.get::<TabBar>(bar).unwrap().indicator_offset;
        assert!(displayed > Fixed::ZERO && displayed < Fixed::from_int(2));
        world.get_mut::<TabBar>(bar).unwrap().selected = 1;
        selection_committed(&mut world, bar, false);
        assert_eq!(
            world.get::<TabIndicatorTween>(bar).unwrap().tween.value(),
            displayed
        );
        world.get_mut::<TabBar>(bar).unwrap().count = 0;
        selection_committed(&mut world, bar, true);
        assert!(!world.has::<TabIndicatorTween>(bar));
        assert_eq!(
            world.get::<TabBar>(bar).unwrap().indicator_offset,
            Fixed::ZERO
        );
        world.get_mut::<TabBar>(bar).unwrap().count = 3;
        selection_committed(&mut world, bar, true);
        assert_eq!(
            world.get::<TabBar>(bar).unwrap().indicator_offset,
            Fixed::ONE
        );
    }

    #[test]
    fn selection_change_starts_tween() {
        let mut world = World::default();
        let bar = make_bar(&mut world, 3);
        tab_pages_system(&mut world).unwrap();
        if let Some(tb) = world.get_mut::<TabBar>(bar) {
            tb.selected = 1;
        }
        tab_pages_system(&mut world).unwrap();
        assert!(world.get::<TabIndicatorTween>(bar).is_some());
    }

    #[test]
    fn content_visibility_tracks_selected() {
        let mut world = World::default();
        let bar = make_bar(&mut world, 3);
        let p0 = make_content(&mut world, bar, 0);
        let p1 = make_content(&mut world, bar, 1);
        let p2 = make_content(&mut world, bar, 2);

        tab_pages_system(&mut world).unwrap();
        assert!(
            world.get::<Hidden>(p0).is_none(),
            "selected=0 should show p0"
        );
        assert!(world.get::<Hidden>(p1).is_some());
        assert!(world.get::<Hidden>(p2).is_some());

        if let Some(tb) = world.get_mut::<TabBar>(bar) {
            tb.selected = 2;
        }
        tab_pages_system(&mut world).unwrap();
        assert!(world.get::<Hidden>(p0).is_some());
        assert!(world.get::<Hidden>(p1).is_some());
        assert!(world.get::<Hidden>(p2).is_none());
    }

    /// Switching tabs after a theme swap that happened while the
    /// destination tab was hidden must leave every descendant of the
    /// freshly-revealed tab Dirty, not only the tab content entity
    /// itself. Otherwise `OffscreenRender` (mirror, blur cache, ...)
    /// descendants keep their stale cached buffers.
    #[test]
    fn unhide_marks_whole_subtree_dirty() {
        use crate::ui::Children;

        let mut world = World::default();
        let bar = make_bar(&mut world, 2);
        let p0 = make_content(&mut world, bar, 0);
        let p1 = make_content(&mut world, bar, 1);
        // Give p1 a child so we can verify subtree-wide Dirty marking.
        let p1_child = world.spawn_empty();
        world.insert(p1_child, crate::ui::Parent(p1));
        world.insert(p1, Children(alloc::vec![p1_child]));

        // Initial selection = 0 → p1 + p1_child get Hidden.
        tab_pages_system(&mut world).unwrap();
        assert!(world.get::<Hidden>(p1).is_some());

        // Theme swap (or any global event) walks from a wider root.
        // `World::mark_subtree_dirty` skips Hidden, so neither p1 nor
        // p1_child receives Dirty here. Sanity-check that.
        world.mark_subtree_dirty(p1);
        assert!(world.get::<Dirty>(p1).is_none());
        assert!(world.get::<Dirty>(p1_child).is_none());

        // User switches to tab 1.
        if let Some(tb) = world.get_mut::<TabBar>(bar) {
            tb.selected = 1;
        }
        tab_pages_system(&mut world).unwrap();

        // After unhide both the tab content and its descendant must
        // be Dirty so a downstream `OffscreenRender` cache inside
        // misses on the next render.
        assert!(
            world.get::<Hidden>(p1).is_none(),
            "tab content should be unhidden"
        );
        assert!(
            world.get::<Dirty>(p1).is_some(),
            "tab content itself must be Dirty after unhide"
        );
        assert!(
            world.get::<Dirty>(p1_child).is_some(),
            "tab content's descendants must be Dirty after unhide so \
             cached offscreen buffers inside invalidate"
        );

        // p0 went the other way and should be Hidden + clean.
        assert!(world.get::<Hidden>(p0).is_some());
    }
}
