//! Controls on the star map and small diagrams of the actual mission goals.
use super::style::{BACKGROUND, CYAN, INK, ORANGE, SPACE, VIOLET};
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::orbit::{MISSIONS, OrbitGoal, OrbitModel, OrbitPage};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::theme::WidgetState;

pub(super) enum Mark {
    Tab(OrbitPage),
    Mission(u8),
    Seconds(u8),
}

#[crate::component]
pub(super) struct FlightKey {
    pub(super) model: model!(OrbitModel),
    pub(super) mark: Mark,
}

#[crate::view(component=FlightKey,name="FlightKey",priority=61)]
pub(super) fn flight_key(
    component: component!(),
    model: model!(component.model, watch(page, mission, delay_seconds)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let active = match component.mark {
        Mark::Tab(page) => model.page() == page,
        Mark::Mission(id) => model.mission == id,
        Mark::Seconds(delay) => model.delay_seconds == delay,
    };
    tiles.key(paint, if active { 4 } else { 6 });
    if let Mark::Mission(index) = component.mark {
        let frame = paint.rect();
        let center = Point::new(
            frame.x + frame.w / 2,
            frame.y
                + Fixed::from_int(if paint.state() == WidgetState::Pressed {
                    25
                } else {
                    23
                }),
        );
        let transform = paint.transform();
        let mut p = PlayPainter::new(paint, transform);
        stamp(&mut p, &tiles, index, center, active);
    }
}

/// A band encircles the planet. A beacon is on the actual approach
/// side. Interrupted radio links get a small crossed antenna.
pub(super) fn stamp(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, id: u8, at: Point, light: bool) {
    let mission = MISSIONS[usize::from(id)];
    let ink = if light { INK } else { BACKGROUND };
    let full = Fixed::from_int(360);
    for i in 0..mission.goal_count() {
        match mission.goal(i) {
            Some(OrbitGoal::Band { min, max }) => {
                let radius = Fixed::from_ratio(i32::from(min + max), 14);
                let tint = if light {
                    Color::rgb(196, 73, 44)
                } else if i == 0 {
                    ORANGE
                } else {
                    CYAN
                };
                p.arc(at, radius, Fixed::ZERO, full, tint, Fixed::from_int(2));
            }
            Some(OrbitGoal::Beacon {
                x, y, max_speed, ..
            }) => {
                let pt = Point::new(
                    at.x + Fixed::from_ratio(i32::from(x), 5),
                    at.y + Fixed::from_ratio(i32::from(y), 5),
                );
                let hand = if x < 0 { -1 } else { 1 };
                for j in [11, 15, 19] {
                    p.circle(
                        Point::new(at.x + Fixed::from_int(hand * j), at.y),
                        Fixed::ONE,
                        ink,
                    );
                }
                tiles.draw(p, if max_speed <= 14 { 1 } else { 3 }, centered(pt, 16, 17));
            }
            None => {}
        }
    }
    let size = if matches!(mission.goal(0), Some(OrbitGoal::Band { .. })) {
        11
    } else {
        17
    };
    tiles.draw(p, 0, centered(at, size, size));
    if mission.contact_seconds != 0 {
        let radio = Point::new(at.x + Fixed::from_int(26), at.y - Fixed::from_int(13));
        p.circle(radio, Fixed::from_int(7), SPACE);
        tiles.draw(p, 11, centered(radio, 10, 10));
        p.line(
            Point::new(radio.x - Fixed::from_int(5), radio.y + Fixed::from_int(5)),
            Point::new(radio.x + Fixed::from_int(5), radio.y - Fixed::from_int(5)),
            VIOLET,
            Fixed::from_int(2),
        );
    }
}

pub(super) enum Action {
    Scan,
    Burn,
    Schedule,
}

#[crate::component]
pub(super) struct IgnitionKey {
    pub(super) model: model!(OrbitModel),
    pub(super) action: Action,
}

#[crate::view(component=IgnitionKey,name="OrbitActionKey",priority=61)]
pub(super) fn ignition_key(
    component: component!(),
    model: model!(component.model, watch(eligible, burn_block, schedule_block)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let key = match component.action {
        Action::Scan if model.eligible() => 7,
        Action::Burn if model.burn_block().is_none() => 5,
        Action::Schedule if model.schedule_block().is_none() => 4,
        _ => 6,
    };
    tiles.key(paint, key);
}
