use super::pad::Deck;
use crate::{
    flight::{Finger, Pad, PilotContact},
    gameplay::FlightModel,
    presentation::stage,
};
use core::cell::Cell;
use mirui::core::model::ModelHandle;
use mirui::ecs::DeltaTimeMs;
use mirui::input::event::{
    PointerCursor,
    input::{Key, PointerButton, PointerCancel, PointerDown, PointerKind, PointerMove, PointerUp},
    lifecycle::{HostFocusChanged, HostVisibilityChanged},
};
use mirui::types::{Fixed, Point};
use mirui::ui::ComputedRect;

#[mirui::component]
pub(crate) struct FlightViewState {
    pub model: model!(FlightModel),
    pub(crate) observed_members: Cell<u8>,
}
#[mirui::view(component = FlightViewState, name = "Flight controls",priority=74,systems = [animate::system(), stage::sync::system()])]
pub(super) fn flight_view_state(
    model: model!(component.model, watch(revision, paused, autoplay)),
    paint: paint!(),
) {
    Deck::new(paint.rect()).draw(model, paint);
}

# [mirui :: system (order = Animation)]
fn animate(
    stages: query!(FlightViewState, ComputedRect),
    cursor: res!(PointerCursor),
    delta: res!(DeltaTimeMs),
) {
    for (stage, rect) in stages {
        let rect = rect.0;
        let deck = Deck::new(rect);
        let cursor_at = Point::new(cursor.x, cursor.y);
        stage.model.update(|model| {
            let controls = &model.flight.controls;
            let hand = controls.pilot.map(|hand| hand.point);
            let hover = cursor.present
                && cursor.kind != PointerKind::Touch
                && controls.contact.is_none()
                && controls.stick_id.is_none()
                && deck.hit(cursor_at).is_none();
            let pointer = hand
                .or_else(|| hover.then_some(cursor_at))
                .filter(|p| {
                    p.x >= rect.x && p.y >= rect.y && p.x < rect.x + rect.w && p.y < rect.y + rect.h
                })
                .map(|p| [p.x - rect.x, p.y - rect.y]);
            model.advance_viewport(delta.0.into(), [rect.w, rect.h], pointer);
        });
    }
}
#[mirui::event]
pub(super) fn key(event: event!(Key), model: model!(FlightModel)) -> bool {
    let Some(physical) = event.physical else {
        return false;
    };
    let mut handled = false;
    model.update(|flight| {
        handled = flight.handle_key(physical, event.pressed, event.repeat == Some(true));
    });
    handled
}
#[mirui::event]
pub(super) fn focus(event: event!(HostFocusChanged), model: model!(FlightModel)) {
    model.set_focus(event.focused);
}
#[mirui::event]
pub(super) fn visibility(event: event!(HostVisibilityChanged), model: model!(FlightModel)) {
    model.set_visible(event.visible);
}

#[mirui::event]
pub(super) fn press(
    event: event!(PointerDown),
    entity: entity!(),
    views: query!(FlightViewState, ComputedRect),
) -> bool {
    if event.button != PointerButton::Primary {
        return false;
    }
    let Some((stage, rect)) = views.get(entity) else {
        return false;
    };
    let deck = Deck::new(rect.0);
    let at = Point::new(event.x, event.y);
    let id = (event.kind, event.id);
    let mut captured = false;
    stage.model.update(|model| {
        if model.autoplay() || !model.focused || !model.visible {
            return;
        }
        let control = deck.hit(at);
        if model.paused() && control != Some(Pad::Pause) {
            return;
        }
        let controls = &mut model.flight.controls;
        match control {
            Some(Pad::Stick) if controls.stick_id.is_none() && controls.pilot.is_none() => {
                controls.stick_id = Some(id);
                controls.stick = deck.stick(at);
                controls.pointer = None;
            }
            Some(Pad::Stick) => return,
            Some(pad) if controls.contact.is_none() => {
                controls.contact = Some((id, pad));
            }
            None if controls.stick_id.is_none() && controls.pilot.is_none() => {
                controls.pilot = Some(PilotContact::new(id, at));
                controls.press();
            }
            _ => return,
        }
        captured = true;
    });
    captured
}

#[mirui::event]
pub(super) fn steering(
    event: event!(PointerMove),
    entity: entity!(),
    views: query!(FlightViewState, ComputedRect),
) -> bool {
    let Some((stage, rect)) = views.get(entity) else {
        return false;
    };
    let id = (event.kind, event.id);
    let at = Point::new(event.x, event.y);
    let mut captured = false;
    stage.model.update(|model| {
        let controls = &mut model.flight.controls;
        if controls.stick_id == Some(id) {
            controls.stick = Deck::new(rect.0).stick(at);
        } else if let Some(hand) = &mut controls.pilot
            && hand.finger == id
        {
            hand.steer(at);
        } else if controls.contact.is_none_or(|(finger, _)| finger != id) {
            return;
        }
        captured = true;
    });
    captured
}

// Let the tap recogniser finish a ticket button if the contact did not
// start on the aircraft, the stick or a flight control.
fn lift(model: &mut FlightModel, id: Finger, landing: Option<(Option<Pad>, Point)>) -> bool {
    let controls = &mut model.flight.controls;
    if controls.stick_id == Some(id) {
        controls.stick_id = None;
        controls.stick = [Fixed::ZERO; 2];
    } else if let Some(hand) = controls.pilot
        && hand.finger == id
    {
        controls.pilot = None;
        // A quick steering swipe should never start a barrel roll.
        let tap = landing.is_some_and(|(target, at)| target.is_none() && hand.can_tap(at));
        model.release(!tap);
    } else if let Some((finger, pad)) = controls.contact
        && id == finger
    {
        controls.contact = None;
        if landing.is_some_and(|(target, _)| target == Some(pad)) {
            match pad {
                Pad::Camera => model.cycle_view(),
                Pad::Roll => model.flight.roll(),
                Pad::Pause => model.toggle_pause(),
                Pad::Boost | Pad::Stick => {}
            }
        }
    } else {
        return false;
    }
    true
}

#[mirui::event]
pub(super) fn release(
    event: event!(PointerUp),
    entity: entity!(),
    views: query!(FlightViewState, ComputedRect),
) -> bool {
    if event.button != PointerButton::Primary {
        return false;
    }
    let Some((stage, rect)) = views.get(entity) else {
        return false;
    };
    let point = Point::new(event.x, event.y);
    let target = (Deck::new(rect.0).hit(point), point);
    let mut handled = false;
    stage
        .model
        .update(|model| handled = lift(model, (event.kind, event.id), Some(target)));
    handled
}
#[mirui::event]
pub(super) fn cancel(event: event!(PointerCancel), model: model!(FlightModel)) -> bool {
    let mut handled = false;
    model.update(|flight| handled = lift(flight, (event.kind, event.id), None));
    handled
}
