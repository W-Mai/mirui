extern crate std;

use super::*;
use crate::input::event::scroll::{ScrollBounds, ScrollOffset};
use crate::prelude::*;
use crate::surface::FramebufferAccess;
use crate::ui::layout::Position;
use crate::ui::widgets::Text;
use crate::ui::{ComputedRect, RespectSafeArea};
use std::cell::Cell;
use std::rc::Rc;

std::thread_local! {
    static SOLVES: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static PREPARATIONS: Cell<usize> = const { Cell::new(0) };
    static INPUT_VISITS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static TEXT_PREPARATIONS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

pub(super) fn record_text_preparation(intrinsic: bool) {
    TEXT_PREPARATIONS.with(|counts| {
        let (a, b) = counts.get();
        counts.set((a + usize::from(intrinsic), b + usize::from(!intrinsic)));
    });
}

pub(super) fn record_input_visit(text: bool) {
    INPUT_VISITS.with(|visits| {
        let (a, b) = visits.get();
        visits.set((a + usize::from(!text), b + usize::from(text)));
    });
}

pub(super) fn record_preparation() {
    PREPARATIONS.with(|count| count.set(count.get() + 1));
}

pub(super) fn record_solve(local: bool) {
    SOLVES.with(|counts| {
        let (a, b) = counts.get();
        counts.set((a + usize::from(local), b + usize::from(!local)));
    });
}

fn counts() -> (usize, usize) {
    SOLVES.with(|counts| counts.replace((0, 0)))
}

#[derive(Default)]
struct PreparedProbe;

struct PreparedRequest {
    target: Entity,
    change: Option<crate::ui::property::PropertyChange>,
}

impl crate::ui::prepared_layout::LayoutParticipant for PreparedProbe {
    fn active(world: &World) -> bool {
        world.resource::<PreparedRequest>().is_some()
    }
    fn prepare(&mut self, _: &World, _: &[Entity]) -> bool {
        false
    }
    fn has_geometry(&self) -> bool {
        false
    }
    fn needs_geometry(&self, _: Entity) -> bool {
        false
    }
    fn invalidate(&mut self) {}
    fn reconcile(
        &mut self,
        world: &mut World,
        _: &mut crate::ui::prepared_layout::PreparedLayout<'_>,
    ) -> Result<crate::ui::property::PropertyChange, crate::ui::render_system::TextLayoutFailure>
    {
        use crate::ui::property::{PropertyChange, apply_to_world, prop};
        let request = world.resource_mut::<PreparedRequest>().unwrap();
        let target = request.target;
        Ok(match request.change.take() {
            Some(PropertyChange::Visual) => apply_to_world::<prop::BackgroundColor>(
                world,
                target,
                Color::rgb(0, 120, 200).into(),
            ),
            Some(PropertyChange::Transform) => apply_to_world::<prop::Transform>(
                world,
                target,
                Transform::translate(3.into(), 2.into()),
            ),
            Some(PropertyChange::Layout) => {
                apply_to_world::<prop::Width>(world, target, Dimension::px(24))
            }
            _ => PropertyChange::Unchanged,
        })
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[test]
fn prepared_participants_settle_visual_changes_without_layout_or_text_work() {
    use crate::ui::property::PropertyChange;
    let mut app = App::headless(80, 60);
    app.with_widget(
        crate::ui::View::systems_only("PreparedProbe", &[]).with_prepared_layout::<PreparedProbe>(),
    );
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (id: "probe", width: 20, height: 20) {
                Text ("prepared")
            }
        };
    });
    let target = app.world.find_by_id("probe").unwrap();
    app.world.insert_resource(PreparedRequest {
        target,
        change: None,
    });
    app.render().unwrap();
    for change in [
        PropertyChange::Visual,
        PropertyChange::Transform,
        PropertyChange::Layout,
    ] {
        counts();
        TEXT_PREPARATIONS.with(|value| value.set((0, 0)));
        app.world.resource_mut::<PreparedRequest>().unwrap().change = Some(change);
        app.world.invalidate_visual(target);
        prepare_input_geometry(&mut app.world, root, &Viewport::new(80, 60, Fixed::ONE)).unwrap();
        let solves = counts();
        if change == PropertyChange::Layout {
            assert!(solves.0 + solves.1 > 0);
            assert_eq!(app.world.get::<ComputedRect>(target).unwrap().0.w, 24);
        } else {
            assert_eq!(solves, (0, 0));
            assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));
        }
    }
    app.world.remove_resource::<PreparedRequest>();
    let mut snapshot = app.world.take_resource_box::<LayoutSnapshot>().unwrap();
    snapshot.prepare_geometry_plan(&mut app.world);
    assert!(
        snapshot
            .layout_participants
            .state::<PreparedProbe>()
            .is_none()
    );
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..16 {
                snapshot.prepare_geometry_plan(&mut app.world);
            }
        }),
        0
    );
    app.world.put_resource_box(snapshot);
}

#[test]
fn programmatic_scroll_motion_and_its_idle_state_skip_layout_and_text_preparation() {
    use crate::input::event::scroll::ScrollConfig;
    let mut app = App::headless(80, 60);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (id: "scroller", height: 30, width: 60, clip_children: true) [
                ScrollOffset::default(),
                ScrollConfig::default().with_transition(crate::anim::SNAPPY),
            ] {
                View (height: 60, shrink: 0.0)
                Text ("target", id: "destination", height: 20, shrink: 0.0)
                View (height: 50, shrink: 0.0)
            }
        };
    });
    app.render().unwrap();
    let container = app.world.find_by_id("scroller").unwrap();
    let target = app.world.find_by_id("destination").unwrap();
    let mut queue =
        crate::ecs::commands::CommandQueue::bounded(CommandCapacity::new().scroll_to(1)).unwrap();
    let mut batch = queue.begin();
    batch.commands().scroll_to(container, target);
    batch.finish(&mut app.world).unwrap();
    app.render_dirty().unwrap();
    counts();
    TEXT_PREPARATIONS.with(|count| count.set((0, 0)));
    app.world.insert_resource(crate::ecs::DeltaTimeMs(16));
    for _ in 0..100 {
        app.systems.run_all(&mut app.world).unwrap();
        app.render_dirty().unwrap();
    }
    assert_eq!(counts(), (0, 0));
    assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));
    assert_eq!(
        crate::ui::view::ViewRegistry::prepared_layout_count(&app.world),
        0
    );
    PREPARATIONS.with(|count| count.set(0));
    app.world.invalidate_visual(target);
    app.render_dirty().unwrap();
    assert_eq!(PREPARATIONS.with(Cell::get), 0);
}

#[test]
fn local_scope_preserves_geometry_hits_scroll_events_and_dirty_pixels() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    let calls = Rc::new(Cell::new(0));
    let observed = calls.clone();
    app.compose(root, |cx| {
        ui! {
            View (
                id: "parent",
                width: 100,
                height: 70,
                padding: Padding::all(7),
                clip_children: true
            ) [
                ScrollOffset::default(),
            ] {
                View (
                    id: "leaf",
                    width: 20,
                    height: 10,
                    position: Position::Absolute,
                    left: 5,
                    top: 6,
                    bg_color: Color::rgb(180, 20, 10)
                ) on Tap { } on SizeChanged { observed.set(observed.get() + 1); }
                View (id: "sibling", width: 10, height: 10, bg_color: Color::rgb(0, 30, 180))
            }
        };
    });
    app.render().unwrap();
    let leaf = app.world.find_by_id("leaf").unwrap();
    let parent = app.world.find_by_id("parent").unwrap();
    let sibling = app.world.find_by_id("sibling").unwrap();
    let sibling_rect = app.world.get::<ComputedRect>(sibling).unwrap().0;
    counts();
    for (width, top) in [(30, 8), (35, 82), (45, 12)] {
        let calls_before = calls.get();
        PREPARATIONS.with(|count| count.set(0));
        let style = app.world.get_mut::<Style>(leaf).unwrap();
        style.layout.width = Dimension::px(width);
        style.layout.top = Dimension::px(top);
        app.render_dirty().unwrap();
        assert!(PREPARATIONS.with(|count| count.get()) > 0);
        assert!(
            counts().0 > 0,
            "the common render path must actually admit a leaf solve"
        );
        assert_eq!(calls.get(), calls_before + 1);
        let rect = app.world.get::<ComputedRect>(leaf).unwrap().0;
        assert_eq!(rect, Rect::new(5, top, width, 10));
        assert_eq!(
            app.world.get::<ComputedRect>(sibling).unwrap().0,
            sibling_rect
        );
        let bounds = *app.world.get::<ScrollBounds>(parent).unwrap();
        let hit = crate::input::event::hit_test::hit_test(
            &app.world,
            root,
            6.into(),
            (top + 1).into(),
            120,
            90,
        );
        if top < 60 {
            assert_eq!(hit, Some(leaf));
        }
        let dirty = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(app.world.get::<ComputedRect>(leaf).unwrap().0, rect);
        assert_eq!(*app.world.get::<ScrollBounds>(parent).unwrap(), bounds);
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            dirty
        );
        assert_eq!(
            calls.get(),
            calls_before + 1,
            "full publication must agree on size"
        );
        counts();
    }
}

#[test]
fn structural_viewport_pending_and_flex_changes_force_complete_solves() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (id: "leaf", width: 20, height: 10, position: Position::Absolute)
        }
    });
    app.render().unwrap();
    let leaf = app.world.find_by_id("leaf").unwrap();
    for case in 0..7 {
        counts();
        let style = app.world.get_mut::<Style>(leaf).unwrap();
        style.layout.width = Dimension::px(21 + case);
        match case {
            0 => {
                app.world
                    .resource_mut::<LayoutSnapshot>()
                    .unwrap()
                    .bindings_pending = true;
            }
            1 => {
                app.world.resource_mut::<LayoutSnapshot>().unwrap().valid = false;
            }
            2 => {
                app.world.get_mut::<Style>(root).unwrap().layout.padding = Padding::all(3);
            }
            3 => {
                app.world.get_mut::<Style>(leaf).unwrap().layout.position = Position::Flex;
            }
            4 => {
                app.world.get_mut::<Style>(leaf).unwrap().layout.position = Position::Absolute;
            }
            5 => {
                app.world.insert(leaf, RespectSafeArea::default());
                app.world
                    .insert_resource(crate::surface::SafeAreaSignal::new(
                        crate::surface::SafeAreaInsets::default(),
                    ));
                app.compose(leaf, |cx| {
                    ui! {
                        View (width: 2, height: 2)
                    };
                });
            }
            _ => {
                app.world
                    .resource_mut::<LayoutSnapshot>()
                    .unwrap()
                    .logical_w = 119;
            }
        }
        app.render_dirty().unwrap();
        let (local, full) = counts();
        assert_eq!(local, 0, "case {case}");
        assert!(full > 0, "case {case}");
    }
}

#[test]
fn constrained_text_keeps_the_complete_second_solve() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Text (
                "ab cd ef gh",
                id: "text",
                width: 100,
                height: Dimension::Content,
                position: Position::Absolute,
                font_size: 8
            )
        };
    });
    app.render().unwrap();
    let text = app.world.find_by_id("text").unwrap();
    counts();
    app.world.get_mut::<Style>(text).unwrap().layout.width = Dimension::px(16);
    app.render_dirty().unwrap();
    let (local, full) = counts();
    assert!(local > 0);
    assert!(
        full > 0,
        "constrained intrinsic changes require a complete solve"
    );
    let rect = app.world.get::<ComputedRect>(text).unwrap().0;
    assert!(rect.h > Fixed::from_int(8));
    let handle = *app
        .world
        .get::<crate::text::TextLayoutHandle>(text)
        .unwrap();
    let lines = app
        .world
        .resource::<Outputs<TextGeometry>>()
        .unwrap()
        .storage()
        .layouts
        .get(handle)
        .unwrap()
        .lines()
        .len();
    let pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(app.world.get::<ComputedRect>(text).unwrap().0, rect);
    let handle = *app
        .world
        .get::<crate::text::TextLayoutHandle>(text)
        .unwrap();
    assert_eq!(
        app.world
            .resource::<Outputs<TextGeometry>>()
            .unwrap()
            .storage()
            .layouts
            .get(handle)
            .unwrap()
            .lines()
            .len(),
        lines
    );
    assert_eq!(
        app.backend.framebuffer().read_pixels().unwrap().bytes(),
        pixels
    );
}

#[test]
fn content_box_changes_keep_follower_publication() {
    use crate::ui::widgets::FollowBounds;

    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                View (
                    id: "source",
                    width: 40,
                    height: 30,
                    position: Position::Absolute,
                    left: 5,
                    top: 6,
                    bg_color: Color::rgb(30, 40, 100)
                ) [
                    RespectSafeArea::default(),
                ]
                View (id: "follower", border_width: 1, border_color: Color::rgb(0, 180, 20)) [
                    FollowBounds::new(id("source")).with_content(true),
                ]
            }
        };
    });
    app.render().unwrap();
    let source = app.world.find_by_id("source").unwrap();
    let follower = app.world.find_by_id("follower").unwrap();
    for left in [3, 7, 1] {
        counts();
        let style = app.world.get_mut::<Style>(source).unwrap();
        style.layout.left = Dimension::px(5 + left);
        style.layout.padding.left = Dimension::px(left);
        app.render_dirty().unwrap();
        assert!(counts().0 > 0);
        let rect = app.world.get::<ComputedRect>(follower).unwrap().0;
        assert_eq!(rect, Rect::new(5 + left * 2, 6, 40 - left, 30));
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(app.world.get::<ComputedRect>(follower).unwrap().0, rect);
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels
        );
    }
}

#[test]
fn effective_safe_area_inputs_match_complete_layout() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.world.remove::<RespectSafeArea>(root);
    app.compose(root, |cx| {
        ui! {
            View (id: "leaf", width: 40, height: 30, position: Position::Absolute) [
                RespectSafeArea::default(),
            ]
        }
    });
    app.render().unwrap();
    let leaf = app.world.find_by_id("leaf").unwrap();
    counts();
    app.world
        .resource::<crate::surface::SafeAreaSignal>()
        .unwrap()
        .publish(crate::surface::SafeAreaInsets {
            left: 7.into(),
            ..Default::default()
        });
    let viewport = Viewport::new(120, 90, Fixed::ONE);
    try_update_layout(&mut app.world, root, &viewport).unwrap();
    assert!(counts().0 > 0);
    let snapshot = app.world.resource::<LayoutSnapshot>().unwrap();
    let styles = crate::ui::layout::LayoutStyleReader::new(&app.world);
    let pad = styles.style(leaf).padding;
    let insets = styles.insets(leaf);
    let content = snapshot
        .layout_tree
        .children(crate::ui::layout::SnapshotTree::ROOT)[0]
        .content_rect(pad, insets);
    assert_eq!(content, Rect::new(7, 0, 33, 30));
    let rect = app.world.get::<ComputedRect>(leaf).unwrap().0;
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    try_update_layout(&mut app.world, root, &viewport).unwrap();
    assert_eq!(app.world.get::<ComputedRect>(leaf).unwrap().0, rect);
    let styles = crate::ui::layout::LayoutStyleReader::new(&app.world);
    let pad = styles.style(leaf).padding;
    let insets = styles.insets(leaf);
    assert_eq!(
        app.world
            .resource::<LayoutSnapshot>()
            .unwrap()
            .layout_tree
            .children(crate::ui::layout::SnapshotTree::ROOT)[0]
            .content_rect(pad, insets),
        content
    );
}

#[test]
fn incremental_leaf_prepares_only_its_inputs_and_keeps_untouched_text_alive() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                Text ("unchanged", id: "label", width: 100, height: 10, font_size: 8)
                View (
                    id: "leaf",
                    width: 12,
                    height: 10,
                    position: Position::Absolute,
                    bg_color: Color::rgb(200, 20, 40)
                )
                walk 0..32 with _slot {
                    View (width: 1, height: 1)
                }
            }
        }
    });
    app.render().unwrap();
    let leaf = app.world.find_by_id("leaf").unwrap();
    let label = app.world.find_by_id("label").unwrap();
    let handle = *app
        .world
        .get::<crate::text::TextLayoutHandle>(label)
        .unwrap();
    for x in 1..12 {
        INPUT_VISITS.with(|visits| visits.set((0, 0)));
        app.world.get_mut::<Style>(leaf).unwrap().layout.left = Dimension::px(x);
        assert_eq!(
            crate::test_support::tracked_allocations(|| app.render_dirty().unwrap()),
            0
        );
        assert_eq!(INPUT_VISITS.with(|visits| visits.get()), (1, 1));
        assert_eq!(
            app.world.get::<crate::text::TextLayoutHandle>(label),
            Some(&handle)
        );
        assert!(
            app.world
                .resource::<Outputs<TextGeometry>>()
                .unwrap()
                .storage()
                .layouts
                .get(handle)
                .is_some()
        );
    }
    for x in [18, 19, 20] {
        app.world.get_mut::<Style>(leaf).unwrap().layout.left = Dimension::px(x);
        app.dirty_regions().unwrap();
    }
    app.world.get_mut::<Style>(leaf).unwrap().layout.left = Dimension::px(21);
    app.render_dirty().unwrap();
    let pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(
        app.backend.framebuffer().read_pixels().unwrap().bytes(),
        pixels
    );

    for change in 0..4 {
        app.world.get_mut::<Style>(leaf).unwrap().layout.left = Dimension::px(14 + change);
        match change {
            0 => {
                app.world
                    .get_mut::<Text>(label)
                    .unwrap()
                    .set_content("updated");
            }
            1 => {
                app.set_fonts(crate::render::font::default_font_manager());
            }
            2 => {
                app.set_text_layout_limits(crate::text::TextLayoutLimits::HOST)
                    .unwrap();
            }
            _ => {
                app.handle_memory_warning();
            }
        }
        PREPARATIONS.with(|count| count.set(0));
        app.render_dirty().unwrap();
        assert_eq!(PREPARATIONS.with(|count| count.get()), 0, "change {change}");
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels
        );
    }
}

#[test]
fn local_absolute_label_recycles_only_its_own_text_storage() {
    use crate::text::{TextLayoutCapacity, TextLayoutHandle, WorkspaceCapacity};
    let mut app = App::headless(96, 40);
    app.require_text_layout_capacity(TextLayoutCapacity {
        layout_slots: 3,
        measurements: 3,
        lines: 3,
        runs: 3,
        glyphs: 12,
        carets: 15,
        workspace: WorkspaceCapacity {
            runs: 2,
            glyphs: 4,
            scratch_glyphs: 4,
            lines: 1,
        },
    })
    .unwrap();
    let root = app.spawn_root().id();
    // A size observer rules out the paint-only shortcut. Exercise the
    // single absolute leaf path used by resizable panels.
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                Text (
                    "100",
                    id: "value",
                    position: Position::Absolute,
                    left: 48,
                    width: 40,
                    height: 16,
                    font_size: 8
                )
                Text ("BPM", id: "unit", width: 32, height: 16, font_size: 8)
            } on SizeChanged { }
        };
    });
    app.render().unwrap();
    let value = app.find_by_id("value").unwrap();
    let unit = app.find_by_id("unit").unwrap();
    let stable = *app.world.get::<TextLayoutHandle>(unit).unwrap();
    for label in ["101", "102", "103", "104", "105", "106"] {
        app.world.get_mut::<Text>(value).unwrap().set_content(label);
        PREPARATIONS.with(|count| count.set(0));
        let allocations = crate::test_support::tracked_allocations(|| app.render_dirty().unwrap());
        assert_eq!(allocations, 0);
        assert!(PREPARATIONS.with(Cell::get) > 0);
        assert_eq!(app.world.get::<TextLayoutHandle>(unit), Some(&stable));
        let storage = app
            .world
            .resource::<Outputs<TextGeometry>>()
            .unwrap()
            .storage();
        assert_eq!(storage.layouts.get(stable).unwrap().glyphs().len(), 3);
    }
    let pixels = app.backend.pixels().to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(app.backend.pixels(), pixels);
}

#[test]
fn parked_dirty_nodes_do_not_block_active_leaf_preparation() {
    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                View (id: "parked", width: 40, height: 30) {
                    View (id: "parked-leaf", width: 8, height: 8)
                }
                View (id: "active-leaf", width: 12, height: 10, position: Position::Absolute)
            }
        }
    });
    let parked_root = app.world.find_by_id("parked").unwrap();
    app.world.insert(
        parked_root,
        crate::ui::branch::CachedBranchVisibility { selected: false },
    );
    app.render().unwrap();
    let parked = app.world.find_by_id("parked-leaf").unwrap();
    let active = app.world.find_by_id("active-leaf").unwrap();
    app.world.insert(parked, crate::ui::dirty::Dirty);
    INPUT_VISITS.with(|visits| visits.set((0, 0)));
    PREPARATIONS.with(|count| count.set(0));
    app.world.get_mut::<Style>(active).unwrap().layout.left = Dimension::px(7);
    app.render_dirty().unwrap();
    assert_eq!(INPUT_VISITS.with(|visits| visits.get()), (1, 1));
    assert_eq!(PREPARATIONS.with(|count| count.get()), 1);
    assert!(app.world.has::<crate::ui::dirty::Dirty>(parked));
}

#[test]
fn incremental_text_inputs_reuse_arenas_and_reflow_at_changed_width() {
    use crate::ui::property::{apply_to_world, prop};

    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (
                id: "panel",
                width: 140,
                height: 100,
                direction: FlexDirection::Column,
                font_size: 8
            ) {
                Text (
                    "one two three four five six seven eight",
                    id: "label",
                    width: 100
                )
                View (id: "moving", width: 10, height: 5, bg_color: Color::rgb(100, 20, 30))
            }
        };
    });
    app.render().unwrap();
    let panel = app.world.find_by_id("panel").unwrap();
    let label = app.world.find_by_id("label").unwrap();
    let moving = app.world.find_by_id("moving").unwrap();
    for height in 6..12 {
        TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
        app.world.get_mut::<Style>(moving).unwrap().layout.height = Dimension::px(height);
        app.render_dirty().unwrap();
        assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));
    }
    let label_layout = *app
        .world
        .get::<crate::text::TextLayoutHandle>(label)
        .unwrap();
    for height in 28..34 {
        TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
        apply_to_world::<prop::Height>(&mut app.world, label, Dimension::px(height));
        app.render_dirty().unwrap();
        assert_eq!(app.world.get::<ComputedRect>(label).unwrap().0.h, height);
        assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));
        assert_eq!(
            app.world.get::<crate::text::TextLayoutHandle>(label),
            Some(&label_layout)
        );
    }
    let resident = app
        .world
        .resource::<Outputs<TextGeometry>>()
        .unwrap()
        .storage()
        .layouts
        .resident_bytes();
    app.world.get_mut::<Style>(moving).unwrap().layout.height = Dimension::px(12);
    let allocations = crate::test_support::tracked_allocations(|| app.render_dirty().unwrap());
    assert_eq!(allocations, 0);
    assert_eq!(
        app.world
            .resource::<Outputs<TextGeometry>>()
            .unwrap()
            .storage()
            .layouts
            .resident_bytes(),
        resident
    );

    for width in [60, 130, 75] {
        // A parent constraint can change a clean child's final width.
        app.world.get_mut::<Style>(label).unwrap().layout.width = Dimension::Percent(Fixed::ONE);
        app.render_dirty().unwrap();
        TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
        app.world.get_mut::<Style>(panel).unwrap().layout.width = Dimension::px(width);
        app.render_dirty().unwrap();
        let (measure, layout) = TEXT_PREPARATIONS.with(Cell::get);
        assert_eq!(measure, 0);
        assert_eq!(layout, 1);
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels
        );
    }

    for change in 0..6 {
        apply_to_world::<prop::Height>(&mut app.world, label, Dimension::px(34 + change));
        match change {
            0 => {
                app.dirty_regions().unwrap();
                app.world
                    .get_mut::<Text>(label)
                    .unwrap()
                    .set_content("changed words");
            }
            1 => {
                app.set_fonts(crate::render::font::default_font_manager());
            }
            2 => {
                app.handle_memory_warning();
            }
            3 => {
                app.world.get_mut::<Style>(panel).unwrap().set_font_size(12);
            }
            4 => {
                apply_to_world::<prop::FontSize>(&mut app.world, panel, 16.into());
            }
            _ => {
                apply_to_world::<prop::Paragraph>(
                    &mut app.world,
                    label,
                    crate::ui::widgets::ParagraphStyle::label(),
                );
            }
        }
        TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
        app.render_dirty().unwrap();
        let (measure, layout) = TEXT_PREPARATIONS.with(Cell::get);
        assert!(
            measure > 0 && layout > 0,
            "change {change}: {measure}, {layout}"
        );
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels
        );
    }
}

#[test]
fn retained_inputs_check_provider_revision_without_manager_replacement() {
    use crate::render::font::{Font, FontFaceId, FontMetrics, FontProvider, GlyphId, RasterGlyph};
    struct ChangingFont {
        base: Font,
        revision: Rc<Cell<u64>>,
    }
    impl FontProvider for ChangingFont {
        fn face_id(&self) -> FontFaceId {
            self.base.face_id()
        }
        fn revision(&self) -> u64 {
            self.revision.get()
        }
        fn map_char(&self, ch: char) -> Option<GlyphId> {
            self.base.map_char(ch)
        }
        fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed> {
            self.base.glyph_advance(glyph, ppem)
        }
        fn raster(&self, glyph: GlyphId, layout: u16, output: u16) -> Option<RasterGlyph<'_>> {
            self.base.raster_for_output(glyph, layout, output)
        }
        fn metrics(&self, ppem: u16) -> FontMetrics {
            let mut metrics = self.base.metrics(ppem);
            metrics.line_height += Fixed::from_int(self.revision.get() as i32);
            metrics
        }
    }
    let revision = Rc::new(Cell::new(0));
    let base = Font::default();
    let font = Font::from_provider(
        base.family.clone(),
        base.size,
        Rc::new(ChangingFont {
            base,
            revision: revision.clone(),
        }),
    );
    let fonts = crate::render::font::FontManager::new(crate::core::cache::MaxSize::Unbound, font);
    let mut app = App::headless(120, 90);
    app.set_fonts(fonts);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (direction: FlexDirection::Column) {
                Text ("words", id: "label")
                View (id: "leaf", width: 5, height: 5)
            }
        };
    });
    app.render().unwrap();
    let leaf = app.world.find_by_id("leaf").unwrap();
    let label = app.world.find_by_id("label").unwrap();
    let old = app.world.get::<ComputedRect>(label).unwrap().0.h;
    revision.set(3);
    TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
    app.world.get_mut::<Style>(leaf).unwrap().layout.height = Dimension::px(6);
    app.render_dirty().unwrap();
    assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (1, 1));
    assert!(app.world.get::<ComputedRect>(label).unwrap().0.h > old);
}

#[test]
fn clean_wrapped_text_does_not_trigger_redundant_second_layout_pass() {
    use crate::ui::property::{apply_to_world, prop};

    let mut app = App::headless(120, 90);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (id: "panel", width: 24, height: 80) {
                Text ("ab cd", id: "wrapped")
                View (id: "sibling", width: 10, height: 10)
                View (
                    id: "badge",
                    position: Position::Absolute,
                    left: 2,
                    top: 2,
                    width: 4,
                    height: 4
                )
            }
        };
    });
    app.render().unwrap();
    let wrapped = app.world.find_by_id("wrapped").unwrap();
    let sibling = app.world.find_by_id("sibling").unwrap();
    let badge = app.world.find_by_id("badge").unwrap();
    let panel = app.world.find_by_id("panel").unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(wrapped).unwrap().0,
        Rect::new(0, 0, 24, 16)
    );

    // 1. Moving an unrelated absolute leaf keeps the local-solve path with 0 full solves.
    counts();
    TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
    apply_to_world::<prop::Left>(&mut app.world, badge, Dimension::px(6));
    app.render_dirty().unwrap();
    assert_eq!(counts(), (1, 0));
    assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));

    // 2. Changing an unrelated flex sibling settles in a single full pass (no redundant Pass 2).
    counts();
    TEXT_PREPARATIONS.with(|counts| counts.set((0, 0)));
    apply_to_world::<prop::Height>(&mut app.world, sibling, Dimension::px(14));
    app.render_dirty().unwrap();
    assert_eq!(counts(), (0, 1));
    assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));
    assert_eq!(
        app.world.get::<ComputedRect>(wrapped).unwrap().0,
        Rect::new(0, 0, 24, 16)
    );

    // 3. Widening the parent unwraps the text cleanly back to 1 line and shrinks height to 8.
    apply_to_world::<prop::Width>(&mut app.world, panel, Dimension::px(64));
    app.render_dirty().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(wrapped).unwrap().0,
        Rect::new(0, 0, 40, 8)
    );
}

#[test]
fn resizing_text_inside_fixed_box_badge_stays_local_and_matches_full_render() {
    let mut app = App::headless(120, 60);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(4), gap: 4) {
                View (
                    id: "badge",
                    width: 64,
                    height: 20,
                    bg_color: Color::rgb(30, 90, 200),
                    justify: JustifyContent::Center,
                    align: AlignItems::Center
                ) {
                    Text (
                        "000",
                        id: "counter",
                        font_size: 8,
                        text_color: Color::rgb(255, 255, 255),
                        paragraph: crate::ui::widgets::ParagraphStyle::label()
                    )
                }
                View (
                    id: "wrap_box",
                    width: 48,
                    height: 36,
                    bg_color: Color::rgb(40, 40, 60),
                    align: AlignItems::Center
                ) {
                    Text (
                        "one",
                        id: "wrap_label",
                        width: 40,
                        font_size: 8,
                        text_color: Color::rgb(240, 240, 240)
                    )
                }
                walk 0..16usize with _i {
                    View (width: 8, height: 2)
                }
            }
        };
    });
    app.render().unwrap();
    let counter = app.world.find_by_id("counter").unwrap();
    let wrap_label = app.world.find_by_id("wrap_label").unwrap();

    // 1. Auto-width centered badge grows and shrinks across multiple frames with 0 full-tree solves
    //    and zero stale pixels on shrink.
    for sample in ["1", "8888", "7", "12345", "00"] {
        counts();
        app.world
            .get_mut::<Text>(counter)
            .unwrap()
            .set_content(sample);
        app.render_dirty().unwrap();
        assert_eq!(
            counts(),
            (0, 0),
            "fixed-box badge text resize `{sample}` must stay on local PaintOnly path"
        );
        let rect = app.world.get::<ComputedRect>(counter).unwrap().0;
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(counter).unwrap().0,
            rect,
            "local rect diverged from full layout on `{sample}`"
        );
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels,
            "local dirty paint diverged (stale pixels?) on `{sample}`"
        );
    }

    // 2. Fixed-width auto-height wrapped text grows from 1 line to 2 lines and shrinks back locally.
    for sample in ["one two three four", "ok"] {
        counts();
        app.world
            .get_mut::<Text>(wrap_label)
            .unwrap()
            .set_content(sample);
        app.render_dirty().unwrap();
        assert_eq!(
            counts(),
            (0, 0),
            "fixed-width auto-height text resize `{sample}` must stay local"
        );
        let rect = app.world.get::<ComputedRect>(wrap_label).unwrap().0;
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.world
            .resource_mut::<LayoutSnapshot>()
            .unwrap()
            .invalidate();
        app.render().unwrap();
        assert_eq!(app.world.get::<ComputedRect>(wrap_label).unwrap().0, rect);
        assert_eq!(
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            pixels
        );
    }

    // 3. Overflowing the fixed badge (`intrinsic_w > inner.w`) cleanly falls back to full layout
    //    without leaking staged slots or corrupting subsequent frames.
    counts();
    app.world
        .get_mut::<Text>(counter)
        .unwrap()
        .set_content("overflow_beyond_64px_container");
    app.render_dirty().unwrap();
    assert!(
        counts().1 > 0,
        "overflowing fixed-box badge must fall back to full layout"
    );
    let pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.world
        .resource_mut::<LayoutSnapshot>()
        .unwrap()
        .invalidate();
    app.render().unwrap();
    assert_eq!(
        app.backend.framebuffer().read_pixels().unwrap().bytes(),
        pixels
    );
}

#[test]
fn settled_split_pane_skips_layout_and_text_work_on_visual_and_unrelated_updates() {
    use crate::ui::widgets::SplitDirection;

    let mut app = App::headless(120, 80);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                Text ("CPU:50%", id: "header_text")
                SplitPane (
                    id: "split",
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::HALF,
                    handle_size: Fixed::from_int(4)
                ) {
                    Column (id: "left_pane", grow: Fixed::ONE, min_width: 0) {
                        Text ("Left pane static text", id: "left_label")
                    }
                    Column (id: "right_pane", grow: Fixed::ONE, min_width: 0) {
                        Text ("Right pane static text", id: "right_label")
                    }
                }
            }
        };
    });
    app.render().unwrap();
    let header = app.world.find_by_id("header_text").unwrap();
    let left_label = app.world.find_by_id("left_label").unwrap();

    // Settled SplitPane must not force prepared_layout_count > 0 or leave dirty work.
    assert_eq!(
        crate::ui::view::ViewRegistry::prepared_layout_count(&app.world),
        0
    );
    assert!(app.dirty_regions().unwrap().is_empty());

    // Visual-only invalidation (e.g. Spinner tick / Canvas repaint) does 0 layout solves and 0 text work.
    counts();
    TEXT_PREPARATIONS.with(|c| c.set((0, 0)));
    app.world.invalidate_visual(left_label);
    app.render_dirty().unwrap();
    assert_eq!(counts(), (0, 0));
    assert_eq!(TEXT_PREPARATIONS.with(Cell::get), (0, 0));

    // Same-width header Text mutation must re-shape ONLY that 1 Text (never re-solving SplitPane or panes!).
    counts();
    TEXT_PREPARATIONS.with(|c| c.set((0, 0)));
    app.world
        .get_mut::<Text>(header)
        .unwrap()
        .set_content("CPU:51%");
    app.world.invalidate(header);
    app.render_dirty().unwrap();
    assert_eq!(
        counts(),
        (0, 0),
        "Same-width header text update must not trigger full layout solve or SplitPane ping-pong"
    );
    assert_eq!(
        TEXT_PREPARATIONS.with(Cell::get),
        (1, 1),
        "Only the 1 dirty header Text should measure/layout; clean pane labels must reuse cache"
    );
    assert!(app.dirty_regions().unwrap().is_empty());
}
