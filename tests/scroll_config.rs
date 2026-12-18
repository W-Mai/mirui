use mirui::ecs::StagedCommands;
use mirui::input::event::input::{InputEvent, PointerKind};
use mirui::input::event::scroll::{
    ScrollAxis, ScrollBounds, ScrollConfig, ScrollDragState, ScrollMotion, ScrollOffset,
};
use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::{FramebufferAccess, framebuf::FramebufSurface};
use mirui::ui::{Children, HitTarget};

fn offset(y: i32) -> ScrollOffset {
    ScrollOffset {
        x: Fixed::ZERO,
        y: y.into(),
    }
}

fn wheel() -> InputEvent {
    InputEvent::Wheel {
        x: 8.into(),
        y: 8.into(),
        dx: Fixed::ZERO,
        dy: (-8).into(),
    }
}

#[test]
fn a_policy_on_a_regular_widget_keeps_paint_hit_testing_and_input_in_sync() {
    let mut app = App::new(FramebufSurface::with_format(
        64,
        64,
        ColorFormat::RGBA8888,
        |_, _| {},
    ));
    app.with_default_systems();
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let node = app.compose(root, |cx| ui! {
        Column (width: 32, height: 20) [ScrollConfig::default()] {
            View (width: 32, height: 46, shrink: 0.0, bg_color: Color::rgb(255, 0, 0)) [HitTarget]
        }
    });
    let child = app.world.get::<Children>(node).unwrap().0[0];
    for enabled in [true, false, true] {
        app.step();
        app.render().unwrap();
        let red_rows = {
            let frame = app.backend.framebuffer();
            let pixels = frame.read_pixels().unwrap();
            (0..64)
                .filter(|&y| {
                    let i = y * pixels.stride() + 8 * 4;
                    pixels.bytes()[i..i + 3] == [255, 0, 0]
                })
                .count()
        };
        assert_eq!(red_rows, if enabled { 20 } else { 46 });
        assert_eq!(app.hit_test(8.into(), 8.into()), Some(child));
        assert_eq!(app.hit_test(8.into(), 25.into()) == Some(child), !enabled);
        assert!(app.world.has::<ScrollConfig>(node));
        assert_eq!(app.world.has::<ScrollOffset>(node), enabled);
        assert_eq!(app.world.has::<ScrollBounds>(node), enabled);
        if enabled {
            assert_eq!(app.world.get::<ScrollBounds>(node).unwrap().max_y, 26);
            app.send_input(wheel());
            assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(8)));
            let kind = PointerKind::Mouse;
            app.send_input(InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 1,
                x: 8.into(),
                y: 18.into(),
            });
            for y in [11, 6, 1] {
                app.send_input(InputEvent::PointerMove {
                    kind,
                    id: 1,
                    x: 8.into(),
                    y: y.into(),
                });
            }
            assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(25)));
            app.compose(root, |cx| {
                assert_eq!(cx.detach::<ScrollOffset>(node), Some(offset(25)));
            });
            let state = app.world.resource::<ScrollDragState>().unwrap();
            assert!(!state.active);
            assert_eq!(state.last_resolved_target, None);
            app.send_input(InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 1,
                x: 8.into(),
                y: 1.into(),
            });
        } else {
            app.send_input(wheel());
            assert!(!app.world.has::<ScrollOffset>(node));
            app.compose(root, |cx| cx.attach(node, ScrollConfig::default()));
        }
    }
}

#[test]
fn explicit_offsets_and_initial_bindings_win_and_replacing_policy_keeps_position() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let read = Signal::new(offset(5));
    let source = read.clone();
    let ids = app.compose(root, |cx| {
        [
            ui! { View () [offset(5), ScrollConfig::default()] },
            ui! { View () [ScrollConfig::default(), offset(5)] },
            ui! { View (scroll_offset: offset(5)) [ScrollConfig::default()] },
            ui! { View (scroll_offset: ${ source.get() }) [ScrollConfig::default()] },
            cx.spawn((ScrollConfig::default(), offset(5))),
            cx.spawn((offset(5), ScrollConfig::default())),
            ui! { Scroll () [offset(5)] },
        ]
    });
    assert!(!app.world.get::<ScrollConfig>(ids[6]).unwrap().elastic);
    for node in ids {
        assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(5)));
        app.compose(root, |cx| cx.attach(node, ScrollConfig::default()));
        assert!(app.world.get::<ScrollConfig>(node).unwrap().elastic);
        assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(5)));
        app.compose(root, |cx| {
            cx.detach::<ScrollConfig>(node).unwrap();
        });
        assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(5)));
    }
    read.set(offset(7));
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(app.world.get::<ScrollOffset>(ids[3]), Some(&offset(7)));
}

#[test]
fn clipping_and_cancelled_mounts_do_not_install_scroll_and_clipping_survives_removal() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let node = app.compose(root, |cx| {
        ui! {
            View (width: 32, height: 20, clip_children: true) {
                View (width: 32, height: 46, shrink: 0.0) [HitTarget]
            }
        }
    });
    let child = app.world.get::<Children>(node).unwrap().0[0];
    let mut batch = StagedCommands::begin();
    batch.commands().insert(node, ScrollConfig::default());
    batch.discard();
    app.step();
    assert!(app.world.resource::<ScrollMotion>().is_none());
    assert_ne!(app.hit_test(8.into(), 25.into()), Some(child));
    batch.commands().insert(node, ScrollConfig::default());
    batch.commit(&mut app.world).unwrap();
    assert!(app.world.resource::<ScrollMotion>().is_some());
    assert!(app.world.has::<ScrollOffset>(node));
    app.step();
    app.send_input(wheel());
    assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(8)));
    batch.commands().remove::<ScrollOffset>(node);
    batch.commit(&mut app.world).unwrap();
    app.step();
    assert!(!app.world.has::<ScrollOffset>(node));
    assert_ne!(app.hit_test(8.into(), 25.into()), Some(child));
}

#[test]
fn a_nested_viewport_bounds_its_contents_for_ancestor_scrollers() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let outer = app.compose(root, |cx| {
        ui! {
            Column (width: 32, height: 20) [ScrollConfig::default()] {
                Column (width: 32, height: 30, shrink: 0.0) [ScrollConfig::default()] {
                    View (width: 32, height: 70, shrink: 0.0)
                }
            }
        }
    });
    let inner = app.world.get::<Children>(outer).unwrap().0[0];
    app.step();
    assert_eq!(app.world.get::<ScrollBounds>(inner).unwrap().max_y, 40);
    assert_eq!(app.world.get::<ScrollBounds>(outer).unwrap().max_y, 10);
    app.compose(root, |cx| {
        cx.detach::<ScrollOffset>(inner).unwrap();
    });
    app.step();
    assert_eq!(app.world.get::<ScrollBounds>(outer).unwrap().max_y, 50);
}

#[test]
fn horizontal_layout_tracks_presence_independently_of_the_policy() {
    let mut app = App::headless(96, 48);
    let root = app.spawn_root().id();
    let policy = ScrollConfig {
        direction: ScrollAxis::Horizontal,
        ..Default::default()
    };
    let node = app.compose(root, |cx| {
        ui! {
            Column (width: 32, height: 20) [policy] {
                Text ("Long horizontal text")
            }
        }
    });
    let child = app.world.get::<Children>(node).unwrap().0[0];
    for enabled in [true, false, true] {
        app.step();
        let width = app.world.get::<mirui::ui::ComputedRect>(child).unwrap().0.w;
        assert_eq!(width > Fixed::from_int(32), enabled, "text width {width:?}");
        app.compose(root, |cx| {
            if enabled {
                cx.detach::<ScrollOffset>(node).unwrap();
            } else {
                cx.attach(node, policy);
            }
        });
    }
}

#[test]
fn committed_policy_supports_positioning_in_the_same_batch_and_retires_pending_work() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let node = app.compose(root, |cx| {
        ui! {
            View (width: 32, height: 20) {
                View (width: 32, height: 46, shrink: 0.0)
            }
        }
    });
    app.step();
    let mut batch = StagedCommands::begin();
    batch.commands().insert(node, ScrollConfig::default());
    batch.commands().scroll_to(node, offset(9));
    batch.commit(&mut app.world).unwrap();
    app.step();
    assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(9)));
    batch.commands().scroll_to(node, offset(15));
    batch.commands().remove::<ScrollOffset>(node);
    batch.commands().insert(node, ScrollConfig::default());
    batch.commit(&mut app.world).unwrap();
    app.step();
    assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(0)));
    batch.commands().remove::<ScrollOffset>(node);
    batch.commands().insert(node, ScrollConfig::default());
    batch.commands().scroll_to(node, offset(12));
    batch.commit(&mut app.world).unwrap();
    app.step();
    assert_eq!(app.world.get::<ScrollOffset>(node), Some(&offset(12)));
}
