use mirui::app::{App, AppConfig};
use mirui::core::model::SharedValue;
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::{Entity, World};
use mirui::input::event::dispatch_input;
use mirui::input::event::gesture::{GestureEvent, GestureSystem};
use mirui::input::event::hit_test::hit_test;
use mirui::input::event::input::InputEvent;
use mirui::model;
use mirui::render::{DrawCommand, DrawRequest, RenderError, RenderRoute, Renderer};
use mirui::surface::FramebufferAccess;
use mirui::surface::framebuf::FramebufSurface;
use mirui::text::{TextLayoutCapacity, WorkspaceCapacity};
use mirui::types::{Color, Dimension, Fixed, Viewport};
use mirui::ui;
use mirui::ui::render_system;
use mirui::ui::widgets::Text;
use mirui::ui::{ComputedRect, branch};

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;
use tracking_allocator::tracked_allocations;

const FIRST_COLOR: Color = Color::rgb(241, 31, 42);
const SECOND_COLOR: Color = Color::rgb(27, 88, 239);

#[model]
struct Mode {
    #[observe]
    selected: u8,
}

#[model]
impl Mode {
    fn select(&mut self, selected: u8) {
        self.selected = selected;
    }
}

#[model]
struct BranchState {
    #[observe]
    selected: bool,
    #[observe]
    label: u8,
    first_taps: u32,
    second_taps: u32,
}

#[model]
impl BranchState {
    fn select(&mut self, selected: bool) {
        self.selected = selected;
    }

    fn set_label(&mut self, label: u8) {
        self.label = label;
    }

    fn tap_first(&mut self) {
        self.first_taps += 1;
    }

    fn tap_second(&mut self) {
        self.second_taps += 1;
    }

    fn tap_counts(&self) -> (u32, u32) {
        (self.first_taps, self.second_taps)
    }
}

fn dispatch_tap(world: &mut World, root: Entity, x: Fixed, y: Fixed, now_ms: u32) -> Entity {
    let target = hit_test(world, root, x, y, 128, 96).unwrap();
    dispatch_input(
        world,
        Some(root),
        &InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind: mirui::input::event::input::PointerKind::Mouse,
            id: 0,
            x,
            y,
        },
        now_ms,
        128,
        96,
    );
    dispatch_input(
        world,
        Some(root),
        &InputEvent::PointerUp {
            button: mirui::surface::PointerButton::Primary,
            kind: mirui::input::event::input::PointerKind::Mouse,
            id: 0,
            x,
            y,
        },
        now_ms + 50,
        128,
        96,
    );
    let event = world
        .resource_mut::<GestureSystem>()
        .unwrap()
        .events
        .buffer
        .pop()
        .unwrap();
    assert!(matches!(event, GestureEvent::Tap { target: tapped, .. } if tapped == target));
    {
        mirui::__macro_support::dispatch_entity_gesture(world, &event, now_ms + 50).unwrap();
        mirui::__macro_support::flush_entity_events(world).unwrap();
    };
    target
}

#[derive(Default)]
struct FillColors(Vec<Color>);

impl Renderer for FillColors {
    type TargetState = ();

    fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        Ok(RenderRoute::Native)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        if let DrawCommand::Fill { color, .. } = request.command {
            self.0.push(*color);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

fn rendered_fills_and_hit(world: &mut World, root: Entity) -> (Vec<Color>, Option<Entity>) {
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    render_system::try_update_layout(world, root, &viewport).unwrap();
    let hit = hit_test(world, root, 8.into(), 8.into(), 64, 64);
    let mut fills = FillColors::default();
    render_system::render(world, root, &viewport, &mut fills).unwrap();
    (fills.0, hit)
}

#[test]
fn observed_model_switches_cached_match_paint_and_hit_target_in_both_directions() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let mode = app.add_model(Mode { selected: 0 }).finish();
    let selection = mode.share();

    app.compose(root, |cx| {
        ui! {
            Column (width: Dimension::px(64), height: Dimension::px(64)) {
                match ${ selection.selected() } {
                    0 => {
                        View (
                            id: "first",
                            width: 32,
                            height: 32,
                            bg_color: FIRST_COLOR
                        ) on Tap { }
                    }
                    _ => {
                        View (
                            id: "second",
                            width: 32,
                            height: 32,
                            bg_color: SECOND_COLOR
                        ) on Tap { }
                        View (
                            id: "second_extra",
                            width: 32,
                            height: 32,
                            bg_color: SECOND_COLOR
                        ) on Tap { }
                    }
                }
            }
        };
    });

    let first = app.world.find_by_id("first").unwrap();
    let second = app.world.find_by_id("second").unwrap();

    let (fills, hit) = rendered_fills_and_hit(&mut app.world, root);
    assert!(fills.contains(&FIRST_COLOR));
    assert!(!fills.contains(&SECOND_COLOR));
    assert_eq!(hit, Some(first));

    let model_allocations = tracked_allocations(|| mode.select(1));
    let flush_allocations = tracked_allocations(|| flush_signal_dirty(&mut app.world));
    let layout_allocations = tracked_allocations(|| {
        render_system::try_update_layout(&mut app.world, root, &Viewport::new(64, 64, Fixed::ONE))
            .unwrap();
    });
    let hit_allocations = tracked_allocations(|| {
        assert_eq!(
            hit_test(&app.world, root, 8.into(), 8.into(), 64, 64),
            Some(second)
        );
    });
    assert_eq!(
        (
            model_allocations,
            flush_allocations,
            layout_allocations,
            hit_allocations
        ),
        (0, 0, 0, 0),
        "first retained branch switch allocated"
    );
    let (fills, hit) = rendered_fills_and_hit(&mut app.world, root);
    assert!(!fills.contains(&FIRST_COLOR));
    assert!(fills.contains(&SECOND_COLOR));
    assert_eq!(hit, Some(second));
    assert!(branch::is_effectively_hidden(&app.world, first));

    let switch_back_allocations = tracked_allocations(|| {
        mode.select(0);
        flush_signal_dirty(&mut app.world);
        render_system::try_update_layout(&mut app.world, root, &Viewport::new(64, 64, Fixed::ONE))
            .unwrap();
        assert_eq!(
            hit_test(&app.world, root, 8.into(), 8.into(), 64, 64),
            Some(first)
        );
    });
    assert_eq!(
        switch_back_allocations, 0,
        "retained branch return allocated"
    );
    let (fills, hit) = rendered_fills_and_hit(&mut app.world, root);
    assert!(fills.contains(&FIRST_COLOR));
    assert!(!fills.contains(&SECOND_COLOR));
    assert_eq!(hit, Some(first));
    assert!(branch::is_effectively_hidden(&app.world, second));
    assert_eq!(app.world.find_by_id("first"), Some(first));
    assert_eq!(app.world.find_by_id("second"), Some(second));
    assert!(app.world.is_alive(first));
    assert!(app.world.is_alive(second));
}

#[test]
fn first_nested_bounded_text_branch_switch_reuses_full_frame_storage() {
    let capacity = TextLayoutCapacity {
        layout_slots: 6,
        measurements: 6,
        lines: 24,
        runs: 40,
        glyphs: 64,
        carets: 96,
        workspace: WorkspaceCapacity {
            runs: 16,
            glyphs: 32,
            scratch_glyphs: 32,
            lines: 16,
        },
    };
    let mut app = App::builder(FramebufSurface::headless(128, 96))
        .with_config(AppConfig::default().with_text_layout_capacity(capacity))
        .build();
    let root = app.spawn_root().id();
    let mode = app.add_model(Mode { selected: 0 }).finish();
    let selection = mode.share();
    let deep_label = mode.share();

    app.compose(root, |cx| {
        ui! {
            Column (width: 128, height: 96) {
                match ${ selection.selected() } {
                    0 => {
                        Text (
                            "SHALLOW",
                            id: "shallow_text",
                            capacity: 8,
                            width: 128,
                            height: 16,
                            font_size: 8,
                            bg_color: FIRST_COLOR
                        ) on Tap { }
                    }
                    _ => {
                        Column (width: 128, height: 32) {
                            Column (width: 128, height: 32) {
                                Text (
                                    text: ${ format_args!("DEEP {:03}", deep_label.selected()) },
                                    id: "deep_text",
                                    capacity: 8,
                                    width: 128,
                                    height: 16,
                                    font_size: 8,
                                    bg_color: SECOND_COLOR
                                ) on Tap { }
                                Text (
                                    "SECOND",
                                    capacity: 8,
                                    width: 128,
                                    height: 16,
                                    font_size: 8
                                )
                            }
                        }
                    }
                }
                Text ("TAIL", id: "tail_text", width: 128, height: 16, font_size: 8)
            }
        };
    });

    let shallow = app.world.find_by_id("shallow_text").unwrap();
    let deep = app.world.find_by_id("deep_text").unwrap();
    let tail = app.world.find_by_id("tail_text").unwrap();
    app.render().unwrap();
    let shallow_frame = app
        .backend
        .framebuffer()
        .read_pixels()
        .expect("read pixels")
        .bytes()
        .to_vec();
    assert_eq!(
        app.world.get::<ComputedRect>(tail).unwrap().0.y,
        Fixed::from_int(16)
    );
    assert_eq!(
        hit_test(&app.world, root, 8.into(), 8.into(), 128, 96),
        Some(shallow)
    );

    let action_allocations = tracked_allocations(|| mode.select(1));
    let notify_allocations = tracked_allocations(|| flush_signal_dirty(&mut app.world));
    let render_allocations = tracked_allocations(|| app.render_dirty().unwrap());
    let hit_allocations = tracked_allocations(|| {
        assert_eq!(
            hit_test(&app.world, root, 8.into(), 8.into(), 128, 96),
            Some(deep)
        );
    });
    assert_eq!(
        (
            action_allocations,
            notify_allocations,
            render_allocations,
            hit_allocations
        ),
        (0, 0, 0, 0),
        "first nested bounded text branch switch allocated"
    );
    let deep_frame = app
        .backend
        .framebuffer()
        .read_pixels()
        .expect("read pixels")
        .bytes()
        .to_vec();
    assert_ne!(deep_frame, shallow_frame);
    let text = app.world.get::<Text>(deep).unwrap();
    assert_eq!(text.capacity(), Some(8));
    assert_eq!(text.resolve(app.world.resource()), "DEEP 001");
    assert_eq!(
        app.world.get::<ComputedRect>(tail).unwrap().0.y,
        Fixed::from_int(32)
    );
    assert!(app.world.is_alive(shallow));
    assert!(app.world.is_alive(deep));

    let action_allocations = tracked_allocations(|| mode.select(0));
    let notify_allocations = tracked_allocations(|| flush_signal_dirty(&mut app.world));
    let render_allocations = tracked_allocations(|| app.render_dirty().unwrap());
    let hit_allocations = tracked_allocations(|| {
        assert_eq!(
            hit_test(&app.world, root, 8.into(), 8.into(), 128, 96),
            Some(shallow)
        );
    });
    assert_eq!(
        (
            action_allocations,
            notify_allocations,
            render_allocations,
            hit_allocations
        ),
        (0, 0, 0, 0),
        "nested bounded text branch return allocated"
    );
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .expect("read pixels")
            .bytes(),
        shallow_frame
    );
    assert_eq!(
        app.world.get::<ComputedRect>(tail).unwrap().0.y,
        Fixed::from_int(16)
    );
    assert_eq!(app.world.find_by_id("shallow_text"), Some(shallow));
    assert_eq!(app.world.find_by_id("deep_text"), Some(deep));
}

#[test]
fn cached_branch_routes_taps_and_reveals_hidden_state_without_rebuilding() {
    let capacity = TextLayoutCapacity {
        layout_slots: 4,
        measurements: 4,
        lines: 16,
        runs: 24,
        glyphs: 48,
        carets: 64,
        workspace: WorkspaceCapacity {
            runs: 12,
            glyphs: 24,
            scratch_glyphs: 24,
            lines: 12,
        },
    };
    let mut app = App::builder(FramebufSurface::headless(128, 96))
        .with_config(AppConfig::default().with_text_layout_capacity(capacity))
        .build();
    let root = app.spawn_root().id();
    let state = app
        .add_model(BranchState {
            selected: false,
            label: 1,
            first_taps: 0,
            second_taps: 0,
        })
        .finish();
    let selection = state.share();
    let label = state.share();
    let first_action = state.share();
    let second_action = state.share();

    app.compose(root, |cx| {
        ui! {
            Column (width: 128, height: 96) {
                match ${ selection.selected() } {
                    false => {
                        Text (
                            "FIRST",
                            id: "branch_first",
                            capacity: 10,
                            width: 128,
                            height: 16,
                            font_size: 8,
                            bg_color: FIRST_COLOR
                        ) on Tap { first_action.tap_first(); }
                    }
                    true => {
                        Text (
                            text: ${ format_args!("SECOND {:03}", label.label()) },
                            id: "branch_second",
                            capacity: 10,
                            width: 128,
                            height: 16,
                            font_size: 8,
                            bg_color: SECOND_COLOR
                        ) on Tap { second_action.tap_second(); }
                    }
                }
            }
        };
    });

    let first = app.world.find_by_id("branch_first").unwrap();
    let second = app.world.find_by_id("branch_second").unwrap();
    app.render().unwrap();
    assert!(branch::is_effectively_hidden(&app.world, second));
    assert_eq!(
        dispatch_tap(&mut app.world, root, 8.into(), 8.into(), 0),
        first
    );
    assert_eq!(state.tap_counts(), (1, 0));

    state.set_label(7);
    flush_signal_dirty(&mut app.world);
    app.render_dirty().unwrap();
    assert_eq!(state.tap_counts(), (1, 0));
    assert_eq!(
        hit_test(&app.world, root, 8.into(), 8.into(), 128, 96),
        Some(first)
    );

    let action_allocations = tracked_allocations(|| state.select(true));
    let notify_allocations = tracked_allocations(|| flush_signal_dirty(&mut app.world));
    let render_allocations = tracked_allocations(|| app.render_dirty().unwrap());
    assert_eq!(
        (action_allocations, notify_allocations, render_allocations),
        (0, 0, 0),
        "first cached branch reveal allocated"
    );
    assert!(branch::is_effectively_hidden(&app.world, first));
    assert_eq!(
        app.world
            .get::<Text>(second)
            .unwrap()
            .resolve(app.world.resource()),
        "SECOND 007"
    );
    assert_eq!(
        dispatch_tap(&mut app.world, root, 8.into(), 8.into(), 1_000),
        second
    );
    assert_eq!(state.tap_counts(), (1, 1));

    state.select(false);
    flush_signal_dirty(&mut app.world);
    app.render_dirty().unwrap();
    assert_eq!(
        dispatch_tap(&mut app.world, root, 8.into(), 8.into(), 2_000),
        first
    );
    assert_eq!(state.tap_counts(), (2, 1));
    dispatch_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind: mirui::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 8.into(),
            y: 8.into(),
        },
        3_000,
        128,
        96,
    );
    state.select(true);
    flush_signal_dirty(&mut app.world);
    state.select(false);
    flush_signal_dirty(&mut app.world);
    dispatch_input(
        &mut app.world,
        Some(root),
        &InputEvent::PointerUp {
            button: mirui::surface::PointerButton::Primary,
            kind: mirui::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 8.into(),
            y: 8.into(),
        },
        3_050,
        128,
        96,
    );
    assert!(
        !app.world
            .resource::<GestureSystem>()
            .unwrap()
            .events
            .buffer
            .iter()
            .any(|event| matches!(event, GestureEvent::Tap { .. })),
        "a press cannot survive hiding and revealing its cached branch"
    );
    assert_eq!(app.world.find_by_id("branch_first"), Some(first));
    assert_eq!(app.world.find_by_id("branch_second"), Some(second));
}
