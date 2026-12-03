use mirui::anim::{PlayMode, SNAPPY, Spring, SpringConfig, Tween, ease};
use mirui::app::Setup;
use mirui::ecs::Entity;
use mirui::prelude::*;

#[animate(component = PulseX, export)]
pub fn apply_pulse(value: motion!(), style: component!(mut Style)) {
    style.layout.width = Dimension::Px(value);
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.add_system(PulseX::system());
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Row () {
            View (id: "finite", width: 2, height: 6, bg_color: Color::rgb(255, 0, 0)) [
                PulseX(
                    Tween::new(
                            Fixed::from_int(2),
                            Fixed::from_int(20),
                            80,
                            &ease::LINEAR,
                            PlayMode::Once,
                        )
                        .into(),
                ),
            ]
            View (id: "ping", width: 2, height: 6, bg_color: Color::rgb(0, 255, 0)) [
                PulseX(
                    Tween::preset(
                            Fixed::from_int(2),
                            Fixed::from_int(6),
                            mirui::anim::TweenConfig::new(40, &ease::LINEAR),
                        )
                        .ping_pong()
                        .into(),
                ),
            ]
            View (id: "loop", width: 2, height: 6, bg_color: Color::rgb(0, 0, 255)) [
                PulseX(
                    Tween::new(
                            Fixed::from_int(2),
                            Fixed::from_int(6),
                            40,
                            &ease::LINEAR,
                            PlayMode::Once,
                        )
                        .looping()
                        .into(),
                ),
            ]
        }
    }
}

#[compose(export)]
pub fn spring() -> Entity {
    ui! {
        View (id: "spring", width: 2, height: 6) [
            PulseX(SNAPPY.motion(Fixed::from_int(2), Fixed::from_int(20))),
        ]
    }
}

#[compose(export)]
pub fn spring_preset() -> Entity {
    ui! {
        View (id: "preset", width: 2, height: 6) [
            PulseX(
                Spring::preset(
                        Fixed::from_int(2),
                        Fixed::from_int(20),
                        SpringConfig {
                            duration_ms: 300,
                            bounce: Fixed::ZERO,
                        },
                    )
                    .into(),
            ),
        ]
    }
}
