//! Flagged urchins reserve an ordinary berth. A flag is a promise about
//! a particular patch of water, so never move an entry after its warning.
use super::sea::{unit, within};
use super::{Effect, Enemy, Foe, Move, Town, Vec2};

#[derive(Default, Debug)]
pub(crate) struct Chase {
    pub(crate) at: Vec2,
    due: u16,
    deadline: u16,
    waiting: bool,
}

impl Chase {
    pub(crate) fn visible(&self) -> bool {
        self.due != 0
    }
}

impl Town {
    fn entry_clear(&self, at: Vec2) -> bool {
        let size = self.sea.size;
        size.edge(at, 57, 18) == at
            && !within(at - self.sea.player.pos, 72)
            && self.sea.obstruction(at, 12).is_none()
            && self
                .sea
                .foes
                .iter()
                .flatten()
                .all(|e| !within(e.pos - at, 26))
    }

    fn mark_entry(&mut self) {
        let mut state = Chase::default();
        let order = usize::from(self.sea.elapsed / 50) + self.trip.route as usize;
        let slots = [
            (22, 118),
            (231, 140),
            (105, 61),
            (186, 232),
            (22, 210),
            (230, 70),
            (49, 231),
            (165, 60),
        ];
        for i in 0..slots.len() {
            let (x, y) = slots[(order + i) % slots.len()];
            let at = self.sea.size.at(x, y);
            if self.entry_clear(at) {
                state.at = at;
                state.due = self.sea.elapsed + 50;
                state.deadline = state.due + 150;
                break;
            }
        }
        self.sea.skills.chase = state;
    }

    // Return true only when the ordinary reinforcement is being deferred
    // or replaced. An active enemy, including one winding up, is never taken.
    pub(super) fn pursue(&mut self, reinforcement: bool) -> bool {
        if !self.outfit.rig.pursuit || self.trip.leg == 2 || !self.sea.high {
            return false;
        }
        let now = self.sea.elapsed;
        if matches!(now, 450 | 1200) {
            self.mark_entry();
        }
        let chase = &self.sea.skills.chase;
        if chase.waiting {
            if !reinforcement || self.full() {
                return false;
            }
            self.mark_entry();
            return true;
        }
        if !chase.visible() || now < chase.due {
            return false;
        }
        let at = chase.at;
        if self.full() {
            if now >= chase.deadline {
                self.sea.skills.chase = Chase {
                    waiting: true,
                    ..Default::default()
                };
            }
            return false;
        }
        self.sea.skills.chase = Chase::default();
        if !self.entry_clear(at) {
            return false;
        }
        let Some(slot) = self.sea.foes.iter().position(Option::is_none) else {
            return false;
        };
        self.sea.skills.spawned(slot);
        self.sea.foes[slot] = Some(Enemy {
            kind: Foe::Urchin,
            mode: Move::Swim,
            hp: 5,
            elite: true,
            rush: 1,
            time: 20,
            pos: at,
            aim: unit(self.sea.player.pos - at),
            hurt: 0,
        });
        self.sea.burst(Effect::Spray, at);
        reinforcement
    }
}
