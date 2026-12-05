use mirui::anim::{Motion, PlayMode, SNAPPY, Spring, SpringConfig, Tween, ease};
use mirui::app::Setup;
use mirui::ecs::Entity;
use mirui::prelude::*;

#[animate(component = PulseX, export)]
pub fn apply_pulse(value: motion!(), style: component!(mut Style)) {
    style.layout.width = Dimension::Px(value);
}

#[component]
pub struct Reached(pub i32);

#[animate(component = GrowY, export)]
pub fn grow(
    entity: entity!(),
    value: motion!(),
    style: component!(mut Style),
    commands: commands!(),
) {
    style.layout.height = Dimension::Px(value);
    commands.insert(entity, Reached(value.to_int()));
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.add_system(PulseX::system());
    app.add_system(GrowY::system());
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Row () {
            View (width: 3, height: 2) [
                GrowY(Tween::ease_to(Fixed::from_int(2), Fixed::from_int(12), 50).into()),
            ]
            View (width: 2, height: 6, bg_color: Color::rgb(255, 0, 0)) [
                PulseX(Motion::from(Tween::ease_to(Fixed::from_int(2), Fixed::from_int(20), 80))),
            ]
            View (width: 2, height: 6, bg_color: Color::rgb(0, 255, 0)) [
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
            View (width: 2, height: 6, bg_color: Color::rgb(0, 0, 255)) [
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
        View (width: 2, height: 6) [
            PulseX(SNAPPY.motion(Fixed::from_int(2), Fixed::from_int(20))),
        ]
    }
}

#[compose(export)]
pub fn spring_preset() -> Entity {
    ui! {
        View (width: 2, height: 6) [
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
