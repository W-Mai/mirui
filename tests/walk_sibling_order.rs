//! Rows of a reactive `walk` occupy the position where the `walk` is written.

use mirui::app::App;
use mirui::core::model::Model;
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::{Entity, World};
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Dimension, PhysicalRect};
use mirui::ui::{Children, Style};

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;
use tracking_allocator::tracked_allocations;

/// Direct children of `parent`, each identified by its authored pixel width.
fn widths(world: &World, parent: Entity) -> Vec<i32> {
    world.get::<Children>(parent).map_or_else(Vec::new, |c| {
        c.0.iter()
            .filter(|&&child| !mirui::__macro_support::is_exiting(world, child))
            .map(
                |&child| match world.get::<Style>(child).unwrap().layout.width {
                    Dimension::Px(value) => value.to_int(),
                    _ => -1,
                },
            )
            .collect()
    })
}

fn child(world: &World, parent: Entity, index: usize) -> Entity {
    world.get::<Children>(parent).unwrap().0[index]
}

type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn app() -> (TestApp, Entity) {
    let mut app = App::headless(320, 240);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    (app, root)
}

#[model]
struct State {
    #[observe]
    a: i32,
    #[observe]
    b: i32,
    #[observe]
    c: i32,
    #[observe]
    flag: bool,
    #[observe]
    kind: i32,
    #[observe]
    items: Vec<i32>,
}

#[model]
impl State {
    fn set(&mut self, a: i32, b: i32, c: i32) {
        self.a = a;
        self.b = b;
        self.c = c;
    }

    fn set_flag(&mut self, flag: bool) {
        self.flag = flag;
    }

    fn set_kind(&mut self, kind: i32) {
        self.kind = kind;
    }

    fn set_items(&mut self, items: Vec<i32>) {
        self.items = items;
    }
}

fn kind_value(kind: i32) -> Option<i32> {
    (kind > 0).then_some(kind)
}

fn state(app: &mut TestApp, a: i32) -> <State as Model>::Handle {
    app.add_model(State {
        a,
        b: 0,
        c: 0,
        flag: true,
        kind: 0,
        items: Vec::new(),
    })
    .finish()
}

fn apply(app: &mut TestApp, change: impl FnOnce()) {
    mirui::__macro_support::with_world_scope(&mut app.world, change);
    flush_signal_dirty(&mut app.world);
}

#[compose]
fn indexed(state: model!(State)) -> Entity {
    ui! {
        Column() {
            View(width: 100)
            walk $ 0..state.a() with n {
                View(width: n)
            }
            View(width: 200)
        }
    }
}

#[test]
fn indexed_rows_stay_between_their_written_siblings() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    let list = app.compose(root, indexed(model.clone()));
    for n in [0, 2, 4, 1, 0, 3, 3, 5] {
        apply(&mut app, || model.set(n, 0, 0));
        let mut expected = vec![100];
        expected.extend(0..n);
        expected.push(200);
        assert_eq!(widths(&app.world, list), expected, "count {n}");
    }
}

#[compose]
fn keyed(state: model!(State)) -> Entity {
    ui! {
        Column() {
            View(width: 100)
            walk ${ state.items() } with n by n {
                View(width: n)
            }
            View(width: 200)
        }
    }
}

#[test]
fn keyed_rows_stay_between_their_written_siblings() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    let list = app.compose(root, keyed(model.clone()));
    for rows in [
        vec![],
        vec![1, 2],
        vec![1, 2, 3, 4],
        vec![4, 2, 3, 1],
        vec![2],
        vec![],
        vec![5, 6],
        vec![6, 7, 5],
    ] {
        apply(&mut app, || model.set_items(rows.clone()));
        let mut expected = vec![100];
        expected.extend(&rows);
        expected.push(200);
        assert_eq!(widths(&app.world, list), expected, "rows {rows:?}");
    }
}

#[compose]
fn several(state: model!(State)) -> Entity {
    ui! {
        Column() {
            walk $ 0..state.a() with n {
                View(width: 10 + n)
            }
            walk ${ state.items() } with n by n {
                View(width: 20 + n)
            }
            View(width: 100)
            walk $ 0..state.c() with n {
                View(width: 30 + n)
                View(width: 40 + n)
            }
        }
    }
}

#[test]
fn walks_sharing_a_parent_keep_their_written_order() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    let list = app.compose(root, several(model.clone()));
    for (a, b, c) in [
        (0, vec![], 1),
        (0, vec![0, 1], 1),
        (2, vec![0, 1], 2),
        (0, vec![1, 0], 0),
        (1, vec![], 2),
        (3, vec![2, 3], 1),
        (0, vec![], 0),
        (1, vec![4], 1),
    ] {
        apply(&mut app, || {
            model.set_items(b.clone());
            model.set(a, 0, c);
        });
        let mut expected: Vec<i32> = (0..a).map(|n| 10 + n).collect();
        expected.extend(b.iter().map(|n| 20 + n));
        expected.push(100);
        expected.extend((0..c).flat_map(|n| [30 + n, 40 + n]));
        assert_eq!(widths(&app.world, list), expected, "{a} {b:?} {c}");
    }
}

#[compose]
fn in_static_flow(state: model!(State), flag: bool) -> Entity {
    ui! {
        Column() {
            if flag {
                View(width: 100)
                walk $ 0..state.a() with n {
                    View(width: n)
                }
            }
            match flag {
                true => {
                    walk $ 0..state.a() with n {
                        View(width: 10 + n)
                    }
                    View(width: 200)
                }
                false => {}
            }
            walk 0..2 with group {
                walk $ 0..state.a() with n {
                    View(width: 20 + group * 10 + n)
                }
                View(width: 300 + group)
            }
        }
    }
}

#[test]
fn walks_inside_static_control_flow_keep_their_written_order() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    let list = app.compose(root, in_static_flow(model.clone(), true));
    for n in [0, 2, 3, 1, 2] {
        apply(&mut app, || model.set(n, 0, 0));
        let mut expected = vec![100];
        expected.extend(0..n);
        expected.extend((0..n).map(|i| 10 + i));
        expected.push(200);
        for group in 0..2 {
            expected.extend((0..n).map(|i| 20 + group * 10 + i));
            expected.push(300 + group);
        }
        assert_eq!(widths(&app.world, list), expected, "count {n}");
    }
}

#[compose]
fn in_reactive_branches(state: model!(State)) -> Entity {
    ui! {
        Column() {
            if $ state.b() == 0 {
                View(width: 100) {
                    walk $ 0..state.a() with n {
                        View(width: n)
                    }
                    View(width: 101)
                }
            } else {
                View(width: 102)
            }
            match $ state.b() {
                0 => {
                    View(width: 200) {
                        walk $ 0..state.a() with n {
                            View(width: n)
                        }
                        View(width: 201)
                    }
                }
                _ => {}
            }
            View(width: 300)
        }
    }
}

#[test]
fn walks_under_reactive_branches_keep_their_written_order() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    let list = app.compose(root, in_reactive_branches(model.clone()));
    for (n, m) in [(2, 0), (3, 1), (4, 0), (1, 0), (2, 1), (3, 0)] {
        apply(&mut app, || model.set(n, m, 0));
        let mut expected: Vec<i32> = (0..n).collect();
        let mut first = expected.clone();
        first.push(101);
        expected.push(201);
        assert_eq!(widths(&app.world, child(&app.world, list, 0)), first);
        assert_eq!(widths(&app.world, child(&app.world, list, 2)), expected);
    }
}

#[compose]
fn beside_regions(state: model!(State)) -> Entity {
    ui! {
        Column() {
            match $ kind_value(state.kind()) {
                Some(value) => {
                    View(width: 500 + value)
                }
                None => {}
            }
            walk $ 0..state.a() with n {
                View(width: n)
            }
            if $ state.flag() {
                View(width: 100)
            }
            match $ kind_value(state.kind()) {
                Some(value) => {
                    View(width: 600 + value)
                    View(width: 700 + value)
                }
                None => {}
            }
            View(width: 200)
        }
    }
}

#[test]
fn walks_and_rebuilt_match_arms_keep_their_written_order() {
    let (mut app, root) = app();
    let model = state(&mut app, 0);
    apply(&mut app, || model.set_flag(false));
    let list = app.compose(root, beside_regions(model.clone()));
    for (n, s, k) in [
        (2, false, None),
        (3, true, None),
        (3, true, Some(1)),
        (4, false, Some(2)),
        (0, true, None),
        (0, true, Some(3)),
        (2, true, Some(3)),
        (1, true, None),
        (2, true, Some(4)),
    ] {
        apply(&mut app, || {
            model.set(n, 0, 0);
            model.set_flag(s);
            model.set_kind(k.unwrap_or(0));
        });
        let mut expected = Vec::new();
        expected.extend(k.map(|v| 500 + v));
        expected.extend(0..n);
        expected.push(100);
        if let Some(v) = k {
            expected.extend([600 + v, 700 + v]);
        }
        expected.push(200);
        assert_eq!(widths(&app.world, list), expected, "{n} {s} {k:?}");
    }
}

#[compose]
fn rows_with_branches(state: model!(State)) -> Entity {
    ui! {
        Column() {
            walk $ 0..state.a() with n {
                View(width: 10 + n)
                if $ state.flag() {
                    View(width: 20 + n)
                } else {
                    View(width: 30 + n)
                }
            }
            View(width: 100)
        }
    }
}

#[test]
fn compound_rows_with_cached_branches_stay_together() {
    let (mut app, root) = app();
    let model = state(&mut app, 1);
    let list = app.compose(root, rows_with_branches(model.clone()));
    for (n, s) in [
        (2, true),
        (3, false),
        (1, true),
        (3, true),
        (0, false),
        (2, false),
    ] {
        apply(&mut app, || {
            model.set(n, 0, 0);
            model.set_flag(s);
        });
        let mut expected: Vec<i32> = (0..n).flat_map(|i| [10 + i, 20 + i, 30 + i]).collect();
        expected.push(100);
        assert_eq!(widths(&app.world, list), expected, "{n} {s}");
    }
}

#[compose]
fn nested(state: model!(State)) -> Entity {
    ui! {
        Column() {
            walk $ 0..state.a() with group {
                View(width: 10 + group) {
                    View(width: 100)
                    walk $ 0..state.b() with n {
                        View(width: 20 + group * 10 + n)
                    }
                    View(width: 200)
                }
            }
            View(width: 300)
        }
    }
}

#[test]
fn nested_walks_keep_their_written_order() {
    let (mut app, root) = app();
    let model = state(&mut app, 1);
    let list = app.compose(root, nested(model.clone()));
    for (a, b) in [(1, 2), (3, 2), (3, 4), (2, 1), (4, 3), (0, 3), (2, 2)] {
        apply(&mut app, || model.set(a, b, 0));
        let mut expected: Vec<i32> = (0..a).map(|g| 10 + g).collect();
        expected.push(300);
        assert_eq!(widths(&app.world, list), expected, "{a} {b}");
        for group in 0..a {
            let mut rows = vec![100];
            rows.extend((0..b).map(|n| 20 + group * 10 + n));
            rows.push(200);
            let row = child(&app.world, list, group as usize);
            assert_eq!(widths(&app.world, row), rows, "{a} {b} group {group}");
        }
    }
}

#[compose]
fn trailing(state: model!(State)) {
    ui! {
        walk $ 0..state.a() with n {
            View(width: n)
        }
    };
}

#[compose]
fn sibling() -> Entity {
    ui! { View(width: 100) }
}

#[test]
fn children_composed_later_follow_the_walk() {
    let (mut app, root) = app();
    let model = state(&mut app, 1);
    let list = root;
    app.compose(list, trailing(model.clone()));
    app.compose(list, sibling());
    for n in [3, 0, 2] {
        apply(&mut app, || model.set(n, 0, 0));
        let mut expected: Vec<i32> = (0..n).collect();
        expected.push(100);
        assert_eq!(widths(&app.world, list), expected, "count {n}");
    }
}

const EXIT: mirui::anim::Presence =
    mirui::anim::Transition::tween(80, &mirui::anim::ease::LINEAR).slide_px(20, 0);

#[compose]
fn exiting(state: model!(State)) -> Entity {
    ui! {
        Column() {
            if $ state.flag() {
                View(width: 100, exit: EXIT)
            }
            walk $ 0..state.a() with n {
                View(width: n, exit: EXIT)
            }
            View(width: 200)
        }
    }
}

#[test]
fn exit_transitions_do_not_move_written_siblings() {
    let (mut app, root) = app();
    let model = state(&mut app, 3);
    let list = app.compose(root, exiting(model.clone()));
    apply(&mut app, || model.set_flag(false));
    apply(&mut app, || model.set(1, 0, 0));
    apply(&mut app, || {
        model.set(3, 0, 0);
        model.set_flag(true);
    });
    assert_eq!(widths(&app.world, list), [100, 0, 1, 2, 200]);
}

#[compose]
fn steady(
    pulse: mirui::core::reactive::Signal<u8>,
    count: mirui::core::reactive::Signal<u8>,
) -> Entity {
    ui! {
        Column() {
            walk ${ if pulse.get() % 2 == 0 { [1, 2, 3] } else { [3, 1, 2] } } with n by n {
                View(width: n)
            }
            View(width: 100)
            walk $ 0..usize::from(count.get().min(1)) + 2 with n {
                View(width: 10 + n as i32)
            }
            View(width: 200)
        }
    }
}

#[test]
fn warmed_updates_and_reorders_do_not_allocate() {
    let (mut app, root) = app();
    let pulse = mirui::core::reactive::Signal::new(0_u8);
    let count = mirui::core::reactive::Signal::new(0_u8);
    let list = app.compose(root, steady(pulse.clone(), count.clone()));
    for value in 1..=4 {
        pulse.set(value);
        count.set(value);
        flush_signal_dirty(&mut app.world);
    }
    let allocations = tracked_allocations(|| {
        for value in 5..=20 {
            pulse.set(value);
            count.set(value);
            flush_signal_dirty(&mut app.world);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(widths(&app.world, list), [1, 2, 3, 100, 10, 11, 12, 200]);
}
