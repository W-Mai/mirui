use super::*;
use crate::core::i18n::Locale;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};

#[test]
fn continuous_tempo_drag_reuses_the_embedded_text_budget() {
    let mut app = App::builder(crate::surface::framebuf::FramebufSurface::headless(
        240, 240,
    ))
    .manual_clock()
    .config(
        crate::app::AppConfig::default()
            .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
    )
    .rasterizer(SwRasterizer::BASIC)
    .build();
    #[cfg(feature = "audio")]
    app.add_plugin(crate::app::plugins::AudioPlugin::new(
        crate::audio::SilentAudioSink::default(),
        audio_bank(),
    ));
    app.set_locale(Locale::EnUs);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    let board = app.find_by_id("marble_play_board").unwrap();
    let model = app.world.get::<MarbleBoard>(board).unwrap().model.clone();
    model.set_page(Page::Settings);
    for _ in 0..3 {
        app.advance_clock_ns(16_000_000).try_step().unwrap();
    }
    let slider = app.find_by_id("marble_setting_bpm_control").unwrap();
    let r = app.rect_of(slider).unwrap();
    let y = r.y + r.h / 2;
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    let id = 1;
    app.send_input(InputEvent::PointerDown {
        kind,
        button,
        id,
        x: r.x,
        y,
    });
    for offset in 1..=r.w.to_int() {
        app.send_input(InputEvent::PointerMove {
            kind,
            id,
            x: r.x + Fixed::from_int(offset),
            y,
        });
        let result = app.advance_clock_ns(16_000_000).try_step();
        assert!(
            result.is_ok(),
            "drag offset {offset} returned {result:?}, {:?}",
            app.last_text_layout_failure()
        );
    }
    app.send_input(InputEvent::PointerUp {
        kind,
        button,
        id,
        x: r.x + r.w,
        y,
    });
    app.try_step().unwrap();
    assert_eq!(model.bpm(), 160);
}
