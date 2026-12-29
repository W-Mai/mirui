use super::input::{factory_tick_system, local_cell};
use super::setup_app;
use super::state::FactorySurface;
use crate::core::i18n::{I18n, Locale};
use crate::core::model::ModelHandle;
use crate::ecs::{DeltaTimeMs, SystemScheduler, World};
use crate::gallery::play::factory::{
    FactoryError, FactoryModal, FactoryModel, FactoryModelHandle, FactoryPage, FactoryStatus,
    FactoryTool, MISSION_COUNT, MISSIONS, ModuleKind,
};
use crate::input::event::gesture::GestureEvent;
use crate::prelude::*;
use crate::ui::ComputedRect;
use crate::ui::dirty::VisualDirty;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::Text;

fn fixture() -> World {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    ViewRegistry::reconcile_observations(&mut app.world);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    app.world
}

fn model_handle(world: &World) -> FactoryModelHandle {
    let surface = world.find_by_id("factory_surface").unwrap();
    world.get::<FactorySurface>(surface).unwrap().model.clone()
}

fn with_model<R>(world: &World, inspect: impl FnOnce(&FactoryModel) -> R) -> R {
    ModelHandle::read(&model_handle(world), inspect)
}

fn label(world: &World, id: &'static str) -> String {
    world
        .get::<Text>(world.find_by_id(id).unwrap())
        .unwrap()
        .resolve(world.resource())
        .into_owned()
}

#[test]
fn bound_tick_uses_delta_time_and_zero_elapsed_is_idle() {
    let mut world = fixture();
    let model = model_handle(&world);
    model.toggle_run().unwrap();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(factory_tick_system::system(model.clone()));

    world.insert_resource(DeltaTimeMs(1_000));
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(model.tick(), 2);

    let revision = model.visual_revision();
    world.insert_resource(DeltaTimeMs(0));
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(model.tick(), 2);
    assert_eq!(model.visual_revision(), revision);
}

#[test]
fn composition_uses_one_dense_surface_and_semantic_controls() {
    let world = fixture();
    for id in [
        "factory_surface",
        "factory_run",
        "factory_tool",
        "factory_reference",
        "factory_result_next",
    ] {
        assert!(world.find_by_id(id).is_some(), "{id}");
    }
    assert_eq!(world.query::<FactorySurface>().collect().len(), 1);
}

#[test]
fn surface_places_selected_tool_through_the_bound_model() {
    let mut world = fixture();
    let surface = world.find_by_id("factory_surface").unwrap();
    let rect = Rect::new(0, 0, 480, 320);
    world.insert(surface, ComputedRect(rect));
    let model = model_handle(&world);
    model.set_tool(FactoryTool::Build(ModuleKind::Belt));
    assert_eq!(
        with_model(&world, |model| {
            local_cell(model.page(), model.modal(), Point::new(225, 146))
        }),
        Some(23)
    );
    assert!({
        let decision = crate::__macro_support::dispatch_entity_gesture(
            &mut world,
            &GestureEvent::Tap {
                x: Fixed::from_int(225),
                y: Fixed::from_int(146),
                target: surface,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(&mut world).unwrap();
        decision == crate::input::event::BubbleControl::Prevent
    });
    assert_eq!(
        with_model(&world, |model| model.cell(23).unwrap().kind),
        ModuleKind::Belt
    );
}

#[test]
fn fallible_commands_publish_only_after_success() {
    let mut world = fixture();
    let surface = world.find_by_id("factory_surface").unwrap();
    let model = model_handle(&world);
    ViewRegistry::reconcile_observations(&mut world);
    world.remove::<VisualDirty>(surface);

    assert_eq!(model.rotate_active(), Err(FactoryError::NothingSelected));
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(!world.has::<VisualDirty>(surface));

    model.set_tool(FactoryTool::Build(ModuleKind::Belt));
    crate::core::reactive::flush_signal_dirty(&mut world);
    world.remove::<VisualDirty>(surface);
    assert_eq!(
        model.rotate_active(),
        Ok(crate::gallery::play::change::ChangeSet::MODEL
            | crate::gallery::play::change::ChangeSet::VISUAL)
    );
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(world.has::<VisualDirty>(surface));
    assert_eq!(with_model(&world, FactoryModel::tool_direction), 1);
}

#[test]
fn labels_follow_the_page_language() {
    let mut world = fixture();
    assert_eq!(label(&world, "factory_tab_line"), "Line");
    assert_eq!(label(&world, "factory_order_meta"), "01 · Trial Run");
    assert_eq!(label(&world, "factory_run"), "▶ Run");

    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(label(&world, "factory_tab_line"), "产线");
    assert_eq!(label(&world, "factory_order_meta"), "01 · 试产零件");
    assert_eq!(label(&world, "factory_run"), "▶ 运行");
    assert_eq!(label(&world, "factory_target"), "零件");
    assert_eq!(
        label(&world, "factory_status"),
        "C6 缺一段传送带。补上它，然后试产。"
    );

    world.resource::<I18n>().unwrap().set_locale(Locale::EnUs);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(label(&world, "factory_target"), "Gear");
    assert_eq!(
        label(&world, "factory_status"),
        "C6 is missing a belt. Add it, then run a trial."
    );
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
fn every_page_order_and_dialog_reads_cleanly_in_both_languages() {
    for locale in [Locale::EnUs, Locale::ZhCn] {
        let mut app = App::headless(480, 320);
        app.world.resource::<I18n>().unwrap().set_locale(locale);
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.render().unwrap();
        let model = model_handle(&app.world);
        for mission in 0..MISSION_COUNT as u8 {
            model.request_mission(mission, true);
            for page in [
                FactoryPage::Line,
                FactoryPage::Orders,
                FactoryPage::Telemetry,
            ] {
                model.set_page(page);
                settle(&mut app, false);
            }
            model.set_page(FactoryPage::Line);
            loop {
                model.step_once().unwrap();
                if matches!(model.status(), FactoryStatus::Won | FactoryStatus::Timeout) {
                    break;
                }
                if model.tick() % 16 == 0 {
                    settle(&mut app, false);
                }
            }
            assert_eq!(model.modal(), FactoryModal::Result);
            settle(&mut app, true);
            model.close_modal();
            settle(&mut app, false);
            model.set_page(FactoryPage::Telemetry);
            settle(&mut app, false);
            model.set_page(FactoryPage::Orders);
            settle(&mut app, false);
            model.request_mission(mission, false);
            model.set_page(FactoryPage::Line);
            for cell in [0, 13, 40] {
                model.tap_cell(cell);
                settle(&mut app, false);
            }
            for _ in 0..12 {
                model.step_once().unwrap();
            }
            settle(&mut app, false);
        }
        model.set_page(FactoryPage::Line);
        model.set_tool(FactoryTool::Build(ModuleKind::Belt));
        model.tap_cell(0);
        settle(&mut app, false);
        model.set_tool(FactoryTool::Build(ModuleKind::Assembler));
        settle(&mut app, false);
        for modal in [FactoryModal::Tools, FactoryModal::Help] {
            model.open_modal(modal);
            settle(&mut app, true);
            model.close_modal();
        }
        model.request_mission(0, false);
        settle(&mut app, true);
        model.close_modal();
        model.request_mission(3, true);
        settle(&mut app, true);
    }
}

/// Taps whatever control sits at `(x, y)` on the rendered screen.
fn tap_at<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, root: Entity, x: i32, y: i32) {
    let (x, y) = (Fixed::from_int(x), Fixed::from_int(y));
    let target = crate::input::event::hit_test::hit_test(&app.world, root, x, y, 480, 320).unwrap();
    crate::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap { x, y, target },
        0,
    )
    .unwrap();
    crate::__macro_support::flush_entity_events(&mut app.world).unwrap();
    app.render_dirty().unwrap();
}

#[test]
fn order_tiles_browse_and_the_start_button_loads() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    tap_at(&mut app, root, 163, 13);
    assert_eq!(model.page(), FactoryPage::Orders);
    tap_at(&mut app, root, 275, 129);
    assert_eq!(model.browse(), 3);
    assert_eq!(model.mission_index(), 0);
    tap_at(&mut app, root, 400, 276);
    assert_eq!(model.mission_index(), 3);
    assert_eq!(model.page(), FactoryPage::Line);
    assert_eq!(model.selected(), usize::from(MISSIONS[3].focus));
    assert!(with_model(&app.world, |model| {
        (0..crate::gallery::play::factory::CELL_COUNT)
            .all(|index| model.cell(index) == MISSIONS[3].start[index])
    }));
}

#[test]
fn a_finished_order_shows_its_stars_and_the_next_one_is_one_tap() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    model.request_mission(0, true);
    while model.modal() != FactoryModal::Result {
        model.step_once().unwrap();
    }
    app.render_dirty().unwrap();
    assert_eq!(model.stars()[0], 3);
    assert_eq!(label(&app.world, "factory_result_title"), "Order 01 done");
    assert_eq!(label(&app.world, "factory_result_next"), "Next order ▶");
    tap_at(&mut app, root, 276, 209);
    assert_eq!(model.mission_index(), 1);
    assert_eq!(model.modal(), FactoryModal::None);
}

#[test]
fn line_motion_repaints_furnaces_wheels_and_deliveries() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    model.set_tool(FactoryTool::Build(ModuleKind::Belt));
    tap_at(&mut app, root, 225, 146);
    assert_eq!(model.selected_cell().unwrap().kind, ModuleKind::Belt);
    model.toggle_speed();
    model.toggle_run().unwrap();
    for frame in 0..42 {
        if frame == 18 {
            let _ = model.step_once();
        } else if frame == 21 {
            model.toggle_run().unwrap();
        }
        app.advance_ms(85);
        app.render_dirty().unwrap();
        let partial = app.backend.pixels().to_vec();
        app.render().unwrap();
        assert!(
            partial == app.backend.pixels(),
            "stale pixels at frame {frame}"
        );
    }
    assert!(model.delivered() > 0);
}

#[test]
fn freight_rolls_in_the_direction_of_travel_and_lands_on_the_same_face() {
    use super::render::freight_slot;
    use crate::gallery::play::factory::{GRID_WIDTH, MaterialStage::*};
    let at = GRID_WIDTH + 1;
    let neighbors = [at + 1, at + GRID_WIDTH, at - 1, at - GRID_WIDTH];
    for stage in [Ore, Plate, Gear, Certified] {
        let poses = neighbors.map(|to| freight_slot(stage, at, to, Fixed::from_ratio(1, 4)));
        assert_ne!(poses[0], poses[2]);
        assert_ne!(poses[1], poses[3]);
        if matches!(stage, Ore | Plate) {
            assert_ne!(poses[0], poses[1]);
        }
        for to in neighbors {
            assert_eq!(
                freight_slot(stage, at, to, Fixed::ONE),
                freight_slot(stage, to, to, Fixed::ZERO)
            );
        }
    }
}

#[test]
fn all_eight_elbows_join_both_edges_and_park_on_the_curve() {
    use super::conveyor::{contact, hub};
    use crate::gallery::play::factory::GRID_WIDTH;
    let at = 4 * GRID_WIDTH + 3;
    let adjacent = [at + 1, at + GRID_WIDTH, at - 1, at - GRID_WIDTH];
    let near = |p: Point, q: Point| (p.x - q.x).abs() + (p.y - q.y).abs() < Fixed::from_ratio(1, 4);
    for output in 0..4u8 {
        for side in [1, 3] {
            let mut m = FactoryModel::default();
            let from = adjacent[usize::from((output + side) % 4)];
            let to = adjacent[usize::from(output)];
            m.edit(at, Some(ModuleKind::Belt), output).unwrap();
            m.edit(from, Some(ModuleKind::Belt), (output + side + 2) % 4)
                .unwrap();
            assert_eq!(m.belt_inlets(at), 1 << (side - 1));
            let mid = hub(at);
            for (a, b) in [(from, at), (at, to)] {
                let edge = Point::new((hub(a).x + hub(b).x) / 2, (hub(a).y + hub(b).y) / 2);
                assert!(near(contact(&m, a, b, Fixed::HALF), edge));
            }
            let rest = contact(&m, at, at, Fixed::HALF);
            assert!(near(contact(&m, from, at, Fixed::ONE), rest));
            assert!(near(contact(&m, at, to, Fixed::ZERO), rest));
            for value in [(mid.x - rest.x).abs(), (mid.y - rest.y).abs()] {
                assert!(value > Fixed::from_int(5) && value < Fixed::from_int(6));
            }
            let before = contact(&m, from, at, Fixed::from_ratio(15, 16));
            let after = contact(&m, at, to, Fixed::from_ratio(1, 16));
            let chord = Point::new((before.x + after.x) / 2, (before.y + after.y) / 2);
            assert!(near(rest, chord));
        }
    }
}

#[test]
fn branches_follow_real_outputs_and_rejoin_without_a_jump() {
    use super::conveyor::contact;
    use crate::gallery::play::factory::GRID_WIDTH;
    let at = 4 * GRID_WIDTH + 3;
    let mut m = FactoryModel::default();
    for (index, direction) in [
        (at, 0),
        (at - 1, 0),
        (at + GRID_WIDTH, 3),
        (at - GRID_WIDTH, 0),
    ] {
        m.edit(index, Some(ModuleKind::Belt), direction).unwrap();
    }
    assert_eq!(m.belt_inlets(at), 3);
    m.edit(at - GRID_WIDTH, Some(ModuleKind::Belt), 1).unwrap();
    assert_eq!(m.belt_inlets(at), 7);
    for from in [at - 1, at - GRID_WIDTH, at + GRID_WIDTH] {
        assert_eq!(
            contact(&m, from, at, Fixed::ONE),
            contact(&m, at, at, Fixed::ONE)
        );
    }
    m.undo();
    assert_eq!(m.belt_inlets(at), 3);
    m.undo();
    m.undo();
    assert_eq!(m.belt_inlets(at), 2);
}

#[test]
fn comparing_plans_keeps_the_order_in_place_until_the_player_accepts() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    for (x, y) in [
        (420, 210),
        (328, 141),
        (223, 154),
        (163, 13),
        (275, 65),
        (402, 276),
    ] {
        tap_at(&mut app, root, x, y);
    }
    assert!(matches!(
        model.modal(),
        FactoryModal::Confirm {
            mission: 1,
            reference: false
        }
    ));
    tap_at(&mut app, root, 200, 12);
    assert_eq!(model.page(), FactoryPage::Orders);
    tap_at(&mut app, root, 141, 236);
    assert_eq!(model.modal(), FactoryModal::None);
    assert_eq!(model.mission_index(), 0);
    assert_eq!(model.history_len(), 1);
    tap_at(&mut app, root, 402, 276);
    tap_at(&mut app, root, 345, 236);
    assert_eq!(model.mission_index(), 1);
    assert_eq!(model.history_len(), 0);
}

#[test]
fn changing_a_belt_refreshes_the_instructions_even_without_a_price_change() {
    let mut world = fixture();
    let model = model_handle(&world);
    model.request_mission(1, false);
    crate::core::reactive::flush_signal_dirty(&mut world);
    let initial = label(&world, "factory_status");
    assert!(initial.starts_with("The corner belt"));
    model.rotate_active().unwrap();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(label(&world, "factory_status").starts_with("C7"));
    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(label(&world, "factory_status").starts_with("C7 第 5 行"));
    model.place(42, ModuleKind::Belt).unwrap();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(label(&world, "factory_status").contains("已接通"));
    model.undo();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(label(&world, "factory_status").starts_with("C7"));
}

#[test]
fn moving_chevrons_repaint_their_tips_beyond_the_end_of_the_belt() {
    use crate::surface::framebuf::FramebufSurface;
    let surface = FramebufSurface::builder(960, 640, |_, _| {})
        .scale(Fixed::from_int(2))
        .build();
    let mut app = App::new(surface);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let model = model_handle(&app.world);
    model.place(23, ModuleKind::Belt).unwrap();
    model.toggle_speed();
    model.toggle_run().unwrap();
    // Once the inlet is empty, its own cell no longer extends the damage region.
    for _ in 0..3 {
        app.advance_ms(125);
        app.render_dirty().unwrap();
    }
    assert_eq!(model.tick(), 3);
    // Sweep one whole arrow past the edge. Compare against a forced redraw
    // even at subpixel positions where only the outer antialiasing changes.
    let mut partial = app.backend.pixels().to_vec();
    for step in 0..16 {
        app.advance_ms(3);
        app.render_dirty().unwrap();
        partial.copy_from_slice(app.backend.pixels());
        app.render().unwrap();
        let offset = partial
            .iter()
            .zip(app.backend.pixels())
            .position(|(a, b)| a != b);
        assert_eq!(
            offset,
            None,
            "stale arrow edge at step {step}, tick {}",
            model.tick()
        );
    }
}
