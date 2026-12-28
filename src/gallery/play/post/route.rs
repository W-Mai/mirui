use super::bend;
use crate::types::{Fixed, Point};

/// The middle row: the inlet, both switches and station B.
pub(crate) const MAIN_Y: i32 = 157;
/// Rows of stations A, B and C.
pub(crate) const STATION_Y: [i32; 3] = [MAIN_Y - bend::RISE, MAIN_Y, MAIN_Y + bend::RISE];
/// Where the inlet rail starts.
pub(crate) const INLET_X: i32 = 32;
/// The two switches on the middle row.
pub(crate) const SWITCH_X: [i32; 2] = [151, 265];
/// Where the rails reach the stations.
pub(crate) const STATION_X: i32 = 400;
const TURN: Fixed = Fixed::from_bits(bend::LENGTH);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PostRoute {
    Entry,
    ToSecondSwitch,
    StationA,
    StationB,
    StationC,
}

impl PostRoute {
    pub(super) const fn terminal_station(self) -> Option<u8> {
        match self {
            Self::StationA => Some(0),
            Self::StationB => Some(1),
            Self::StationC => Some(2),
            Self::Entry | Self::ToSecondSwitch => None,
        }
    }

    pub(super) fn length(self) -> Fixed {
        match self {
            Self::Entry => Fixed::from_int(SWITCH_X[0] - INLET_X),
            Self::ToSecondSwitch => Fixed::from_int(SWITCH_X[1] - SWITCH_X[0]),
            Self::StationA => TURN + Fixed::from_int(STATION_X - SWITCH_X[0] - bend::RUN),
            Self::StationB => Fixed::from_int(STATION_X - SWITCH_X[1]),
            Self::StationC => TURN + Fixed::from_int(STATION_X - SWITCH_X[1] - bend::RUN),
        }
    }
}

/// Follow arc length rather than the Bezier parameter, so a wheel travels
/// the same distance on a bend as on the main line. Sampling just beyond a
/// junction keeps the trailing wheel on the main line until it crosses.
pub(super) fn position_on_route(route: PostRoute, distance: Fixed) -> Point {
    let at = |x, y| Point::new(Fixed::from_int(x) + distance, y);
    match route {
        PostRoute::Entry => at(INLET_X, MAIN_Y),
        PostRoute::ToSecondSwitch => at(SWITCH_X[0], MAIN_Y),
        PostRoute::StationB => at(SWITCH_X[1], MAIN_Y),
        PostRoute::StationA => branch(0, -1, distance),
        PostRoute::StationC => branch(1, 1, distance),
    }
}

fn branch(switch: usize, sign: i32, distance: Fixed) -> Point {
    let entry = Fixed::from_int(SWITCH_X[switch]);
    if distance <= Fixed::ZERO {
        return Point::new(entry + distance, MAIN_Y);
    }
    if distance >= TURN {
        return Point::new(
            entry + Fixed::from_int(bend::RUN) + (distance - TURN),
            MAIN_Y + sign * bend::RISE,
        );
    }
    let s = distance.to_bits();
    let right = bend::POINTS.partition_point(|k| k.distance < s);
    let a = bend::POINTS[right - 1];
    let b = bend::POINTS[right];
    let interpolate = |from: i32, to: i32| {
        Fixed::from_bits(from + (to - from) * (s - a.distance) / (b.distance - a.distance))
    };
    Point::new(
        entry + interpolate(a.x, b.x),
        Fixed::from_int(MAIN_Y) + interpolate(a.y, b.y) * sign,
    )
}
