use super::route::{PostRoute, position_on_route};
use crate::types::{Fixed, Point};

/// Most parcels any shift puts on the rails at once.
pub(crate) const MAX_PARCELS: usize = 5;
/// Deliveries logged per shift: one per parcel of the longest shift.
pub(crate) const MAX_EVENTS: usize = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PostParcel {
    pub(super) id: u8,
    pub(super) target: u8,
    pub(super) route: PostRoute,
    pub(super) distance: Fixed,
    pub(super) decisions: [u8; 2],
    pub(super) decision_count: u8,
}

impl PostParcel {
    pub(super) const EMPTY: Self = Self {
        id: 0,
        target: 0,
        route: PostRoute::Entry,
        distance: Fixed::ZERO,
        decisions: [0; 2],
        decision_count: 0,
    };

    pub(super) const fn new(id: u8, target: u8) -> Self {
        Self {
            id,
            target,
            ..Self::EMPTY
        }
    }

    pub(crate) const fn target(self) -> u8 {
        self.target
    }

    #[cfg(test)]
    pub(crate) const fn route(self) -> PostRoute {
        self.route
    }

    #[cfg(test)]
    pub(crate) const fn distance(self) -> Fixed {
        self.distance
    }

    #[cfg(test)]
    pub(crate) const fn decision_count(self) -> u8 {
        self.decision_count
    }

    /// Wheel travel is continuous even when the local route changes.
    pub(crate) fn odometer(self) -> Fixed {
        let previous = match self.route {
            PostRoute::Entry => Fixed::ZERO,
            PostRoute::StationA | PostRoute::ToSecondSwitch => PostRoute::Entry.length(),
            PostRoute::StationB | PostRoute::StationC => {
                PostRoute::Entry.length() + PostRoute::ToSecondSwitch.length()
            }
        };
        previous + self.distance
    }

    /// Both contact points, ten pixels apart along the rail. The carriage
    /// rests on the chord between them, even when only one wheel has turned.
    pub(crate) fn contacts(self) -> [Point; 2] {
        [
            self.distance - Fixed::from_int(5),
            self.distance + Fixed::from_int(5),
        ]
        .map(|s| position_on_route(self.route, s))
    }

    pub(super) fn lock_decision(&mut self, decision: u8) {
        if usize::from(self.decision_count) < self.decisions.len() {
            self.decisions[usize::from(self.decision_count)] = decision;
            self.decision_count += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DeliveryEvent {
    pub(crate) parcel_id: u8,
    pub(crate) target: u8,
    pub(crate) station: u8,
    pub(crate) correct: bool,
}

impl DeliveryEvent {
    pub(super) const EMPTY: Self = Self {
        parcel_id: 0,
        target: 0,
        station: 0,
        correct: false,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PostModal {
    None,
    Shifts,
    Summary,
    Reset,
}
