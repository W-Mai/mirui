use super::art::{Artwork, finish_render};
#[cfg(feature = "audio")]
use super::audio::audio_bank;
use super::board::{MarbleBoard, board_render, event_point, paint_play_board};
use super::painter::BoardPainter;
use super::scenes::scene_board_render;
use super::settings::{ruler_render, settings_panel_render};
use super::shell::build_widgets;
use super::{TEXT_LAYOUT_CAPACITY, VIEWPORT, marble_tick_system, setup_app};
#[cfg(feature = "audio")]
use crate::audio::{AudioHandle, AudioOutputState};
use crate::ecs::{DeltaTimeMs, SystemScheduler, World};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::change::ChangeSet;
use crate::gallery::play::marble::{Field, MarbleModel, MarbleModelHandle, Page, THEMES};
use crate::input::event::gesture::GestureEvent;
use crate::prelude::*;
use crate::types::{Fixed64, Transform};
use crate::ui::ComputedRect;
#[cfg(feature = "audio")]
use crate::ui::Hidden;
use crate::ui::branch::is_hidden_in_tree;
use crate::ui::view::ViewRegistry;
use crate::ui::widgets::{Button, Slider, Switch, Text};
use crate::ui::{Children, IdMap};

const BOARD_WIDTH: i32 = Field::REFERENCE.width;
const BOARD_HEIGHT: i32 = Field::REFERENCE.height;

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

#[crate::model]
struct BoardSelection {
    #[observe]
    marker: u8,
}

#[crate::model]
impl BoardSelection {
    fn set_marker(&mut self, marker: u8) {
        self.marker = marker;
    }
}

#[crate::component]
struct MultiSourceMarbleBoard {
    game: model!(MarbleModel),
    selection: model!(BoardSelection),
}

#[crate::view(
    component = MultiSourceMarbleBoard,
    name = "MultiSourceMarbleBoard",
    priority = 60
)]
fn multi_source_board_render(
    game: model!(component.game, watch(visual_revision)),
    selection: model!(component.selection, watch(marker)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), BOARD_WIDTH, BOARD_HEIGHT);
    let mut painter = BoardPainter::new(paint, transform);
    paint_play_board(&mut painter, game, &art);
    painter.fill(
        Rect::new(16, 16, 24, 24),
        if selection.marker == 0 {
            Color::rgb(245, 20, 30)
        } else {
            Color::rgb(20, 230, 80)
        },
        Fixed::ONE,
    );
}

fn fixture() -> TestApp {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    app.add_resource(Artwork::load());
    app.with_widget(finish_render::view());
    app.with_widget(super::art::sky_render::view());
    app.with_widget(super::shell::meter_render::view());
    app.with_widget(board_render::view())
        .with_widget(scene_board_render::view())
        .with_widget(settings_panel_render::view())
        .with_widget(ruler_render::view());
    let model = app.add_model(MarbleModel::new()).finish();
    #[cfg(feature = "audio")]
    {
        let core = crate::audio::SharedAudioCore::new(crate::audio::AudioBus::<32>::new());
        app.add_resource(crate::audio::SharedAudioCore::handle(&core));
        app.add_resource(core.state_signal());
        app.add_resource(core);
    }
    let root = app.spawn_root().layout(LayoutStyle::default()).id();
    #[cfg(feature = "audio")]
    let audio = app.world.resource::<AudioHandle>().cloned();
    #[cfg(feature = "audio")]
    app.compose(root, build_widgets(model.clone(), audio));
    #[cfg(not(feature = "audio"))]
    app.compose(root, build_widgets(model.clone()));
    app.add_resource(model);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(app.world.get::<Children>(root).is_some());
    app
}

fn trigger_board_event(world: &mut World, event: &GestureEvent) -> bool {
    {
        let decision = crate::__macro_support::dispatch_entity_gesture(world, event, 0).unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
        decision == crate::input::event::BubbleControl::Prevent
    }
}

#[test]
fn bound_tick_uses_delta_time_and_zero_elapsed_is_idle() {
    let mut app = fixture();
    let world = &mut app.world;
    let model = world.resource::<MarbleModelHandle>().unwrap().clone();
    let mut scheduler = SystemScheduler::new();
    scheduler.add(marble_tick_system::system(model.clone()));

    let revision = model.visual_revision();
    world.insert_resource(DeltaTimeMs(60));
    scheduler.run_all(world).unwrap();
    assert!(model.visual_revision() > revision);

    let revision = model.visual_revision();
    world.insert_resource(DeltaTimeMs(0));
    scheduler.run_all(world).unwrap();
    assert_eq!(model.visual_revision(), revision);
}

#[test]
fn composition_uses_real_text_and_button_widgets() {
    let app = fixture();
    let world = &app.world;
    assert!(world.query::<Text>().collect().len() >= 4);
    assert!(world.query::<Button>().collect().len() >= 6);
    assert_eq!(world.query::<MarbleBoard>().collect().len(), 1);
    for (id, capacity) in [
        ("marble_pause", 4),
        #[cfg(feature = "audio")]
        ("marble_record", 12),
        ("marble_status", 48),
        ("marble_setting_gravity", 18),
        ("marble_setting_bpm", 16),
        ("marble_readout", 48),
        ("marble_pitch", 4),
        ("marble_timbre", 6),
    ] {
        let text = world.get::<Text>(world.find_by_id(id).unwrap()).unwrap();
        assert_eq!(text.capacity(), Some(capacity), "{id}");
        assert!(text.has_valid_content(), "{id}");
        assert_eq!(text.last_content_error(), None, "{id}");
    }
}

#[test]
fn default_event_storage_routes_controls_through_real_setup() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    assert!(app.find_by_id("marble_audio").is_none());
    assert!(app.find_by_id("marble_record").is_none());
    let board = app.world.find_by_id("marble_play_board").unwrap();
    let model = app.world.get::<MarbleBoard>(board).unwrap().model.clone();
    model.set_page(Page::Settings);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    let bpm = app.world.find_by_id("marble_setting_bpm_control").unwrap();
    let trails = app
        .world
        .find_by_id("marble_setting_trails_control")
        .unwrap();
    let previous = model.bpm();
    let previous_trails = model.trails();
    crate::input::event::emission::submit_if_listened(
        &mut app.world,
        bpm,
        crate::ui::widgets::slider::ValueChanged {
            old: Fixed::from_int(i32::from(previous)),
            new: Fixed::from_int(128),
        },
    )
    .unwrap();
    crate::input::event::emission::submit_if_listened(
        &mut app.world,
        trails,
        crate::ui::widgets::switch::Toggled {
            now: !previous_trails,
        },
    )
    .unwrap();
    assert_eq!(crate::ui::delivery::flush(&mut app.world), Ok(2));
    assert_eq!(model.bpm(), 128);
    assert_eq!(model.trails(), !previous_trails);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<Slider>(bpm).unwrap().value,
        Fixed::from_int(128)
    );
    assert_eq!(
        app.world.get::<Switch>(trails).unwrap().on,
        !previous_trails
    );
}

#[test]
fn declared_text_layout_capacity_covers_page_switches() {
    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        VIEWPORT.0, VIEWPORT.1,
    ))
    .config(
        crate::app::AppConfig::default()
            .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
    )
    .build();
    #[cfg(feature = "audio")]
    app.add_plugin(crate::app::plugins::AudioPlugin::new(
        crate::audio::SilentAudioSink::default(),
        audio_bank(),
    ));
    let reserved = crate::text::layout::TextLayoutCache::try_new_bounded(
        crate::text::TextLayoutLimits::EMBEDDED,
        TEXT_LAYOUT_CAPACITY,
        crate::text::TextEngine::FULL,
    )
    .unwrap()
    .resident_bytes();
    assert!(reserved <= crate::text::TextLayoutLimits::EMBEDDED.cache_bytes);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.prepare_text_layout().unwrap();
    let model = app
        .world
        .query::<MarbleBoard>()
        .iter()
        .next()
        .unwrap()
        .1
        .model
        .clone();

    app.render().unwrap();
    #[cfg(feature = "audio")]
    {
        let audio = app.audio().unwrap();
        assert!(audio.set_muted(false));
        app.render_dirty().unwrap();
        assert!(audio.set_muted(true));
        app.render_dirty().unwrap();
        assert_eq!(app.last_text_layout_failure(), None);
    }
    for page in [
        Page::Edit,
        Page::Scenes,
        Page::Settings,
        Page::Play,
        Page::Settings,
        Page::Edit,
    ] {
        model.set_page(page);
        crate::core::reactive::flush_signal_dirty(&mut app.world);
        app.render_dirty().unwrap();
        assert_eq!(app.last_text_layout_failure(), None);
        if page == Page::Edit {
            model.set_inspector(true);
        } else if page == Page::Settings {
            model.set_bpm(Fixed64::from_int(160));
        } else {
            continue;
        }
        crate::core::reactive::flush_signal_dirty(&mut app.world);
        app.render_dirty().unwrap();
        assert_eq!(app.last_text_layout_failure(), None);
        if page == Page::Edit {
            model.adjust_pitch(1);
            crate::core::reactive::flush_signal_dirty(&mut app.world);
            app.render_dirty().unwrap();
            model.cycle_timbre();
            crate::core::reactive::flush_signal_dirty(&mut app.world);
            app.render_dirty().unwrap();
            assert_eq!(app.last_text_layout_failure(), None);
        }
    }
}

#[test]
fn first_page_switch_keeps_dirty_storage_capacity_and_updates_output() {
    use crate::input::event::hit_test::hit_test;
    use crate::surface::FramebufferAccess;
    use crate::ui::dirty::Dirty;

    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);

    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.prepare_text_layout().unwrap();
    let model = app
        .world
        .query::<MarbleBoard>()
        .iter()
        .next()
        .unwrap()
        .1
        .model
        .clone();
    let properties = app.world.find_by_id("marble_properties").unwrap();
    let slots = app.world.allocated_entity_slots() as usize;
    let prepared = app
        .world
        .storage::<Dirty>()
        .unwrap()
        .reserved_entity_capacity();
    assert!(prepared.0 >= slots);
    assert!(prepared.1 >= slots);

    app.render().unwrap();
    let play_pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .iter()
        .fold(0u64, |hash, byte| {
            hash.wrapping_mul(16777619) ^ *byte as u64
        });
    let before = app
        .world
        .storage::<Dirty>()
        .unwrap()
        .reserved_entity_capacity();
    assert!(is_hidden_in_tree(&app.world, properties));

    model.set_page(Page::Edit);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    let after = app
        .world
        .storage::<Dirty>()
        .unwrap()
        .reserved_entity_capacity();
    assert_eq!(after, before);
    assert!(!is_hidden_in_tree(&app.world, properties));

    app.render_dirty().unwrap();
    let edit_pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .iter()
        .fold(0u64, |hash, byte| {
            hash.wrapping_mul(16777619) ^ *byte as u64
        });
    assert_ne!(edit_pixels, play_pixels);
    let rect = app
        .world
        .get::<crate::ui::ComputedRect>(properties)
        .unwrap()
        .0;
    let half = Fixed::from_ratio(1, 2);
    assert_eq!(
        hit_test(
            &app.world,
            root,
            rect.x + rect.w * half,
            rect.y + rect.h * half,
            VIEWPORT.0,
            VIEWPORT.1,
        ),
        Some(properties)
    );
}

#[test]
fn marble_boards_share_only_their_bound_model_instance() {
    use crate::ui::dirty::VisualDirty;

    let mut app = App::headless(480, 320);

    app.add_resource(Artwork::load());
    app.with_widget(finish_render::view());
    app.with_widget(super::art::sky_render::view());
    app.with_widget(super::shell::meter_render::view());
    app.with_widget(board_render::view());
    let shared = app.add_model(MarbleModel::new()).finish();
    let separate = app.add_model(MarbleModel::new()).finish();
    let board_layout = LayoutStyle {
        width: Dimension::px(150),
        height: Dimension::px(BOARD_HEIGHT),
        ..LayoutStyle::default()
    };
    let host = app.spawn_root().id();
    let (root, boards): (_, [_; 3]) = app.compose(host, |tree| {
        tree.children(Style::default(), |row| {
            core::array::from_fn(|_| {
                row.spawn(Style {
                    layout: board_layout,
                    ..Style::default()
                })
            })
        })
    });
    app.set_root(root);
    for (index, board) in boards.into_iter().enumerate() {
        app.world.insert(
            board,
            MarbleBoard {
                model: if index == 2 {
                    separate.clone()
                } else {
                    shared.clone()
                },
            },
        );
    }
    ViewRegistry::reconcile_observations(&mut app.world);
    for board in boards {
        app.world.remove::<VisualDirty>(board);
    }

    shared.set_page(Page::Edit);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(boards[0]));
    assert!(app.world.has::<VisualDirty>(boards[1]));
    assert!(!app.world.has::<VisualDirty>(boards[2]));
    for board in boards {
        app.world.remove::<VisualDirty>(board);
    }

    separate.set_page(Page::Scenes);
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(boards[0]));
    assert!(!app.world.has::<VisualDirty>(boards[1]));
    assert!(app.world.has::<VisualDirty>(boards[2]));
}

#[test]
fn marble_board_pixels_follow_only_their_bound_model() {
    use crate::render::texture::ColorFormat;
    use crate::surface::FramebufferAccess;
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::layout::FlexDirection;
    use alloc::vec::Vec;

    fn board_pixels(buf: &[u8], stride: usize) -> [Vec<u8>; 3] {
        core::array::from_fn(|board| {
            let mut pixels = Vec::with_capacity(480 * BOARD_HEIGHT as usize * 4);
            for y in 0..BOARD_HEIGHT as usize {
                let start = y * stride + board * 480 * 4;
                pixels.extend_from_slice(&buf[start..start + 480 * 4]);
            }
            pixels
        })
    }

    let backend = FramebufSurface::builder(1440, BOARD_HEIGHT as _, |_, _| {})
        .format(ColorFormat::RGBA8888)
        .build();
    let mut app = App::new(backend);
    app.add_resource(Artwork::load());
    app.with_widget(finish_render::view());
    app.with_widget(super::art::sky_render::view());
    app.with_widget(super::shell::meter_render::view());
    app.with_widget(board_render::view());
    let shared = app.add_model(MarbleModel::new()).finish();
    let separate = app.add_model(MarbleModel::new()).finish();
    let board_layout = LayoutStyle {
        width: Dimension::px(480),
        height: Dimension::px(BOARD_HEIGHT),
        ..LayoutStyle::default()
    };
    let host = app.spawn_root().id();
    let (root, boards): (_, [_; 3]) = app.compose(host, |tree| {
        tree.children(
            Style {
                layout: LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::px(1440),
                    height: Dimension::px(BOARD_HEIGHT),
                    ..LayoutStyle::default()
                },
                ..Style::default()
            },
            |row| {
                core::array::from_fn(|_| {
                    row.spawn(Style {
                        layout: board_layout,
                        ..Style::default()
                    })
                })
            },
        )
    });
    app.set_root(root);
    for (slot, board) in boards.into_iter().enumerate() {
        app.world.insert(
            board,
            MarbleBoard {
                model: if slot == 2 {
                    separate.clone()
                } else {
                    shared.clone()
                },
            },
        );
    }

    app.render().unwrap();
    app.world.clear_subtree_dirty(root);
    let texture = app.backend.framebuffer();
    let initial = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        initial[0] == initial[1],
        "shared boards start with equal pixels"
    );
    assert!(
        initial[0] == initial[2],
        "equal models start with equal pixels"
    );
    assert!(
        initial[0]
            .chunks_exact(4)
            .any(|pixel| pixel[..3] != [0, 0, 0])
    );

    shared.set_page(Page::Edit);
    app.render_dirty().unwrap();
    let texture = app.backend.framebuffer();
    let after_shared = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        after_shared[0] != initial[0],
        "shared model repaints its boards"
    );
    assert!(
        after_shared[0] == after_shared[1],
        "shared boards stay equal"
    );
    assert!(
        after_shared[2] == initial[2],
        "independent board stays untouched"
    );

    separate.reset_scene(1);
    app.render_dirty().unwrap();
    let texture = app.backend.framebuffer();
    let after_separate = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        after_separate[0] == after_shared[0],
        "shared board stays untouched"
    );
    assert!(
        after_separate[1] == after_shared[1],
        "shared board stays untouched"
    );
    assert!(
        after_separate[2] != after_shared[2],
        "independent model repaints"
    );
}

#[test]
fn independent_marble_boards_repaint_for_a_shared_selection_source() {
    use crate::render::texture::ColorFormat;
    use crate::surface::FramebufferAccess;
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::layout::FlexDirection;
    use alloc::vec::Vec;

    fn board_pixels(buf: &[u8], stride: usize) -> [Vec<u8>; 2] {
        core::array::from_fn(|board| {
            let mut pixels = Vec::with_capacity(480 * BOARD_HEIGHT as usize * 4);
            for y in 0..BOARD_HEIGHT as usize {
                let start = y * stride + board * 480 * 4;
                pixels.extend_from_slice(&buf[start..start + 480 * 4]);
            }
            pixels
        })
    }

    let backend = FramebufSurface::builder(960, BOARD_HEIGHT as _, |_, _| {})
        .format(ColorFormat::RGBA8888)
        .build();
    let mut app = App::new(backend);
    app.add_resource(Artwork::load());
    app.with_widget(multi_source_board_render::view());
    let first = app.add_model(MarbleModel::new()).finish();
    let second = app.add_model(MarbleModel::new()).finish();
    let selection = app.add_model(BoardSelection { marker: 0 }).finish();
    let board_layout = LayoutStyle {
        width: Dimension::px(480),
        height: Dimension::px(BOARD_HEIGHT),
        ..LayoutStyle::default()
    };
    let host = app.spawn_root().id();
    let (root, boards): (_, [_; 2]) = app.compose(host, |tree| {
        tree.children(
            Style {
                layout: LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::px(960),
                    height: Dimension::px(BOARD_HEIGHT),
                    ..LayoutStyle::default()
                },
                ..Style::default()
            },
            |row| {
                core::array::from_fn(|_| {
                    row.spawn(Style {
                        layout: board_layout,
                        ..Style::default()
                    })
                })
            },
        )
    });
    app.set_root(root);
    for (board, game) in boards.into_iter().zip([first.clone(), second.clone()]) {
        app.world.insert(
            board,
            MultiSourceMarbleBoard {
                game,
                selection: selection.clone(),
            },
        );
    }

    app.render().unwrap();
    app.world.clear_subtree_dirty(root);
    let texture = app.backend.framebuffer();
    let initial = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        initial[0] == initial[1],
        "equal models start with equal pixels"
    );

    selection.set_marker(1);
    app.render_dirty().unwrap();
    let texture = app.backend.framebuffer();
    let selected = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        selected[0] != initial[0],
        "shared selection repaints first board"
    );
    assert!(
        selected[1] != initial[1],
        "shared selection repaints second board"
    );
    assert!(
        selected[0] == selected[1],
        "shared selection keeps boards equal"
    );

    first.set_page(Page::Edit);
    app.render_dirty().unwrap();
    let texture = app.backend.framebuffer();
    let after_first_game = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        after_first_game[0] != selected[0],
        "first game repaints first board"
    );
    assert!(
        after_first_game[1] == selected[1],
        "second board stays untouched"
    );

    second.set_page(Page::Edit);
    app.render_dirty().unwrap();
    let texture = app.backend.framebuffer();
    let after_second_game = board_pixels(texture.read_pixels().unwrap().bytes(), texture.stride);
    assert!(
        after_second_game[0] == after_first_game[0],
        "first board stays untouched"
    );
    assert!(
        after_second_game[1] != after_first_game[1],
        "second game repaints second board"
    );
}

#[cfg(feature = "audio")]
#[test]
fn installed_model_routes_pad_sound_to_the_shared_audio_core() {
    use crate::audio::AudioCommand;

    let mut app = App::headless(480, 320);

    let core = crate::audio::SharedAudioCore::new(crate::audio::AudioBus::<32>::new());
    app.world
        .insert_resource(crate::audio::SharedAudioCore::handle(&core));
    app.world.insert_resource(core.state_signal());
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    assert_eq!(core.pop(), Some(AudioCommand::SetMasterGain(107)));
    assert_eq!(core.pop(), Some(AudioCommand::SetMuted(true)));

    let board = app.world.find_by_id("marble_play_board").unwrap();
    let model = app.world.get::<MarbleBoard>(board).unwrap().model.clone();
    model.adjust_pitch(1);
    assert!(matches!(core.pop(), Some(AudioCommand::Tone { .. })));
    assert!(matches!(core.pop(), Some(AudioCommand::Tone { .. })));
    assert_eq!(core.pop(), None);
}

#[test]
fn bound_controls_follow_page_selection_and_scene_reset() {
    let mut app = fixture();
    let world = &mut app.world;
    let properties = world.find_by_id("marble_properties").unwrap();
    let scene_label = world.find_by_id("marble_scene_0_name").unwrap();
    let gravity = world.find_by_id("marble_setting_gravity_control").unwrap();
    let bpm = world.find_by_id("marble_setting_bpm_control").unwrap();
    let pitch = world.find_by_id("marble_pitch").unwrap();
    assert!(is_hidden_in_tree(world, properties));
    assert!(is_hidden_in_tree(world, scene_label));

    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Edit);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(!is_hidden_in_tree(world, properties));

    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_inspector(true);
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .adjust_pitch(1);
    crate::core::reactive::flush_signal_dirty(world);
    let selected_pitch = world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .selected_pitch();
    assert_eq!(selected_pitch, 74);
    assert_eq!(
        world.get::<Text>(pitch).unwrap().resolve(world.resource()),
        "D5"
    );
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_inspector(false);

    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Scenes);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(is_hidden_in_tree(world, properties));
    assert!(!is_hidden_in_tree(world, scene_label));

    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .reset_scene(2);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(is_hidden_in_tree(world, scene_label));
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Settings);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(!is_hidden_in_tree(world, gravity));
    assert_eq!(
        world.get::<Slider>(gravity).unwrap().value,
        THEMES[2].gravity.to_fixed()
    );
    assert_eq!(
        world.get::<Slider>(bpm).unwrap().value,
        Fixed::from_int(128)
    );
}

#[test]
fn bound_readout_tracks_visual_only_hit_changes() {
    let mut app = fixture();
    let world = &mut app.world;
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .toggle_details();
    crate::core::reactive::flush_signal_dirty(world);
    let readout = world.find_by_id("marble_readout").unwrap();
    crate::core::model::ModelHandle::update(
        world.resource::<MarbleModelHandle>().unwrap(),
        |model| {
            model.hits += 1;
            ChangeSet::VISUAL
        },
    );
    crate::core::reactive::flush_signal_dirty(world);
    assert!(
        world
            .get::<Text>(readout)
            .unwrap()
            .resolve(world.resource())
            .contains("1 HIT")
    );
}

#[test]
fn bound_switches_update_without_widget_events() {
    let mut app = fixture();
    let world = &mut app.world;
    let trails = world.find_by_id("marble_setting_trails_control").unwrap();
    assert!(world.get::<Switch>(trails).unwrap().on);
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .toggle_trails();
    crate::core::reactive::flush_signal_dirty(world);
    assert!(!world.resource::<MarbleModelHandle>().unwrap().trails());
    assert!(is_hidden_in_tree(world, trails));
    assert!(world.get::<Switch>(trails).unwrap().on);
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Settings);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(!is_hidden_in_tree(world, trails));
    assert!(!world.get::<Switch>(trails).unwrap().on);
}

#[test]
fn nav_tap_updates_model_and_bound_page() {
    let mut app = fixture();
    let world = &mut app.world;
    let edit = world.find_by_id("marble_nav_edit").unwrap();
    let properties = world.find_by_id("marble_properties").unwrap();
    {
        crate::__macro_support::dispatch_entity_gesture(
            world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target: edit,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
    };
    crate::core::reactive::flush_signal_dirty(world);
    assert_eq!(
        world.resource::<MarbleModelHandle>().unwrap().page(),
        Page::Edit
    );
    assert!(!is_hidden_in_tree(world, properties));
}

#[test]
fn nav_pointer_tap_reaches_edit_after_layout() {
    use crate::input::event::gesture::GestureSystem;
    use crate::input::event::hit_test::hit_test;
    use crate::input::event::input::InputEvent;
    use crate::types::Viewport;
    use crate::ui::render_system;

    let mut app = App::headless(480, 320);

    app.world.insert_resource(IdMap::new());
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    render_system::try_update_layout(&mut app.world, root, &Viewport::new(480, 320, Fixed::ONE))
        .unwrap();

    let edit = app.world.find_by_id("marble_nav_edit").unwrap();
    let rect = app.world.get::<ComputedRect>(edit).unwrap().0;
    let x = rect.x + rect.w / Fixed::from_int(2);
    let y = rect.y + rect.h / Fixed::from_int(2);
    // The tabs sit in the top bar, above the board.
    assert!(rect.y + rect.h <= 28);
    assert_eq!(hit_test(&app.world, root, x, y, 480, 320), Some(edit));

    for (event, now) in [
        (
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x,
                y,
            },
            0,
        ),
        (
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x,
                y,
            },
            50,
        ),
    ] {
        crate::input::event::dispatch_input(&mut app.world, Some(root), &event, now, 480, 320);
    }
    let gestures: Vec<_> = app
        .world
        .resource_mut::<GestureSystem>()
        .unwrap()
        .events
        .drain()
        .collect();
    for gesture in gestures {
        {
            crate::__macro_support::dispatch_entity_gesture(&mut app.world, &gesture, 50).unwrap();
            crate::__macro_support::flush_entity_events(&mut app.world).unwrap();
        };
    }
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    let properties = app.world.find_by_id("marble_properties").unwrap();
    assert!(!is_hidden_in_tree(&app.world, properties));
}

#[cfg(feature = "audio")]
#[test]
fn audio_display_tracks_shared_controls() {
    let mut app = fixture();
    let world = &mut app.world;
    let audio = world.find_by_id("marble_audio").unwrap();
    crate::core::reactive::flush_signal_dirty(world);
    assert!(world.get::<Hidden>(audio).is_none());
    // Do not rely on transparent glyphs to hide labels under the icon.
    let icon_only = |w: &World| {
        assert!(
            w.get::<Text>(audio)
                .is_none_or(|label| label.resolve(w.resource()).is_empty())
        );
    };
    icon_only(world);
    assert_eq!(
        world.get::<Button>(audio).unwrap().normal_color,
        crate::ui::theme::ThemedColor::Raw(super::style::PANEL)
    );

    world
        .resource::<alloc::rc::Rc<crate::audio::SharedAudioCore<32>>>()
        .unwrap()
        .set_output_state(AudioOutputState::Ready);
    crate::core::reactive::flush_signal_dirty(world);
    icon_only(world);
    assert_eq!(
        world.get::<Button>(audio).unwrap().normal_color,
        crate::ui::theme::ThemedColor::Raw(super::style::CONTROL)
    );

    world.resource::<AudioHandle>().unwrap().set_muted(true);
    crate::core::reactive::flush_signal_dirty(world);
    icon_only(world);
    assert_eq!(
        world.get::<Button>(audio).unwrap().normal_color,
        crate::ui::theme::ThemedColor::Raw(super::settings::CLEAR)
    );
}

#[cfg(feature = "audio")]
#[test]
fn external_mute_updates_shared_state_without_playing_a_pad() {
    use crate::audio::AudioCommand;

    let mut app = fixture();
    let world = &mut app.world;
    let core = world
        .resource::<alloc::rc::Rc<crate::audio::SharedAudioCore<32>>>()
        .unwrap()
        .clone();
    world.resource::<AudioHandle>().unwrap().set_muted(true);
    assert!(
        world
            .resource::<AudioHandle>()
            .unwrap()
            .state()
            .unwrap()
            .muted
    );
    assert_eq!(core.pop(), Some(AudioCommand::SetMuted(true)));
    world.resource::<AudioHandle>().unwrap().set_muted(false);
    assert!(
        !world
            .resource::<AudioHandle>()
            .unwrap()
            .state()
            .unwrap()
            .muted
    );
    assert_eq!(core.pop(), Some(AudioCommand::SetMuted(false)));
    assert_eq!(core.pop(), None);

    let audio_button = world.find_by_id("marble_audio").unwrap();
    let tap = GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target: audio_button,
    };
    {
        crate::__macro_support::dispatch_entity_gesture(world, &tap, 0).unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
    };
    assert_eq!(core.pop(), Some(AudioCommand::SetMuted(true)));
    {
        crate::__macro_support::dispatch_entity_gesture(world, &tap, 0).unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
    };
    assert_eq!(core.pop(), Some(AudioCommand::SetMuted(false)));
    assert!(matches!(core.pop(), Some(AudioCommand::Tone { .. })));
}

#[test]
fn drag_cancel_reaches_transactional_model_path() {
    let mut app = fixture();
    let world = &mut app.world;
    let board = world.find_by_id("marble_play_board").unwrap();
    world.insert(
        board,
        ComputedRect(Rect::new(0, 52, BOARD_WIDTH, BOARD_HEIGHT)),
    );
    let original = crate::core::model::ModelHandle::read(
        world.resource::<MarbleModelHandle>().unwrap(),
        |model| model.selected_pad().pos,
    );
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Edit);
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragStart {
            x: original.x.to_fixed(),
            y: original.y.to_fixed(),
            target: board,
        }
    ));
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragMove {
            x: original.x.to_fixed() + Fixed::from_int(30),
            y: original.y.to_fixed(),
            dx: Fixed::from_int(30),
            dy: Fixed::ZERO,
            target: board,
        }
    ));
    world.remove::<ComputedRect>(board);
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragCancel {
            x: original.x.to_fixed() + Fixed::from_int(30),
            y: original.y.to_fixed(),
            target: board,
        }
    ));
    assert_eq!(
        crate::core::model::ModelHandle::read(
            world.resource::<MarbleModelHandle>().unwrap(),
            |model| model.selected_pad().pos,
        ),
        original
    );
}

#[test]
fn drag_end_commits_after_layout_component_is_removed() {
    let mut app = fixture();
    let world = &mut app.world;
    let board = world.find_by_id("marble_play_board").unwrap();
    world.insert(
        board,
        ComputedRect(Rect::new(0, 52, BOARD_WIDTH, BOARD_HEIGHT)),
    );
    let original = crate::core::model::ModelHandle::read(
        world.resource::<MarbleModelHandle>().unwrap(),
        |model| model.selected_pad().pos,
    );
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Edit);
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragStart {
            x: original.x.to_fixed(),
            y: original.y.to_fixed(),
            target: board,
        }
    ));
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragMove {
            x: original.x.to_fixed() + Fixed::from_int(20),
            y: original.y.to_fixed(),
            dx: Fixed::from_int(20),
            dy: Fixed::ZERO,
            target: board,
        }
    ));
    world.remove::<ComputedRect>(board);
    assert!(trigger_board_event(
        world,
        &GestureEvent::DragEnd {
            x: original.x.to_fixed() + Fixed::from_int(20),
            y: original.y.to_fixed(),
            vx: Fixed::ZERO,
            vy: Fixed::ZERO,
            target: board,
        }
    ));
    assert_eq!(
        crate::core::model::ModelHandle::read(
            world.resource::<MarbleModelHandle>().unwrap(),
            |model| model.selected_pad().pos.x,
        ),
        original.x + Fixed64::from_int(20)
    );
}

#[test]
fn pointer_mapping_reverses_centered_uniform_canvas_fit() {
    let rect = Rect::new(10, 20, 960, 600);
    let fit = fit_logical_canvas(rect, Transform::IDENTITY, BOARD_WIDTH, BOARD_HEIGHT);
    let painted = fit.apply_point(Point::new(120, 80));
    let mapped = event_point(Field::REFERENCE, rect, painted.x, painted.y).unwrap();

    assert_eq!(mapped.x, Fixed64::from_int(120));
    assert_eq!(mapped.y, Fixed64::from_int(132));
}

#[test]
fn tap_selects_a_pad_without_crossing_drag_threshold() {
    let mut app = fixture();
    let world = &mut app.world;
    let board = world.find_by_id("marble_play_board").unwrap();
    world.insert(
        board,
        ComputedRect(Rect::new(0, 52, BOARD_WIDTH, BOARD_HEIGHT)),
    );
    let target = crate::core::model::ModelHandle::read(
        world.resource::<MarbleModelHandle>().unwrap(),
        |model| model.pads[1].expect("second pad").pos,
    );
    assert!(trigger_board_event(
        world,
        &GestureEvent::Tap {
            x: target.x.to_fixed(),
            y: target.y.to_fixed(),
            target: board,
        }
    ));
    let model = world.resource::<MarbleModelHandle>().unwrap();
    assert_eq!(model.selected(), 1);
    assert!(crate::core::model::ModelHandle::read(model, |model| model
        .selected_pad()
        .pulse
        .is_positive()));
}

#[test]
fn scene_card_tap_loads_selected_preset() {
    let mut app = fixture();
    let world = &mut app.world;
    let card = world.find_by_id("marble_scene_card_2").unwrap();
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .set_page(Page::Scenes);
    crate::core::reactive::flush_signal_dirty(world);
    assert!(!is_hidden_in_tree(world, card));
    {
        crate::__macro_support::dispatch_entity_gesture(
            world,
            &GestureEvent::Tap {
                x: Fixed::from_int(340),
                y: Fixed::from_int(120),
                target: card,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
    };
    let model = world.resource::<MarbleModelHandle>().unwrap();
    assert_eq!(model.scene(), 2);
    assert_eq!(model.page(), Page::Play);
}

#[test]
fn toasts_replace_the_status_line_and_fit_the_embedded_layout() {
    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        VIEWPORT.0, VIEWPORT.1,
    ))
    .config(
        crate::app::AppConfig::default()
            .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
    )
    .build();
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    let model = app
        .world
        .query::<MarbleBoard>()
        .iter()
        .next()
        .unwrap()
        .1
        .model
        .clone();
    let status = |app: &TestApp| {
        app.world
            .get::<Text>(app.world.find_by_id("marble_status").unwrap())
            .unwrap()
            .resolve(app.world.resource())
            .into_owned()
    };
    assert_eq!(status(&app), "DRAG TO TILT · TAP A PAD");

    let mut seen = alloc::vec::Vec::new();
    let mut record = |app: &mut TestApp| {
        crate::core::reactive::flush_signal_dirty(&mut app.world);
        app.render_dirty().unwrap();
        assert_eq!(app.last_text_layout_failure(), None);
        seen.push(status(app));
    };
    for _ in 0..8 {
        model.drop_ball();
    }
    record(&mut app);
    model.toggle_recording();
    record(&mut app);
    model.set_page(Page::Edit);
    model.toggle_add_mode();
    record(&mut app);
    while model.pad_count() > 1 {
        model.remove_selected();
    }
    model.remove_selected();
    record(&mut app);
    assert_eq!(
        seen,
        [
            "MAXIMUM 8 MARBLES",
            "RECORDING 4 BARS · TAP THE PADS",
            "RECORDING 4 BARS · TAP THE PADS",
            "KEEP AT LEAST ONE PAD",
        ]
    );

    for _ in 0..30 {
        model.advance_ms(60);
    }
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(status(&app), "TAP EMPTY SPACE TO PLACE A PAD");
}

#[test]
fn the_board_takes_the_screen_between_two_slim_bars() {
    use crate::types::Viewport;
    use crate::ui::render_system;

    let mut app = App::headless(480, 320);
    app.world.insert_resource(IdMap::new());
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    render_system::try_update_layout(&mut app.world, root, &Viewport::new(480, 320, Fixed::ONE))
        .unwrap();
    let board = app.world.find_by_id("marble_play_board").unwrap();
    let rect = app.world.get::<ComputedRect>(board).unwrap().0;
    assert_eq!(rect, Rect::new(0, 28, 480, BOARD_HEIGHT));
    for id in ["marble_status_bar", "marble_tempo"] {
        let text = app.world.find_by_id(id).unwrap();
        let area = app.world.get::<ComputedRect>(text).unwrap().0;
        assert!(area.y >= 292, "{id} sits under the board");
    }
}

#[test]
fn chinese_mode_translates_the_bars_and_pages() {
    use crate::core::i18n::{I18n, Locale};

    let mut app = fixture();
    let world = &mut app.world;
    let text = |world: &World, id: &'static str| {
        world
            .get::<Text>(world.find_by_id(id).unwrap())
            .unwrap()
            .resolve(world.resource())
            .into_owned()
    };
    assert_eq!(text(world, "marble_nav_scenes"), "Scenes");
    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    crate::core::reactive::flush_signal_dirty(world);
    assert_eq!(text(world, "marble_nav_scenes"), "场景");
    world
        .resource::<MarbleModelHandle>()
        .unwrap()
        .toggle_details();
    crate::core::reactive::flush_signal_dirty(world);
    assert_eq!(text(world, "marble_status"), "拖动改变重力 · 点一下音盘");
    assert_eq!(text(world, "marble_readout"), "音盘 A · 0.80 g · 0 次");
    assert_eq!(text(world, "marble_drop"), "+ 弹珠");
    let model = world.resource::<MarbleModelHandle>().unwrap().clone();
    model.set_page(Page::Scenes);
    crate::core::reactive::flush_signal_dirty(world);
    assert_eq!(text(world, "marble_scene_2_name"), "失重");
    assert_eq!(text(world, "marble_status"), "选一个场景");
    assert_eq!(text(world, "marble_readout"), "换场景会重置音盘和弹珠");
    model.set_page(Page::Edit);
    model.set_inspector(true);
    crate::core::reactive::flush_signal_dirty(world);
    assert_eq!(text(world, "marble_timbre"), "明亮");
    assert_eq!(
        text(world, "marble_readout"),
        "音盘 A · 大小 18 · 弹性 1.10"
    );
}

#[test]
fn basic_rasterizer_matches_full_frame_across_marble_pages_and_hits() {
    for size in [(240, 240), (320, 240), (240, 320), VIEWPORT] {
        compare_marble_strips(size);
    }
}

fn compare_marble_strips((width, height): (u16, u16)) {
    use crate::core::model::ModelHandle;
    use crate::gallery::play::marble::Vec2;
    use crate::render::{SwRasterizer, texture::ColorFormat};
    use crate::surface::{band::BandSurface, framebuf::FramebufSurface};
    use core::cell::{Cell, RefCell};

    fn mount<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> MarbleModelHandle {
        let root = app.spawn_root().id();
        setup_app(app, root);
        app.set_root(root);
        app.world
            .query::<MarbleBoard>()
            .iter()
            .next()
            .unwrap()
            .1
            .model
            .clone()
    }

    let board_height = super::layout::layout((width, height)).page_height(Page::Play);
    let format = ColorFormat::RGB565Swapped;
    let stride = usize::from(width) * format.bytes_per_pixel();
    let surface = FramebufSurface::builder(width, height, |_, _| {})
        .format(format)
        .build();
    let mut full = App::builder(surface)
        .manual_clock()
        .rasterizer(SwRasterizer::BASIC)
        .build();
    let a = mount(&mut full);
    let display = RefCell::new(alloc::vec![0; stride * usize::from(height)]);
    let transferred = Cell::new(0);
    // Seven rows deliberately split the edges of pads, rails and highlights.
    let mut storage = alloc::vec![0; 7 * stride];
    let band = BandSurface::single(&mut storage[..], width, height, format, |bytes, area| {
        let mut pixels = display.borrow_mut();
        let row_bytes = usize::from(area.width()) * format.bytes_per_pixel();
        for (line, row) in bytes.chunks_exact(row_bytes).enumerate() {
            let y = usize::from(area.y()) + line;
            let offset = y * stride + usize::from(area.x()) * format.bytes_per_pixel();
            pixels[offset..offset + row_bytes].copy_from_slice(row);
        }
        transferred.set(transferred.get() + bytes.len());
    })
    .build()
    .unwrap();
    let mut strips = App::builder(band)
        .manual_clock()
        .rasterizer(SwRasterizer::BASIC)
        .build();
    let b = mount(&mut strips);
    for step in 0..13 {
        for model in [&a, &b] {
            match step {
                1 => {
                    let pos = model.read(|game| game.selected_pad().pos);
                    model.tap_board(pos);
                    model.advance_ms(48);
                }
                2 => {
                    model.set_page(Page::Edit);
                    model.set_radius(Fixed64::from_int(13));
                }
                3 => {
                    model.set_radius(Fixed64::from_int(23));
                    model.set_color(2);
                }
                4 => {
                    model.set_inspector(true);
                }
                5 => {
                    model.set_inspector(false);
                    model.set_page(Page::Scenes);
                }
                6 => {
                    model.reset_scene(1);
                }
                7 => {
                    model.reset_scene(2);
                }
                8 => {
                    model.set_page(Page::Settings);
                }
                9 => {
                    model.set_bpm(Fixed64::from_int(55));
                    model.set_gravity(Fixed64::from_ratio(16, 10));
                }
                10 => {
                    model.set_page(Page::Edit);
                    model.set_radius(Fixed64::from_int(23));
                }
                11 | 12 => {
                    // Place the pad against each edge and let its waves expand
                    // through the clip. Neither bar should need a repaint.
                    let start = model.read(|game| game.selected_pad().pos);
                    let edge = if step == 11 {
                        model.field().bottom()
                    } else {
                        0
                    };
                    let end = Vec2 {
                        x: start.x,
                        y: Fixed64::from_int(edge),
                    };
                    model.begin_board_drag(start);
                    model.move_board_drag(end);
                    model.end_board_drag(false);
                    let pos = model.read(|game| game.selected_pad().pos);
                    model.tap_board(pos);
                }
                _ => {}
            }
        }
        // The reference always repaints the entire frame. The display keeps
        // only what actually arrived, including old pixels between updates.
        for frame in 0..if matches!(step, 0 | 1 | 11 | 12) {
            32
        } else {
            2
        } {
            full.advance_clock_ns(16_000_000).try_step().unwrap();
            full.render().unwrap();
            strips.advance_clock_ns(16_000_000).try_step().unwrap();
            assert!(
                full.backend.pixels() == display.borrow().as_slice(),
                "{width}x{height} at step {step}, frame {frame}"
            );
            let sent = transferred.replace(0);
            if (step == 0 && frame == 4) || (step == 1 && frame == 0) {
                assert!(
                    sent > 0 && sent < stride * board_height as usize,
                    "motion retransmitted the board at {width}x{height}"
                );
            }
        }
    }
}

#[test]
fn touch_controls_and_board_follow_the_same_game_across_device_sizes() {
    use crate::core::i18n::Locale;
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use crate::surface::framebuf::FramebufSurface;

    #[track_caller]
    fn settle(app: &mut TestApp) {
        for _ in 0..3 {
            if let Err(err) = app.advance_clock_ns(16_000_000).try_step() {
                panic!(
                    "{err:?} at {:?}, text failure {:?}",
                    app.backend.viewport().logical_size(),
                    app.last_text_layout_failure(),
                );
            }
        }
    }

    fn tap(app: &mut TestApp, id: &str, percent: (i32, i32)) {
        let entity = app.find_by_id(id).unwrap();
        assert!(!is_hidden_in_tree(&app.world, entity), "{id}");
        let r = app.rect_of(entity).unwrap();
        let (width, height) = app.backend.viewport().logical_size();
        assert!(
            r.x >= 0
                && r.y >= 0
                && r.w >= 22
                && r.h >= 22
                && r.x + r.w <= i32::from(width)
                && r.y + r.h <= i32::from(height),
            "{id} at {width}x{height} {r:?}"
        );
        let x = r.x + r.w * Fixed::from_ratio(percent.0, 100);
        let y = r.y + r.h * Fixed::from_ratio(percent.1, 100);
        let kind = PointerKind::Touch;
        let button = PointerButton::Primary;
        app.send_input(InputEvent::PointerDown {
            kind,
            id: 1,
            button,
            x,
            y,
        });
        app.send_input(InputEvent::PointerUp {
            kind,
            id: 1,
            button,
            x,
            y,
        });
        settle(app);
    }

    let mut app = App::builder(FramebufSurface::headless(240, 240))
        .manual_clock()
        .rasterizer(SwRasterizer::BASIC)
        .build();
    #[cfg(feature = "audio")]
    app.add_plugin(crate::app::plugins::AudioPlugin::new(
        crate::audio::SilentAudioSink::default(),
        audio_bank(),
    ));
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.set_root(root);
    settle(&mut app);
    let board = app.find_by_id("marble_play_board").unwrap();
    let model = app.world.get::<MarbleBoard>(board).unwrap().model.clone();
    let mid = (50, 50);
    tap(&mut app, "marble_status_bar", mid);
    assert!(model.details());
    tap(&mut app, "marble_status_bar", mid);
    assert!(!model.details());
    #[cfg(feature = "audio")]
    {
        tap(&mut app, "marble_audio", mid);
        assert!(!app.audio().unwrap().state().unwrap().muted);
        tap(&mut app, "marble_record", mid);
        assert!(model.recording());
        tap(&mut app, "marble_record", mid);
    }
    let mut last = model.scene();
    for (width, height) in [(240, 240), (320, 240), (240, 320), (480, 320)] {
        app.set_locale(if height > width {
            Locale::ZhCn
        } else {
            Locale::EnUs
        });
        app.resize(width, height);
        settle(&mut app);
        assert_eq!(model.viewport(), (width, height));
        assert_eq!(model.scene(), last);
        if width < 480 {
            let rect = |id: &str| app.rect_of(app.find_by_id(id).unwrap()).unwrap();
            let settings = rect("marble_nav_settings");
            let drop = rect("marble_drop");
            let first = rect(if cfg!(feature = "audio") {
                "marble_audio"
            } else {
                "marble_pause"
            });
            assert!(settings.x + settings.w >= i32::from(width) - 5);
            assert!(first.x <= 5 && drop.x + drop.w >= i32::from(width) - 5);
        }
        tap(&mut app, "marble_play_board", (80, 24));
        assert_eq!(model.selected_letter(), b'B');
        tap(&mut app, "marble_drop", mid);
        assert_eq!(model.ball_count(), 6);
        tap(&mut app, "marble_pause", mid);
        assert!(model.paused());
        tap(&mut app, "marble_nav_edit", mid);
        assert_eq!(model.page(), Page::Edit);
        tap(&mut app, "marble_properties", mid);
        assert!(model.inspector());
        tap(&mut app, "marble_color_5", mid);
        assert_eq!(
            model.selected_color(),
            crate::gallery::play::marble::PALETTE[5]
        );
        let pitch = model.selected_pitch();
        tap(&mut app, "marble_pitch_up", mid);
        assert_ne!(model.selected_pitch(), pitch);
        // The outgoing and incoming labels share a fixed cache during
        // reflow, including the inspector and localized audio controls.
        app.set_locale(Locale::ZhCn);
        settle(&mut app);
        app.set_locale(Locale::EnUs);
        settle(&mut app);
        app.resize(height, width);
        settle(&mut app);
        assert!(model.inspector());
        assert_eq!(model.selected_letter(), b'B');
        assert!(model.paused());
        assert_eq!(model.ball_count(), 6);
        tap(&mut app, "marble_inspector_close", mid);
        assert!(!model.inspector());
        tap(&mut app, "marble_nav_settings", mid);
        app.resize(width, height);
        settle(&mut app);
        let trails = model.trails();
        tap(&mut app, "marble_setting_trails_control", mid);
        assert_eq!(model.trails(), !trails);
        tap(&mut app, "marble_setting_bpm_control", (90, 50));
        assert!(model.bpm() > 130);
        tap(&mut app, "marble_nav_scenes", mid);
        // A narrow row becomes a large card while its caption is visible.
        app.resize(240, 240);
        settle(&mut app);
        app.resize(480, 320);
        settle(&mut app);
        app.set_locale(Locale::ZhCn);
        settle(&mut app);
        app.set_locale(Locale::EnUs);
        settle(&mut app);
        app.resize(width, height);
        settle(&mut app);
        last = if last == 1 { 2 } else { 1 };
        tap(
            &mut app,
            if last == 1 {
                "marble_scene_card_1"
            } else {
                "marble_scene_card_2"
            },
            mid,
        );
        assert_eq!(model.scene(), last);
        assert_eq!(model.page(), Page::Play);
    }
}

#[test]
fn atlas_installation_borrows_indexed_pixels_without_heap_storage() {
    use crate::render::texture::IndexedFormat;
    let allocations = crate::test_support::tracked_allocations(|| {
        let art = Artwork::load();
        for texture in [&art.bumpers, &art.controls, &art.skies] {
            assert_eq!(texture.indexed_format(), Some(IndexedFormat::I8));
            assert!(texture.indexed_palette().is_some());
        }
        core::hint::black_box(art);
    });
    assert_eq!(allocations, 0);
}

#[test]
fn native_touch_strikes_before_lift_and_never_retriggers_on_drag_start() {
    use crate::core::model::ModelHandle;
    use crate::gallery::play::marble::MarbleSound;
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use alloc::rc::Rc;
    use core::cell::Cell;
    let mut app = fixture();
    let model = app.world.resource::<MarbleModelHandle>().unwrap().clone();
    let notes = Rc::new(Cell::new(0));
    let count = notes.clone();
    model
        .on_effect(move |_: &MarbleSound| count.set(count.get() + 1))
        .unwrap();
    model.toggle_pause();
    app.try_step().unwrap();
    let kind = PointerKind::Touch;
    let id = 1;
    let button = PointerButton::Primary;
    let x = Fixed::from_int(92);
    let y = Fixed::from_int(90);
    let down = InputEvent::PointerDown {
        kind,
        id,
        button,
        x,
        y,
    };
    let up = InputEvent::PointerUp {
        kind,
        id,
        button,
        x,
        y,
    };
    app.send_input(down.clone());
    app.try_step().unwrap();
    assert_eq!(notes.get(), 1);
    assert_eq!(model.read(MarbleModel::held_pad), Some(0));
    app.send_input(up);
    app.try_step().unwrap();
    assert_eq!(notes.get(), 1);
    assert_eq!(model.read(MarbleModel::held_pad), None);
    app.send_input(down);
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: x + Fixed::from_int(14),
        y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 2);
    assert_eq!(model.read(MarbleModel::held_pad), Some(0));
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: Fixed::from_int(388),
        y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 3);
    assert_eq!(model.read(MarbleModel::held_pad), Some(1));
    app.send_input(InputEvent::PointerCancel { kind, id, x, y });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 3);
    assert_eq!(model.read(MarbleModel::held_pad), None);

    // A complete diagonal slide can fit into a single input batch.
    let to_x = Fixed::from_int(394);
    let to_y = Fixed::from_int(223);
    app.send_input(InputEvent::PointerDown {
        kind,
        id,
        button,
        x,
        y,
    });
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: to_x,
        y: to_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        id,
        button,
        x: to_x,
        y: to_y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 6);
    assert_eq!(model.read(MarbleModel::held_pad), None);
    assert_eq!(model.selected_letter(), b'E');
}

mod sliders;
