use super::dials::instruments;
use super::input::{FlightViewState, cancel, press, release, steering};
use super::ticket::flight_ticket;
use crate::{
    Profile,
    gameplay::FlightModel,
    presentation::{cockpit::cockpit_layer, frame::flight_content},
};
use core::cell::Cell;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontToken};

use mirui_sprite_stack::StackViewport;

pub(super) const FLIGHT_FONT: FontToken = FontToken::custom("pixel-flight-ui");

#[mirui::compose]
pub(super) fn build_widgets(model: model!(FlightModel), profile: Profile) {
    {
        let font = Font::from_mirx_with(
            "Flight UI",
            12,
            include_bytes!("../../assets/flight-ui.mirx"),
            &mirx::reader::PayloadLimits::HOST,
        )
        .expect("bundled pixel UI font");
        res!(FontManager).with(|fonts| fonts.add_static(FLIGHT_FONT, font));
    }
    if !res!(optional MonoClock).with(|clock| clock.is_some()) {
        res!().insert(MonoClock::from_time_source());
    }
    let content = flight_content(model.clone(), profile);
    let cockpit = cockpit_layer(model.clone(), profile);

    ui! {
        StackViewport (
            stage: model.stage(),
            resolution: profile.resolution(),
            clip_children: true
        ) [
            FlightViewState {
                model: model.clone(),
                observed_members: Cell::new(0),
            },
            content,
            cockpit,
            mirui::input::event::scroll::TouchAction::None,
        ] {
            instruments (model.clone())
            flight_ticket (model.clone())
        }
            on SizeChanged { model.resize_deck(event.new.width, event.new.height); }
            on PointerDown(press::callback())
            on PointerMove(steering::callback())
            on PointerUp(release::callback())
            on PointerCancel(cancel::callback(model))
    };
}
