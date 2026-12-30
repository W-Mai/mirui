use super::*;
use crate::core::i18n::Locale;
use crate::gallery::play::marble_workshop::{Command, Marble, Page, Phase, Theme, WorkshopHandle};
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::surface::framebuf::FramebufSurface;

type Board = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn table() -> (Board, WorkshopHandle) {
    let mut app = App::builder(FramebufSurface::headless(256, 256))
        .manual_clock()
        .config(
            crate::app::AppConfig::default()
                .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
        )
        .rasterizer(SwRasterizer::BASIC)
        .build();
    app.set_locale(Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    app.prepare_text_layout().unwrap();
    tick(&mut app, 2);
    let scene = app.find_by_id("marble_workshop").unwrap();
    let model = app.world.get::<scene::Scene>(scene).unwrap().model.clone();
    (app, model)
}

#[track_caller]
fn tick(app: &mut Board, frames: usize) {
    for _ in 0..frames {
        if let Err(e) = app.advance_clock_ns(20_000_000).try_step() {
            panic!(
                "Step failed at {:?} with {e:?}, {:?}",
                app.backend.viewport().logical_size(),
                app.last_text_layout_failure()
            );
        }
    }
}

#[track_caller]
fn fits(app: &Board) {
    for label in crate::gallery::demos::text_fits(&app.world) {
        assert!(
            !label.overflows(1),
            "{:?} {label:?}",
            app.backend.viewport().logical_size()
        );
    }
}

fn touch(x: i32, y: i32, down: bool) -> InputEvent {
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    let (x, y) = (Fixed::from_int(x), Fixed::from_int(y));
    if down {
        InputEvent::PointerDown {
            kind,
            id: 0,
            button,
            x,
            y,
        }
    } else {
        InputEvent::PointerUp {
            kind,
            id: 0,
            button,
            x,
            y,
        }
    }
}

fn tap(app: &mut Board, x: i32, y: i32) {
    app.send_input(touch(x, y, true));
    tick(app, 1);
    app.send_input(touch(x, y, false));
    tick(app, 2);
    fits(app);
}

#[test]
fn pausing_and_rotating_during_a_shot_keeps_the_same_run() {
    let (mut app, game) = table();
    tap(&mut app, 183, 56);
    assert!(game.menu().locked);
    tap(&mut app, 236, 20);
    assert_eq!(game.page(), Page::Pause);
    let tick_before = game.sample(|g| g.tick);
    tap(&mut app, 176, 158);
    assert_eq!(game.page(), Page::Guide);
    for size in [
        (240, 240),
        (320, 240),
        (240, 320),
        (480, 320),
        (390, 844),
        (256, 256),
    ] {
        app.backend.resize(size.0, size.1);
        for locale in [Locale::EnUs, Locale::ZhCn] {
            app.set_locale(locale);
            tick(&mut app, 3);
            assert_eq!(game.viewport(), size);
            fits(&app);
        }
    }
    assert_eq!(game.sample(|g| g.tick), tick_before);
    tap(&mut app, 128, 189);
    assert_eq!(game.page(), Page::Pause);
    tap(&mut app, 128, 112);
    assert_eq!(game.page(), Page::Play);
    assert_eq!(game.sample(|g| g.phase), Phase::Flying);
    assert_eq!(game.menu().run.stage, 1);
}

#[test]
fn chapter_grid_reuses_controls_without_clipping_or_firing_through_the_panel() {
    let (mut app, game) = table();
    for (i, chapter) in Theme::ALL.into_iter().enumerate() {
        app.set_locale(if i % 2 == 0 {
            Locale::ZhCn
        } else {
            Locale::EnUs
        });
        tap(&mut app, 232, 18);
        assert_eq!(game.page(), Page::Pause);
        tap(&mut app, 187, 203);
        assert_eq!(game.page(), Page::Choose);
        tap(&mut app, [39, 98, 157, 216][i % 4], [76, 126, 174][i / 4]);
        assert_eq!(game.page(), Page::Play);
        assert_eq!(game.menu().run.theme, chapter);
        assert!(!game.menu().locked);
        assert!(game.menu().fresh());
    }
    game.act(Command::Pause);
    game.act(Command::Select(4));
    for (w, h) in [
        (240, 240),
        (320, 240),
        (480, 320),
        (240, 320),
        (320, 480),
        (256, 256),
    ] {
        app.backend.resize(w, h);
        for locale in [Locale::ZhCn, Locale::EnUs] {
            app.set_locale(locale);
            tick(&mut app, 3);
            assert_eq!(game.page(), Page::Choose);
            fits(&app);
        }
    }
    game.act(Command::Select(Theme::Theatre as u8));
    tick(&mut app, 3);
    assert!(game.menu().fresh());
}

#[test]
fn the_first_real_touch_reward_installs_the_selected_ammunition() {
    let (mut app, game) = table();
    tap(&mut app, 183, 56);
    for _ in 0..200 {
        if game.page() == Page::Reward {
            break;
        }
        tick(&mut app, 1);
    }
    assert_eq!(game.page(), Page::Reward);
    app.set_locale(Locale::EnUs);
    tick(&mut app, 2);
    fits(&app);
    tap(&mut app, 130, 207);
    assert_eq!(game.page(), Page::Play);
    assert_eq!(game.menu().run.stage, 2);
    assert_eq!(game.menu().run.rack[0], Marble::Volt);
    assert!(!game.menu().locked);
}

#[test]
fn partial_paint_matches_full_redraw_on_a_moving_board() {
    let (mut app, game) = table();
    for theme in [Theme::Deep, Theme::Vinyl, Theme::Theatre] {
        game.act(Command::Pause);
        if !game.menu().fresh() {
            game.act(Command::Select(4));
            game.act(Command::Select(1));
        } else {
            game.act(Command::Select(4));
        }
        game.act(Command::Select(theme as u8));
        tick(&mut app, 2);
        assert_eq!(game.menu().run.theme, theme);
        for frame in 0..40 {
            if frame == 4 {
                tap(&mut app, 105, 82);
            }
            tick(&mut app, 1);
            let partial = app.backend.pixels().to_vec();
            app.render().unwrap();
            assert!(partial == app.backend.pixels(), "{theme:?} {frame}");
        }
        if game.page() == Page::Reward {
            game.act(Command::Select(0));
        }
    }
}

#[test]
fn a_warm_strip_skips_idle_transfers_and_reuses_the_same_storage_in_flight() {
    use crate::render::texture::ColorFormat;
    use crate::surface::band::BandSurface;
    use crate::test_support::tracked_allocations;
    use core::cell::Cell;
    let sent = Cell::new(0);
    let mut pixels = [0; 256 * 16 * 2];
    let surface = BandSurface::single(
        &mut pixels,
        256,
        256,
        ColorFormat::RGB565Swapped,
        |bytes, _| sent.set(sent.get() + bytes.len()),
    )
    .build()
    .unwrap();
    let mut app = App::builder(surface)
        .config(crate::app::AppConfig::mcu_standard())
        .manual_clock()
        .rasterizer(SwRasterizer::BASIC)
        .build();
    let root = app.spawn_root().id();
    mount(&mut app, root);
    app.prepare_text_layout().unwrap();
    app.set_motion_policy(MotionPolicy::Reduced);
    for _ in 0..5 {
        app.advance_clock_ns(16_666_667).try_step().unwrap();
    }
    sent.set(0);
    for _ in 0..12 {
        app.advance_clock_ns(16_666_667).try_step().unwrap();
    }
    assert_eq!(sent.get(), 0);
    app.set_motion_policy(MotionPolicy::Normal);
    app.send_input(touch(61, 48, true));
    app.send_input(touch(61, 48, false));
    for _ in 0..16 {
        app.advance_clock_ns(16_666_667).try_step().unwrap();
    }
    sent.set(0);
    let allocations = tracked_allocations(|| {
        for _ in 0..54 {
            app.advance_clock_ns(16_666_667).try_step().unwrap();
        }
    });
    assert_eq!(allocations, 0);
    assert!(sent.get() > 0 && sent.get() < 54 * 256 * 256 * 2);
}
