use super::input::circuit_tick_system;
use super::setup_app;
use super::state::CircuitSurface;
use crate::core::i18n::{I18n, Locale};
use crate::core::model::ModelHandle;
use crate::ecs::{DeltaTimeMs, SystemScheduler, World};
use crate::gallery::play::circuit::{
    CircuitError, CircuitModal, CircuitModel, CircuitModelHandle, CircuitPage, GateKind,
    TASK_COUNT, TASKS,
};
use crate::input::event::gesture::GestureEvent;
use crate::prelude::{App, Entity, Fixed, Point, Rect, RendererFactory, Surface};
use crate::ui::dirty::VisualDirty;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::Text;
use crate::ui::{ComputedRect, Hidden};

fn fixture() -> World {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    ViewRegistry::reconcile_observations(&mut app.world);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    app.world
}

fn model_handle(world: &World) -> CircuitModelHandle {
    let surface = world.find_by_id("circuit_surface").unwrap();
    world.get::<CircuitSurface>(surface).unwrap().model.clone()
}

fn with_model<R>(world: &World, inspect: impl FnOnce(&CircuitModel) -> R) -> R {
    ModelHandle::read(&model_handle(world), inspect)
}

fn flush(world: &mut World) {
    crate::core::reactive::flush_signal_dirty(world);
}

fn assert_text(world: &World, id: &'static str, expected: &str) {
    let text = world
        .get::<Text>(world.find_by_id(id).unwrap())
        .expect("text widget");
    assert_eq!(text.resolve(world.resource()).as_ref(), expected, "{id}");
    assert!(text.has_valid_content(), "{id}");
    assert_eq!(text.last_content_error(), None, "{id}");
}

fn dispatch(world: &mut World, event: &GestureEvent) -> bool {
    let decision = crate::__macro_support::dispatch_entity_gesture(world, event, 0).unwrap();
    crate::__macro_support::flush_entity_events(world).unwrap();
    decision == crate::input::event::BubbleControl::Prevent
}

#[test]
fn bound_tick_uses_delta_time_and_zero_elapsed_is_idle() {
    let mut world = fixture();
    let model = model_handle(&world);
    model.set_page(CircuitPage::Trace);
    model.toggle_scanning();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(circuit_tick_system::system(model.clone()));

    world.insert_resource(DeltaTimeMs(120));
    for _ in 0..5 {
        scheduler.run_all(&mut world).unwrap();
    }
    assert_eq!(model.trace_len(), 1);

    let revision = model.visual_revision();
    world.insert_resource(DeltaTimeMs(0));
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(model.trace_len(), 1);
    assert_eq!(model.visual_revision(), revision);
}

#[test]
fn composition_binds_one_model_to_surface_and_modal() {
    let world = fixture();
    for id in [
        "circuit_surface",
        "circuit_task",
        "circuit_add",
        "circuit_primary",
        "circuit_result_next",
    ] {
        assert!(world.find_by_id(id).is_some(), "{id}");
    }
    assert_eq!(world.query::<CircuitSurface>().collect().len(), 1);
}

#[test]
fn gate_drag_cancel_uses_the_bound_model() {
    let mut world = fixture();
    let surface = world.find_by_id("circuit_surface").unwrap();
    world.insert(surface, ComputedRect(Rect::new(0, 0, 480, 320)));
    let before = with_model(&world, |model| model.gate_by_id(1).unwrap());
    for event in [
        GestureEvent::DragStart {
            x: Fixed::from_int(188),
            y: Fixed::from_int(162),
            target: surface,
        },
        GestureEvent::DragMove {
            x: Fixed::from_int(223),
            y: Fixed::from_int(222),
            dx: Fixed::from_int(35),
            dy: Fixed::from_int(60),
            target: surface,
        },
        GestureEvent::DragCancel {
            x: Fixed::from_int(223),
            y: Fixed::from_int(222),
            target: surface,
        },
    ] {
        assert!(dispatch(&mut world, &event));
    }
    assert_eq!(
        with_model(&world, |model| model.gate_by_id(1).unwrap()),
        before
    );
}

#[test]
fn gate_drag_end_waits_for_a_valid_surface_rect() {
    let mut world = fixture();
    let surface = world.find_by_id("circuit_surface").unwrap();
    let rect = Rect::new(0, 0, 480, 320);
    world.insert(surface, ComputedRect(rect));
    let before = with_model(&world, |model| model.gate_by_id(1).unwrap());

    for event in [
        GestureEvent::DragStart {
            x: Fixed::from_int(188),
            y: Fixed::from_int(162),
            target: surface,
        },
        GestureEvent::DragMove {
            x: Fixed::from_int(223),
            y: Fixed::from_int(222),
            dx: Fixed::from_int(35),
            dy: Fixed::from_int(60),
            target: surface,
        },
    ] {
        assert!(dispatch(&mut world, &event));
    }

    world.insert(surface, ComputedRect(Rect::new(0, 0, 0, 0)));
    let cancel = GestureEvent::DragCancel {
        x: Fixed::from_int(223),
        y: Fixed::from_int(222),
        target: surface,
    };
    assert!(!dispatch(&mut world, &cancel));
    assert_ne!(
        with_model(&world, |model| model.visual_gate_position(1).unwrap()),
        (before.x, before.y)
    );

    world.insert(surface, ComputedRect(rect));
    assert!(dispatch(&mut world, &cancel));
    assert_eq!(
        with_model(&world, |model| model.gate_by_id(1).unwrap()),
        before
    );
}

#[test]
fn rejected_drag_is_an_uncommitted_model_transaction() {
    let mut world = fixture();
    let surface = world.find_by_id("circuit_surface").unwrap();
    let model = model_handle(&world);
    model.load_task(10, true);
    let (from, to) = with_model(&world, |model| {
        let from = model.gate_by_id(1).unwrap();
        let to = model.gate_by_id(2).unwrap();
        ((from.x, from.y), (to.x, to.y))
    });
    model.begin_drag_at(1, from.0, from.1);
    model.move_drag(to.0, to.1);
    flush(&mut world);
    world.remove::<VisualDirty>(surface);
    let revision = model.visual_revision();
    let before = with_model(&world, CircuitModel::gate_positions);

    assert_eq!(model.end_drag(), Err(CircuitError::Overlap));
    assert_eq!(model.visual_revision(), revision);
    assert_eq!(with_model(&world, CircuitModel::gate_positions), before);
    flush(&mut world);
    assert!(!world.has::<VisualDirty>(surface));

    model.cancel_drag();
}

#[test]
fn observed_state_drives_bounded_text_and_page_visibility() {
    let mut world = fixture();
    let model = model_handle(&world);

    assert_text(&world, "circuit_gates_line", "Gates 1 · par 1");
    assert_text(&world, "circuit_task", "☰ 01 · Invert");
    assert!(!world.has::<Hidden>(world.find_by_id("circuit_wire_page").unwrap()));

    model.set_page(CircuitPage::Trace);
    model.step_trace();
    flush(&mut world);
    assert!(world.has::<Hidden>(world.find_by_id("circuit_wire_page").unwrap()));
    assert!(!world.has::<Hidden>(world.find_by_id("circuit_trace_page").unwrap()));
    assert_text(&world, "circuit_trace_count", "1 / 32");
    assert_text(&world, "circuit_trace_last", "0 → ?");

    model.load_task(10, false);
    flush(&mut world);
    assert_text(
        &world,
        "circuit_live_inputs",
        "0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1",
    );
    assert_text(&world, "circuit_live_expected", "0\n0\n0\n1\n0\n1\n1\n1");
    model.set_page(CircuitPage::Truth);
    flush(&mut world);
    assert_text(
        &world,
        "circuit_truth_result",
        "PASS\nPASS\nPASS\nFAIL\nPASS\nFAIL\nPASS\nPASS",
    );

    for id in [
        "circuit_gates_line",
        "circuit_task",
        "circuit_live_code",
        "circuit_live_inputs",
        "circuit_truth_result",
        "circuit_trace_count",
        "circuit_modal_title",
        "circuit_task_stars",
        "circuit_status",
    ] {
        let text = world.get::<Text>(world.find_by_id(id).unwrap()).unwrap();
        assert!(text.capacity().is_some(), "{id}");
        assert!(text.has_valid_content(), "{id}");
        assert_eq!(text.last_content_error(), None, "{id}");
    }
}

#[test]
fn status_line_reads_the_hint_then_the_verdict() {
    let mut world = fixture();
    let model = model_handle(&world);
    assert_text(&world, "circuit_status", TASKS[0].hint.en);

    model.verify();
    flush(&mut world);
    assert_text(&world, "circuit_status", "Y is not wired yet");

    model.load_task(1, false);
    model.verify();
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "2/4 rows pass · at A=0 B=1, Y should be 0",
    );
    assert_text(&world, "circuit_primary", "☑ Check");

    model.set_selected_kind(GateKind::And).unwrap();
    model.verify();
    flush(&mut world);
    assert_eq!(model.modal(), CircuitModal::Result);
    assert_text(&world, "circuit_result_title", "Task 02 passed");
    assert_text(&world, "circuit_result_line", "1 gate · full marks");
    assert_text(&world, "circuit_result_next", "Next →");

    model.close_modal();
    flush(&mut world);
    assert_text(&world, "circuit_status", "★ All 4 rows pass");
    assert_text(&world, "circuit_primary", "Next →");
    assert_text(&world, "circuit_task", "☰ 02 · Both On ★★★");

    model.verify_or_next();
    flush(&mut world);
    assert_text(&world, "circuit_task", "☰ 03 · A Not B");
    assert_text(&world, "circuit_primary", "☑ Check");
}

#[test]
fn nand_tasks_show_the_rule_beside_the_board_and_on_the_add_button() {
    let mut world = fixture();
    let model = model_handle(&world);
    let badge = world.find_by_id("circuit_live_gates").unwrap();
    assert!(world.has::<Hidden>(badge));

    model.load_task(4, false);
    flush(&mut world);
    assert!(!world.has::<Hidden>(badge));
    assert_text(&world, "circuit_live_gates", "NAND only");
    assert_text(&world, "circuit_add", "＋ NAND");

    assert_eq!(model.add_gate(GateKind::And), Err(CircuitError::NotAllowed));
    model.start_add_gate();
    flush(&mut world);
    assert_text(&world, "circuit_gates_line", "Gates 2 · par 1");
}

#[test]
fn the_picker_adds_up_the_stars() {
    let mut world = fixture();
    let model = model_handle(&world);
    let grid = world.find_by_id("circuit_task_grid").unwrap();
    assert!(world.has::<Hidden>(grid));

    model.open_modal(CircuitModal::Tasks);
    flush(&mut world);
    assert!(!world.has::<Hidden>(grid));
    assert!(world.has::<Hidden>(world.find_by_id("circuit_wire_page").unwrap()));
    assert_text(&world, "circuit_modal_title", "Choose a task");
    assert_text(&world, "circuit_task_stars", "★ 0 / 36");

    model.choose_task(7);
    model.show_reference();
    model.verify();
    model.open_modal(CircuitModal::Tasks);
    flush(&mut world);
    assert_text(&world, "circuit_task_stars", "★ 3 / 36");
    assert_eq!(with_model(&world, CircuitModel::solved_mask), 1 << 7);
}

#[test]
fn labels_follow_the_page_language() {
    let mut world = fixture();
    let label = |world: &World, id: &'static str| {
        world
            .get::<Text>(world.find_by_id(id).unwrap())
            .unwrap()
            .resolve(world.resource())
            .into_owned()
    };
    assert_eq!(label(&world, "circuit_tab_wire"), "Wire");

    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    flush(&mut world);
    assert_eq!(label(&world, "circuit_tab_wire"), "布线");
    assert_text(&world, "circuit_task", "☰ 01 · 取反");
    assert_text(&world, "circuit_status", TASKS[0].hint.zh);
    assert_text(&world, "circuit_gates_line", "门数 1 · 最少 1");
    assert_text(&world, "circuit_primary", "☑ 验证");

    world.resource::<I18n>().unwrap().set_locale(Locale::EnUs);
    flush(&mut world);
    assert_text(&world, "circuit_task", "☰ 01 · Invert");
}

/// Taps whatever control sits at `(x, y)` on the rendered screen.
fn tap_at<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, root: Entity, x: i32, y: i32) {
    let (x, y) = (Fixed::from_int(x), Fixed::from_int(y));
    let target = crate::input::event::hit_test::hit_test(&app.world, root, x, y, 480, 320).unwrap();
    dispatch(&mut app.world, &GestureEvent::Tap { x, y, target });
    app.render_dirty().unwrap();
}

#[test]
fn a_pass_shows_its_stars_and_the_next_task_is_one_tap() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    model.show_reference();
    app.render_dirty().unwrap();
    tap_at(&mut app, root, 417, 276);
    assert_eq!(model.modal(), CircuitModal::Result);
    assert_eq!(model.stars()[0], 3);
    tap_at(&mut app, root, 276, 209);
    assert_eq!(model.task(), 1);
    assert_eq!(model.modal(), CircuitModal::None);
}

/// Every visible text fits its box; without a dialog over the page, no two
/// texts share pixels. The rules of the game_audit tour.
fn assert_screen_reads_cleanly(world: &World, modal_open: bool) {
    let fits = crate::gallery::demos::text_fits(world);
    for fit in &fits {
        assert!(!fit.overflows(4), "{:?} overflows {:?}", fit.text, fit.rect);
    }
    if modal_open {
        return;
    }
    let ink = |fit: &crate::gallery::demos::TextFit| {
        let mut lines = fit.lines;
        lines.y += Fixed::from_int(2);
        lines.h -= Fixed::from_int(5);
        lines
    };
    for (index, fit) in fits.iter().enumerate() {
        for other in &fits[index + 1..] {
            if fit.text.trim().is_empty() || other.text.trim().is_empty() {
                continue;
            }
            let (a, b) = (ink(fit), ink(other));
            assert!(
                !(a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h),
                "{:?} overlaps {:?}",
                fit.text,
                other.text
            );
        }
    }
}

fn settle<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, modal_open: bool) {
    app.render_dirty().unwrap();
    assert_screen_reads_cleanly(&app.world, modal_open);
}

#[test]
fn every_page_task_and_dialog_reads_cleanly_in_both_languages() {
    for locale in [Locale::EnUs, Locale::ZhCn] {
        let mut app = App::headless(480, 320);
        app.world.resource::<I18n>().unwrap().set_locale(locale);
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.render().unwrap();
        let model = model_handle(&app.world);
        for task in 0..TASK_COUNT as u8 {
            model.load_task(task, true);
            for page in [CircuitPage::Wire, CircuitPage::Truth, CircuitPage::Trace] {
                model.set_page(page);
                model.step_trace();
                settle(&mut app, false);
            }
            model.set_page(CircuitPage::Wire);
            model.verify();
            settle(&mut app, true);
            model.close_modal();
            settle(&mut app, false);
            model.load_task(task, false);
            model.verify();
            settle(&mut app, false);
            model.start_edit_gate();
            settle(&mut app, model.modal() != CircuitModal::None);
            model.close_modal();
        }
        model.load_task(0, false);
        model.select_source(crate::gallery::play::circuit::SignalSource::gate(1));
        model.connect_from_tap(Some(1), 0);
        settle(&mut app, false);
        for modal in [
            CircuitModal::Tasks,
            CircuitModal::Help,
            CircuitModal::GateTypes { adding: true },
            CircuitModal::GateTypes { adding: false },
        ] {
            model.open_modal(modal);
            settle(&mut app, true);
            model.close_modal();
        }
    }
}

#[test]
fn dragging_a_lead_snaps_at_half_scale_and_commits_only_on_a_valid_drop() {
    use super::input::{surface_drag_end, surface_drag_move, surface_drag_start};
    use crate::gallery::play::circuit::SignalSource;
    let world = fixture();
    let model = model_handle(&world);
    let id = world.find_by_id("circuit_surface").unwrap();
    let s = world.get::<CircuitSurface>(id).unwrap();
    let rect = Rect::new(5, 9, 240, 160);
    let drag = |a: i32, b: i32, cancelled: bool| {
        let y = Fixed::from_int(90);
        assert!(surface_drag_start(s, rect, Fixed::from_int(5 + a / 2), y));
        assert!(surface_drag_move(s, rect, Fixed::from_int(5 + b / 2), y));
        if b == 146 {
            assert_eq!(model.lead(), Some((SignalSource::input(0), 156, 162, true)));
        }
        assert!(surface_drag_end(
            s,
            rect,
            Fixed::from_int(5 + b / 2),
            y,
            cancelled
        ));
        assert!(model.lead().is_none());
    };
    drag(52, 146, true);
    drag(52, 500, false);
    assert_eq!(with_model(&world, CircuitModel::history_len), 0);
    drag(52, 146, false);
    assert_eq!(model.gates()[0].unwrap().a, SignalSource::input(0));
    drag(220, 156, false);
    assert_eq!(model.notice(), Some(CircuitError::Cycle));
    assert_eq!(with_model(&world, CircuitModel::history_len), 1);
    assert_eq!(model.gates()[0].unwrap().a, SignalSource::input(0));
    drag(220, 338, false);
    assert_eq!(model.output_source(), SignalSource::gate(1));
    assert!(model.shown_output().complete && model.shown_output().value);
    model.toggle_input(0);
    assert!(model.shown_output().value);
    model.advance_ms(86);
    assert!(model.shown_output().value);
    model.advance_ms(85);
    assert!(!model.shown_output().value);
    model.undo();
    assert_eq!(model.output_source(), SignalSource::None);
    assert_eq!(model.gates()[0].unwrap().a, SignalSource::input(0));
}

#[test]
fn switching_tabs_or_opening_a_dialog_discards_the_loose_end() {
    use crate::gallery::play::circuit::SignalSource;
    let world = fixture();
    let m = model_handle(&world);
    m.begin_lead(SignalSource::input(0), 52, 162);
    m.set_page(CircuitPage::Trace);
    assert!(m.lead().is_none());
    m.set_page(CircuitPage::Wire);
    m.begin_lead(SignalSource::gate(1), 220, 162);
    m.open_modal(CircuitModal::Help);
    m.plug(None, 0);
    assert!(m.lead().is_none());
    assert_eq!(m.output_source(), SignalSource::None);
    assert_eq!(with_model(&world, CircuitModel::history_len), 0);
}

#[test]
fn the_tall_schematic_is_a_real_drag_target_and_contracts_at_the_edge() {
    use super::input::{surface_drag_end, surface_drag_move, surface_drag_start};
    use super::render::{gate_half_height, large_gate};
    let world = fixture();
    let s = world
        .get::<CircuitSurface>(world.find_by_id("circuit_surface").unwrap())
        .unwrap();
    let rect = Rect::new(0, 0, 480, 320);
    assert!(large_gate(162, 1));
    assert!(!large_gate(162, 2));
    assert_eq!(gate_half_height(56, 1), 20);
    let x = Fixed::from_int(188);
    let y = Fixed::from_int(132);
    assert!(surface_drag_start(s, rect, x, y));
    assert!(surface_drag_move(s, rect, x, Fixed::from_int(100)));
    assert!(surface_drag_end(s, rect, x, Fixed::from_int(100), false));
    assert!(s.model.gate_positions()[0].unwrap().1 < 162);
}

#[test]
fn only_a_connected_lead_can_flash_a_socket_and_a_long_frame_clears_it() {
    use super::motion::Contact;
    use crate::gallery::play::circuit::SignalSource;
    let mut m = CircuitModel::default();
    let mut contact = Contact::default();
    contact.sample(&m);
    m.begin_lead(SignalSource::input(0), 52, 162);
    contact.sample(&m);
    assert!(contact.advance(16).is_none());
    m.cancel_drag();
    contact.sample(&m);
    assert!(contact.advance(16).is_none());
    m.select_source(SignalSource::input(0));
    m.connect_from_tap(Some(1), 0);
    contact.sample(&m);
    use crate::prelude::Point;
    let from = Point::new(52, 162);
    let to = Point::new(156, 162);
    let area = contact.advance(32).unwrap();
    assert!(area.x <= from.x && area.x + area.w >= to.x + Fixed::from_int(22));
    assert!(contact.bounce(from, to) > Fixed::ZERO);
    assert_eq!(contact.bounce(to, from), Fixed::ZERO);
    assert!(contact.advance(64).is_some());
    assert!(contact.bounce(from, to) < Fixed::ZERO);
    assert!(contact.advance(300).is_some());
    assert!(contact.advance(16).is_none());
}

#[test]
fn dragging_and_reversing_a_lead_bends_the_middle_but_never_moves_either_pin() {
    use super::motion::Contact;
    use super::render::{hanging, tangent};
    use crate::gallery::play::circuit::SignalSource;
    use crate::prelude::Point;
    let mut m = CircuitModel::default();
    let mut contact = Contact::default();
    let a = Point::new(52, 162);
    let b = Point::new(140, 123);
    m.begin_lead(SignalSource::input(0), 52, 162);
    contact.sample(&m);
    m.move_lead(140, 123, false);
    contact.sample(&m);
    let offset = contact.lag();
    assert!(offset.x < Fixed::ZERO && offset.y > Fixed::ZERO);
    let line = hanging(a, b, offset);
    assert_eq!([line[0], line[8]], [a, b]);
    assert!(line[4].x < Fixed::from_int(96));
    assert!(line[4].y > Fixed::from_int(150));
    let dir = tangent(line[6], line[8]);
    assert!(dir.x > Fixed::ZERO && dir.y < Fixed::ZERO);
    assert!(contact.advance(64).is_some());
    assert!(contact.lag().x > offset.x);
    m.move_lead(97, 184, false);
    contact.sample(&m);
    assert!(contact.lag().x > Fixed::ZERO && contact.lag().y < Fixed::ZERO);
    assert!(contact.advance(1000).is_some());
    assert_eq!(contact.lag(), Point::ZERO);
    assert!(contact.advance(16).is_none());
    m.move_lead(82, 91, false);
    contact.sample(&m);
    m.cancel_drag();
    contact.sample(&m);
    assert_eq!(contact.lag(), Point::ZERO);
    assert!(contact.advance(16).is_none());
}

#[test]
fn a_plug_can_turn_back_and_creep_across_a_row_without_snapping_the_whole_wire() {
    use super::render::{hanging, tangent};
    use crate::prelude::Point;
    let a = Point::new(200, 162);
    for (x, y, dir) in [
        (100, 162, Point::new(-1, 0)),
        (200, 100, Point::new(0, -1)),
        (200, 191, Point::new(0, 1)),
        (309, 162, Point::new(1, 0)),
    ] {
        let b = Point::new(x, y);
        let line = hanging(a, b, Point::ZERO);
        let next = hanging(a, Point::new(x, y + 1), Point::ZERO);
        assert_eq!(tangent(a, b), dir);
        for (p, q) in line.iter().zip(next) {
            assert_eq!(p.x, q.x);
            assert!((p.y - q.y).abs() <= Fixed::ONE);
        }
    }
    assert_eq!(hanging(a, a, Point::new(-14, 14)), [a; 9]);
    assert_eq!(tangent(a, a), Point::new(1, 0));
}

#[test]
fn bent_leads_leave_the_jacks_straight_and_never_cross_inside_the_corner() {
    use super::leads::{Lead, front};
    use crate::gallery::play::circuit::SignalSource;
    for (dx, dy) in [(104, 28), (24, -37), (16, 64), (5, 3), (32, 0), (104, -106)] {
        let start = Point::new(52, 162);
        let end = Point::new(52 + dx, 162 + dy);
        let cable = Lead::join(start, end, SignalSource::input(1), &[]);
        let path = cable.points();
        assert_eq!(path.first(), Some(&start));
        assert_eq!(path.last(), Some(&end));
        assert_eq!(path[1].y, start.y);
        assert_eq!(path[path.len() - 2].y, end.y);
        for chord in path.windows(2) {
            assert!(chord[1].x >= chord[0].x);
            assert!((chord[1].y - chord[0].y) * dy >= Fixed::ZERO);
        }
        if dy != 0 {
            assert!(
                path.windows(2)
                    .any(|pair| pair[1].x != pair[0].x && pair[1].y != pair[0].y)
            );
        }
        let (_, center) = front(path, Fixed::HALF).unwrap();
        assert!((center.x - (start.x + end.x) / 2).abs() < Fixed::ONE);
        assert!((center.y - (start.y + end.y) / 2).abs() < Fixed::ONE);
    }
}

#[test]
fn return_leads_go_around_the_module_instead_of_through_it() {
    use super::leads::Lead;
    use crate::gallery::play::circuit::SignalSource;
    for y in [56, 162, 268] {
        let cable = Lead::join(
            Point::new(300, y),
            Point::new(72, y),
            SignalSource::gate(1),
            &[],
        );
        let path = cable.points();
        assert!(path[1].x > path[0].x);
        assert!(path[path.len() - 2].x < path[path.len() - 1].x);
        assert!(
            path.iter()
                .any(|pt| (pt.y - Fixed::from_int(y)).abs() >= Fixed::from_int(32))
        );
        assert!(path.iter().all(|pt| (39..=286).contains(&pt.y.to_int())));
    }
}

#[test]
fn tapping_a_row_on_either_table_drives_each_switch_in_printed_order() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    for (task, count) in [(0, 1), (1, 2), (10, 3)] {
        model.load_task(task, true);
        app.render_dirty().unwrap();
        let before = with_model(&app.world, CircuitModel::history_len);
        for i in 0..(1 << count) {
            let expected = |j: u8| -> [bool; 3] {
                core::array::from_fn(|k| {
                    k < usize::from(count) && j & (1u8 << (usize::from(count) - 1 - k)) != 0
                })
            };
            tap_at(&mut app, root, 153, 13);
            let at = super::style::TRUTH_TOP + super::style::truth_step(count) * i32::from(i) + 8;
            tap_at(&mut app, root, 228, at);
            assert_eq!(model.input_values(), expected(i));
            assert_eq!(with_model(&app.world, CircuitModel::active_row), i);
            let index = i % count;
            let x = super::style::switch_x(count, index);
            tap_at(&mut app, root, x, 186);
            assert_eq!(
                model.input_values(),
                expected(i ^ (1 << (count - 1 - index)))
            );
            tap_at(&mut app, root, x, 186);
            tap_at(&mut app, root, 107, 12);
            assert_eq!(model.input_values(), expected(i));
            let next = (i + 1) % (1 << count);
            let side =
                super::style::LIVE_TOP + super::style::live_step(count) * i32::from(next) + 7;
            tap_at(&mut app, root, 403, side);
            assert_eq!(model.input_values(), expected(next));
            assert_eq!(with_model(&app.world, CircuitModel::active_row), next);
        }
        assert_eq!(with_model(&app.world, CircuitModel::history_len), before);
        assert_eq!(model.trace_len(), 0);
    }
}

#[test]
fn a_floating_sample_cannot_be_mistaken_for_a_measured_low() {
    let mut world = fixture();
    let model = model_handle(&world);
    model.set_page(CircuitPage::Trace);
    model.step_trace();
    assert_eq!(model.last_sample().unwrap().output, None);
    model.show_reference();
    model.set_page(CircuitPage::Trace);
    model.step_trace();
    model.step_trace();
    flush(&mut world);
    assert_eq!(with_model(&world, |m| m.trace(0).unwrap().output), None);
    assert_eq!(
        with_model(&world, |m| m.trace(1).unwrap().output),
        Some(false)
    );
    assert_eq!(model.last_sample().unwrap().output, Some(true));
}

#[test]
fn adjacent_gate_terminals_use_distance_and_each_remains_selectable() {
    use crate::gallery::play::circuit::SignalSource;
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    model.add_gate(GateKind::Not).unwrap();
    model.begin_drag(2);
    model.move_drag(256, 164);
    model.end_drag().unwrap();
    app.render_dirty().unwrap();
    tap_at(&mut app, root, 220, 162);
    assert_eq!(model.pending(), SignalSource::gate(1));
    tap_at(&mut app, root, 224, 164);
    assert_eq!(model.gates()[1].unwrap().a, SignalSource::gate(1));
    assert_eq!(model.pending(), SignalSource::None);
}

#[test]
fn leads_clear_the_intervening_case_on_the_one_hot_board_and_a_straight_span() {
    use super::leads::Lead;
    use crate::gallery::play::circuit::SignalSource;
    for (to, x, y) in [
        (Point::new(156, 98), 108, 125),
        (Point::new(320, 162), 188, 162),
    ] {
        let lead = Lead::join(
            Point::new(52, 162),
            to,
            SignalSource::input(1),
            &[Some((x, y))],
        );
        assert_eq!(lead.points().last(), Some(&to));
        for pair in lead.points().windows(2) {
            for k in 0..=8 {
                let px = pair[0].x + (pair[1].x - pair[0].x) * k / 8;
                let py = pair[0].y + (pair[1].y - pair[0].y) * k / 8;
                assert!(
                    (px.to_int() - i32::from(x)).abs() > 35
                        || (py.to_int() - i32::from(y)).abs() > 23
                );
            }
        }
    }
}

#[test]
fn wire_tutorial_follows_live_connections_and_does_not_award_stars() {
    use crate::gallery::play::circuit::SignalSource;
    let mut world = fixture();
    let model = model_handle(&world);
    model.verify();
    model.select_source(SignalSource::input(0));
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Tap the left dot of NOT to connect A.",
    );
    model.connect_from_tap(Some(1), 0);
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Tap the right dot of NOT, then the left dot of Y.",
    );
    model.select_source(SignalSource::gate(1));
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Tap the left dot of Y to finish the wire.",
    );
    model.connect_from_tap(None, 0);
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Every row matches. Tap Check to finish the task.",
    );
    assert_eq!(model.solved_mask(), 0);
    model.undo();
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Tap the right dot of NOT, then the left dot of Y.",
    );
    model.undo();
    flush(&mut world);
    assert_text(&world, "circuit_status", TASKS[0].hint.en);
    model.select_source(SignalSource::gate(1));
    model.connect_from_tap(None, 0);
    flush(&mut world);
    assert_text(
        &world,
        "circuit_status",
        "Connect A to the left dot of NOT.",
    );
}

#[test]
fn complete_designs_always_offer_the_check_before_showing_a_result() {
    let mut world = fixture();
    let model = model_handle(&world);
    for task in 0..TASK_COUNT as u8 {
        model.load_task(task, true);
        flush(&mut world);
        assert_text(
            &world,
            "circuit_status",
            "Every row matches. Tap Check to finish the task.",
        );
        assert_eq!(model.verify_result(), None);
    }
    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    flush(&mut world);
    assert_text(&world, "circuit_status", "每一行都对了，点右下角完成验证。");
}
