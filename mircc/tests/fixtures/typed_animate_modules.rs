use mirui::prelude::*;

pub mod motion {
    use mirui::prelude::*;

    #[animate(component = SlideX, export)]
    pub fn slide(value: motion!(), style: component!(mut Style)) {
        style.layout.width = Dimension::Px(value);
    }
}

pub mod view {
    use super::motion::SlideX;
    use mirui::anim::Tween;
    use mirui::ecs::Entity;
    use mirui::prelude::*;

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Row {
                View (id: "slide", width: 2, height: 6) [
                    SlideX(Tween::ease_to(Fixed::from_int(2), Fixed::from_int(30), 90).into()),
                ]
            }
        }
    }
}

#[install(export)]
pub fn setup(app: &mut mirui::app::Setup<'_>) {
    app.add_system(motion::SlideX::system());
}
