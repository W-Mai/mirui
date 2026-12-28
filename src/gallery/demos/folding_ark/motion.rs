//! A rapid second key can turn the hull before its previous edge has
//! landed. Keep the remaining hinges and the angle already shown. The
//! entire route still runs inside one input beat.
use crate::types::Fixed;

pub(super) type Footprint = ([u8; 2], u8);
const CAPACITY: usize = 8;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Hinges {
    stops: [Footprint; CAPACITY],
    last: u8,
    angle: Fixed,
}

impl Hinges {
    pub(super) fn at(place: Footprint) -> Self {
        Self {
            stops: [place; CAPACITY],
            last: 0,
            angle: Fixed::ZERO,
        }
    }

    fn progress(self, travel: Fixed) -> (usize, Fixed) {
        let time = (travel * 4 / 3).min(Fixed::ONE);
        let sweep = time * (Fixed::from_int(2) + time) / 3;
        let distance = self.angle + (Fixed::from_int(i32::from(self.last)) - self.angle) * sweep;
        (distance.to_int() as usize, distance.fract())
    }

    pub(super) fn segment(self, travel: Fixed) -> (Footprint, Footprint, Fixed) {
        let (i, angle) = self.progress(travel);
        (
            self.stops[i],
            self.stops[(i + 1).min(self.last as usize)],
            angle,
        )
    }

    pub(super) fn append(mut self, travel: Fixed, to: Footprint) -> Self {
        let (done, angle) = self.progress(travel);
        self.stops.copy_within(done..=self.last as usize, 0);
        self.last -= done as u8;
        self.angle = angle;
        let i = usize::from(self.last);
        if i > 0 && self.stops[i - 1] == to {
            // An undo during the current turn reverses its hinge. A turn
            // still waiting behind another one can just disappear.
            if i == 1 && angle > Fixed::ZERO {
                self.stops.swap(0, 1);
                self.angle = Fixed::ONE - angle;
            } else {
                self.last -= 1;
            }
        } else {
            if i == CAPACITY - 1 {
                // At extreme key-repeat rates retain the newest moves.
                self.stops.copy_within(1.., 0);
                self.last -= 1;
                self.angle = Fixed::ZERO;
            }
            self.last += 1;
            self.stops[self.last as usize] = to;
        }
        self
    }

    pub(super) fn contact(self, travel: Fixed) -> Option<(Footprint, Footprint, Fixed)> {
        let k = (travel * 4 - Fixed::from_int(3)).max(Fixed::ZERO);
        let i = self.last as usize;
        (i > 0 && k > Fixed::ZERO && k < Fixed::ONE).then(|| (self.stops[i - 1], self.stops[i], k))
    }
}
