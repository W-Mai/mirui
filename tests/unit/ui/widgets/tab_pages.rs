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
