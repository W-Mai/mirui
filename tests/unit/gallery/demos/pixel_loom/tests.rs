use super::input::{local_cell, pixel_tick_system};
use super::state::PixelSurface;
use super::{VIEWPORT, setup_app};
use crate::ecs::{DeltaTimeMs, SystemScheduler, World};
use crate::gallery::play::pixel::PixelModel;
use crate::input::event::gesture::GestureEvent;
use crate::prelude::*;
use crate::ui::ComputedRect;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::Text;

fn fixture() -> World {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    ViewRegistry::reconcile_observations(&mut app.world);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    app.world
}

fn with_model<R>(world: &World, inspect: impl FnOnce(&PixelModel) -> R) -> R {
    let surface = world.find_by_id("pixel_surface").unwrap();
    let model = &world.get::<PixelSurface>(surface).unwrap().model;
    crate::core::model::ModelHandle::read(model, inspect)
}

fn trigger(world: &mut World, event: &GestureEvent) -> bool {
    {
        let decision = crate::__macro_support::dispatch_entity_gesture(world, event, 0).unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
        decision == crate::input::event::BubbleControl::Prevent
    }
}

#[test]
fn tick_system_uses_the_supplied_delta_and_preserves_zero() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let model = app.add_model(PixelModel::default()).finish();
    model.toggle_playback();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(pixel_tick_system::system(model.clone()));

    app.world.insert_resource(DeltaTimeMs(0));
    scheduler.run_all(&mut app.world).unwrap();
    assert_eq!(model.visible_frame(), 0);

    app.world.insert_resource(DeltaTimeMs(249));
    scheduler.run_all(&mut app.world).unwrap();
    assert_eq!(model.visible_frame(), 0);

    app.world.insert_resource(DeltaTimeMs(1));
    scheduler.run_all(&mut app.world).unwrap();
    assert_eq!(model.visible_frame(), 1);
}

#[test]
#[should_panic(expected = "requires resource")]
fn tick_system_rejects_a_missing_delta_resource() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let model = app.add_model(PixelModel::default()).finish();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(pixel_tick_system::system(model));

    scheduler.run_all(&mut app.world).unwrap();
}

#[test]
fn composition_uses_one_dense_surface_and_semantic_controls() {
    let world = fixture();
    assert!(world.find_by_id("pixel_surface").is_some());
    assert!(world.find_by_id("pixel_play").is_some());
    assert!(world.find_by_id("pixel_color_6").is_some());
    assert_eq!(world.query::<PixelSurface>().collect().len(), 1);
    for id in [
        "pixel_frame_status",
        "pixel_template_name",
        "pixel_fps",
        "pixel_play",
        "pixel_modal_title",
        "pixel_modal_subtitle",
    ] {
        let text = world.get::<Text>(world.find_by_id(id).unwrap()).unwrap();
        assert!(text.has_valid_content(), "{id}");
        assert_eq!(text.last_content_error(), None, "{id}");
    }
}

#[test]
fn tap_uses_the_bound_model_and_commits_one_undo_step() {
    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    world.insert(surface, ComputedRect(Rect::new(0, 0, 480, 320)));
    let before = with_model(&world, |model| *model.frames());

    assert!(trigger(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::from_int(18),
            y: Fixed::from_int(60),
            target: surface,
        }
    ));
    assert_eq!(with_model(&world, PixelModel::history_len), 1);
    assert_ne!(with_model(&world, |model| *model.frames()), before);

    world.get::<PixelSurface>(surface).unwrap().model.undo();
    assert_eq!(with_model(&world, |model| *model.frames()), before);
}

#[test]
fn stroke_completion_does_not_depend_on_layout_components() {
    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let rect = Rect::new(0, 0, 480, 320);
    world.insert(surface, ComputedRect(rect));
    for (x, y) in [(15, 59), (304, 59), (100, 15), (100, 304)] {
        assert_eq!(
            local_cell(rect, Fixed::from_int(x), Fixed::from_int(y)),
            None,
            "({x}, {y}) is outside the grid"
        );
    }
    assert_eq!(
        local_cell(rect, Fixed::from_int(303), Fixed::from_int(303)),
        Some((11, 11))
    );
    let before = with_model(&world, |model| *model.frames());
    assert!(trigger(
        &mut world,
        &GestureEvent::DragStart {
            x: Fixed::from_int(18),
            y: Fixed::from_int(60),
            target: surface,
        }
    ));
    assert!(trigger(
        &mut world,
        &GestureEvent::DragMove {
            x: Fixed::from_int(193),
            y: Fixed::from_int(235),
            dx: Fixed::from_int(175),
            dy: Fixed::from_int(175),
            target: surface,
        }
    ));
    world.remove::<ComputedRect>(surface);
    assert!(trigger(
        &mut world,
        &GestureEvent::DragCancel {
            x: Fixed::from_int(193),
            y: Fixed::from_int(235),
            target: surface,
        }
    ));
    assert_eq!(with_model(&world, |model| *model.frames()), before);
    assert_eq!(with_model(&world, PixelModel::history_len), 0);

    world.insert(surface, ComputedRect(rect));
    assert!(trigger(
        &mut world,
        &GestureEvent::DragStart {
            x: Fixed::from_int(18),
            y: Fixed::from_int(60),
            target: surface,
        }
    ));
    world.remove::<ComputedRect>(surface);
    assert!(trigger(
        &mut world,
        &GestureEvent::DragEnd {
            x: Fixed::from_int(18),
            y: Fixed::from_int(60),
            vx: Fixed::ZERO,
            vy: Fixed::ZERO,
            target: surface,
        }
    ));
    assert_ne!(with_model(&world, |model| *model.frames()), before);
    assert_eq!(with_model(&world, PixelModel::history_len), 1);
}

#[test]
fn visual_changes_dirty_the_bound_surface_without_node_sync() {
    use crate::ui::dirty::VisualDirty;

    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    ViewRegistry::reconcile_observations(&mut world);
    world.remove::<VisualDirty>(surface);

    world
        .get::<PixelSurface>(surface)
        .unwrap()
        .model
        .toggle_onion();
    crate::core::reactive::flush_signal_dirty(&mut world);

    assert!(world.has::<VisualDirty>(surface));
}

#[test]
fn clipboard_buttons_use_the_same_atomic_frame_capabilities() {
    use crate::gallery::play::pixel::{PixelClipboardStatus, PixelFrame};
    use crate::ui::clipboard::{self, ClipboardRequest};
    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let original = with_model(&world, PixelModel::selected_frame);
    assert!(world.has::<crate::input::event::focus::Focusable>(surface));
    assert_eq!(
        crate::input::event::request::invoke(&mut world, surface, &crate::ui::selection::SelectAll),
        Ok(Ok(()))
    );
    let tap = |world: &mut World, id| {
        let target = world.find_by_id(id).unwrap();
        assert!(trigger(
            world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target
            }
        ));
    };
    tap(&mut world, "pixel_cut");
    let write = clipboard::tests::take_write(&mut world).unwrap();
    let snapshot = write.data().clone();
    assert_eq!(with_model(&world, PixelModel::selected_frame), original);
    clipboard::complete(&mut world, &write.complete(Ok(())));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(
        with_model(&world, PixelModel::selected_frame),
        PixelFrame::EMPTY
    );
    assert_eq!(with_model(&world, PixelModel::history_len), 1);
    assert_eq!(
        with_model(&world, PixelModel::clipboard_status),
        PixelClipboardStatus::Cut
    );

    tap(&mut world, "pixel_paste");
    let ClipboardRequest::Read(read) = clipboard::take_request(&mut world).unwrap() else {
        panic!("expected read")
    };
    clipboard::complete(&mut world, &read.complete(Ok(snapshot)));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(with_model(&world, PixelModel::selected_frame), original);
    assert_eq!(with_model(&world, PixelModel::history_len), 2);
    assert_eq!(
        with_model(&world, PixelModel::clipboard_status),
        PixelClipboardStatus::Pasted
    );
    world.get::<PixelSurface>(surface).unwrap().model.undo();
    assert_eq!(
        with_model(&world, PixelModel::selected_frame),
        PixelFrame::EMPTY
    );
}

#[test]
fn delayed_clipboard_edits_reject_changed_selection_and_replaced_sources() {
    use crate::ui::clipboard::{self, ClipboardRequest};
    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let model = world.get::<PixelSurface>(surface).unwrap().model.clone();
    let original = with_model(&world, |model| *model.frames());
    clipboard::cut(&mut world, surface);
    let write = clipboard::tests::take_write(&mut world).unwrap();
    let snapshot = write.data().clone();
    model.select_frame(1);
    model.select_frame(0);
    clipboard::complete(&mut world, &write.complete(Ok(())));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(with_model(&world, |model| *model.frames()), original);
    assert_eq!(with_model(&world, PixelModel::history_len), 0);

    clipboard::paste(&mut world, surface);
    let ClipboardRequest::Read(read) = clipboard::take_request(&mut world).unwrap() else {
        panic!("expected read")
    };
    world.insert(surface, PixelSurface { model });
    ViewRegistry::reconcile_observations(&mut world);
    clipboard::complete(&mut world, &read.complete(Ok(snapshot)));
    crate::ui::delivery::flush(&mut world).unwrap();
    assert_eq!(with_model(&world, |model| *model.frames()), original);
    assert_eq!(with_model(&world, PixelModel::history_len), 0);
}

fn text_of(world: &World, id: &'static str) -> alloc::string::String {
    let text = world.get::<Text>(world.find_by_id(id).unwrap()).unwrap();
    assert!(text.has_valid_content(), "{id}");
    assert_eq!(text.last_content_error(), None, "{id}");
    text.resolve(world.resource()).into_owned()
}

#[test]
fn template_cards_load_their_template_and_modals_say_what_happens() {
    use crate::gallery::play::pixel::PixelModal;

    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let model = world.get::<PixelSurface>(surface).unwrap().model.clone();
    assert_eq!(text_of(&world, "pixel_frame_status"), "FRAME 1/4");
    model.open_templates();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_modal_title"), "PICK A TEMPLATE");
    assert_eq!(
        text_of(&world, "pixel_modal_subtitle"),
        "Replaces all four frames. Undo brings them back."
    );
    let card = world.find_by_id("pixel_template_card_2").unwrap();
    assert!(trigger(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: card,
        }
    ));
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(with_model(&world, PixelModel::template_id), 2);
    assert_eq!(with_model(&world, PixelModel::modal), PixelModal::None);
    assert_eq!(text_of(&world, "pixel_template_name"), "WINGED NOTE");

    model.open_clear();
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_modal_title"), "CLEAR THIS FRAME?");
    assert_eq!(
        text_of(&world, "pixel_modal_subtitle"),
        "Clears only this frame. Undo brings it back."
    );
}

#[test]
fn chinese_mode_translates_the_editor() {
    use crate::core::i18n::{I18n, Locale};
    use crate::gallery::play::pixel::PixelClipboardStatus;

    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let model = world.get::<PixelSurface>(surface).unwrap().model.clone();
    assert_eq!(text_of(&world, "pixel_play"), "▶ PLAY");
    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_play"), "▶ 播放");
    assert_eq!(text_of(&world, "pixel_frame_status"), "第 1/4 帧");
    assert_eq!(text_of(&world, "pixel_fps"), "4 帧/秒 ↻");
    assert_eq!(text_of(&world, "pixel_template_name"), "追风");
    model.open_templates();
    model.load_template(0);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_template_name"), "小外星人");
    assert_eq!(text_of(&world, "pixel_tool_onion"), "叠帧");

    model.set_clipboard_status(PixelClipboardStatus::Copied);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_frame_status"), "已复制");
    // The next edit clears the clipboard result.
    model.select_frame(2);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(text_of(&world, "pixel_frame_status"), "第 3/4 帧");
}

#[test]
fn the_preview_loops_without_repainting_the_canvas() {
    use crate::ui::dirty::VisualDirty;

    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let preview = world.find_by_id("pixel_preview").unwrap();
    let model = world.get::<PixelSurface>(surface).unwrap().model.clone();
    ViewRegistry::reconcile_observations(&mut world);
    world.remove::<VisualDirty>(surface);
    world.remove::<VisualDirty>(preview);
    model.advance_ms(250);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert_eq!(model.preview_frame(), 1);
    assert_eq!(model.visible_frame(), 0);
    assert!(world.has::<VisualDirty>(preview));
    assert!(!world.has::<VisualDirty>(surface));
}

#[test]
fn mirrored_stitches_settle_without_trailing_threads_or_extra_edits() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    let surface = app.world.find_by_id("pixel_surface").unwrap();
    let model = app
        .world
        .get::<PixelSurface>(surface)
        .unwrap()
        .model
        .clone();
    app.advance_ms(16);
    app.render().unwrap();
    model.select_color(12);
    model.toggle_mirror();
    model.paint_cell(0, 0);
    for frame in 0..12 {
        app.advance_ms(16);
        app.render_dirty().unwrap();
        let stitches = app.world.resource::<super::motion::Stitches>().unwrap();
        let left = stitches.phase(0, 0);
        assert_eq!(left, stitches.phase(11, 0));
        assert_eq!(left.is_some(), frame < 10, "frame {frame}");
        assert!(stitches.phase(1, 0).is_none());
        let partial = app.backend.pixels().to_vec();
        app.render().unwrap();
        assert!(partial == app.backend.pixels(), "stitch {frame}");
    }
    assert_eq!(with_model(&app.world, PixelModel::history_len), 1);
}

#[test]
fn drawing_across_a_corner_preserves_each_needle_and_its_reflection() {
    let mut model = PixelModel::default();
    model.toggle_mirror();
    let mut stitches = super::motion::Stitches::loaded(model.frame(), model.selected_frame());
    model.begin_stroke(0, 0);
    stitches.update(&model);
    stitches.advance(60);
    model.continue_stroke(2, 0);
    stitches.update(&model);
    assert_eq!(stitches.direction(1, 0), (1, 0));
    assert_eq!(stitches.direction(10, 0), (-1, 0));
    assert!(stitches.phase(0, 0) > stitches.phase(1, 0));
    stitches.advance(50);
    model.continue_stroke(2, 2);
    stitches.update(&model);
    for x in [2, 9] {
        assert_eq!(stitches.direction(x, 1), (0, 1));
    }
    assert_eq!(stitches.direction(1, 0), (1, 0));
    stitches.advance(50);
    assert!(stitches.phase(0, 0).is_none());
    assert!(stitches.phase(1, 0).is_some());
    model.end_stroke(false);
    assert_eq!(model.history_len(), 1);
    stitches.advance(120);
    assert!(stitches.phase(2, 2).is_none());
}

#[test]
fn embroidery_controls_share_the_editors_selection_and_never_cover_the_frame() {
    use super::state::ToolKey;
    use crate::gallery::play::pixel::{PixelModal, PixelTool};

    let mut world = fixture();
    let surface = world.find_by_id("pixel_surface").unwrap();
    let model = world.get::<PixelSurface>(surface).unwrap().model.clone();
    let frame = model.selected_frame();
    assert_eq!(world.query::<ToolKey>().collect().len(), 4);
    for id in ["pixel_tool_erase", "pixel_tool_mirror", "pixel_tool_onion"] {
        let target = world.find_by_id(id).unwrap();
        assert!(trigger(
            &mut world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target
            }
        ));
    }
    assert_eq!(model.tool(), PixelTool::Erase);
    assert!(model.mirror() && model.onion());
    model.open_clear();
    crate::core::reactive::flush_signal_dirty(&mut world);
    let target = world.find_by_id("pixel_clear_cancel").unwrap();
    assert!(trigger(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target
        }
    ));
    assert_eq!(model.modal(), PixelModal::None);
    assert_eq!(model.selected_frame(), frame);
}

#[test]
fn pressing_play_only_paints_inside_the_damaged_button_at_fractional_scale() {
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use crate::surface::framebuf::FramebufSurface;
    let surface = FramebufSurface::builder(600, 400, |_, _| {})
        .scale(Fixed::from_ratio(5, 4))
        .build();
    let mut app = App::new(surface);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.advance_ms(120);
    app.render().unwrap();

    let x = Fixed::from_int(423);
    let y = Fixed::from_int(50);
    let mut partial = app.backend.pixels().to_vec();
    for event in [
        InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 0,
            button: PointerButton::Primary,
            x,
            y,
        },
        InputEvent::PointerUp {
            kind: PointerKind::Touch,
            id: 0,
            button: PointerButton::Primary,
            x,
            y,
        },
    ] {
        app.send_input(event);
        app.advance_ms(16);
        app.render_dirty().unwrap();
        assert!(app.backend.pixels() != partial);
        partial.copy_from_slice(app.backend.pixels());
        app.render().unwrap();
        assert!(
            app.backend.pixels() == partial,
            "stale thread at the edge of the play key"
        );
    }
    assert!(with_model(&app.world, PixelModel::playing));
}
