//! Only settle a turn once the next marble is seated. A suspended shot
//! reopens at its last aim, never with half of a chain reaction applied.
use super::{Floor, Kind, Marble, Page, Run, Theme, Workshop, board::PARTS, f, offset};
use crate::gallery::play::expeditions::{finish_packet, validate_packet};

const HEADER: usize = 37;
// The fixed mouths have no damage state. Their slots separate enduring
// targets and chapter mechanisms from the replaceable lower pin pattern.
const TRACK: u8 = 0x10;
const ROOM: usize = PARTS + 1;
const PAYLOAD: usize = HEADER + ROOM * 3;
pub(crate) const SAVE_LEN: usize = PAYLOAD + 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Checkpoint(pub(crate) [u8; SAVE_LEN]);

impl Default for Checkpoint {
    fn default() -> Self {
        Self([0; SAVE_LEN])
    }
}

impl Checkpoint {
    pub(super) fn capture(g: &Workshop) -> Self {
        let run = g.run;
        let mut b = [0; SAVE_LEN];
        b[..4].copy_from_slice(b"MWK1");
        b[4..8].copy_from_slice(&run.stage.to_le_bytes());
        b[8..12].copy_from_slice(&run.seed.to_le_bytes());
        b[12..16].copy_from_slice(&run.best.to_le_bytes());
        b[16..18].copy_from_slice(&run.visited.to_le_bytes());
        b[18] = run.theme as u8;
        b[19] = run.spring;
        b[20] = run.bank;
        b[21] = run.brake;
        b[22] = g.level;
        b[23] = g.spent;
        b[24] = match g.page {
            Page::Next => 1,
            Page::Reward => 2,
            Page::Lost => 3,
            _ => 0,
        };
        b[25] = run.muted as u8;
        b[26..31].copy_from_slice(&run.rack.map(|m| m as u8));
        b[31..35].copy_from_slice(&g.angle.to_bits().to_le_bytes());
        b[35] = g.started as u8;
        b[36] = run.enhanced;
        for (level, room) in g.rooms.iter().enumerate() {
            let j = HEADER + level * ROOM;
            b[j] = room.drop.to_int() as u8;
            for (i, p) in room.fixed_parts().iter().enumerate() {
                b[j + 1 + i] = if p.kind == Kind::Bend {
                    TRACK
                } else {
                    p.hp | ((p.shield as u8) << 2) | ((p.flip as u8) << 3)
                };
            }
        }
        finish_packet(&mut b, PAYLOAD);
        Self(b)
    }

    pub(super) fn sound(&mut self, muted: bool) {
        self.0[25] = muted as u8;
        finish_packet(&mut self.0, PAYLOAD);
    }

    pub(super) fn order(&mut self, rack: [Marble; 5]) {
        self.0[26..31].copy_from_slice(&rack.map(|m| m as u8));
        finish_packet(&mut self.0, PAYLOAD);
    }

    pub(crate) fn run(&self) -> Run {
        let b = &self.0;
        let read = |start| u32::from_le_bytes([b[start], b[start + 1], b[start + 2], b[start + 3]]);
        Run {
            stage: read(4),
            seed: read(8),
            best: read(12),
            visited: u16::from_le_bytes([b[16], b[17]]),
            theme: Theme::ALL[b[18] as usize],
            spring: b[19],
            bank: b[20],
            brake: b[21],
            enhanced: b[36],
            rack: core::array::from_fn(|i| Marble::ALL[b[i + 26] as usize]),
            muted: b[25] == 1,
        }
    }

    fn apply(&self, room: &mut Floor, level: usize) -> Option<()> {
        let b = &self.0;
        let j = HEADER + level * ROOM;
        if b[j] > 220 || b[j] % room.step != 0 {
            return None;
        }
        room.drop = f(b[j].into());
        let mut tracks = false;
        for (i, p) in room.fixed_parts_mut().iter_mut().enumerate() {
            let v = b[j + i + 1];
            if p.kind == Kind::Bend {
                if !tracks && v != TRACK {
                    // A pin-only tail can't identify the new sockets. Keep
                    // the run, the targets and the broken chapter pieces,
                    // and leave the new lower rows in their starting state.
                    return b[j + i + 1..j + ROOM]
                        .iter()
                        .all(|s| s & !9 == 0)
                        .then_some(());
                }
                if v != TRACK {
                    return None;
                }
                tracks = true;
                continue;
            }
            if v > 15 || v & 3 > p.hp || (v & 4 != 0 && !p.shield) {
                return None;
            }
            p.hp = v & 3;
            p.shield = v & 4 != 0;
            if p.flip != (v & 8 != 0) {
                if p.kind != Kind::Pad {
                    return None;
                }
                p.flip = !p.flip;
                p.dy = -p.dy;
            }
        }
        Some(())
    }

    pub(crate) fn decode(b: &[u8]) -> Option<Self> {
        validate_packet(b, PAYLOAD).ok()?;
        if &b[..4] != b"MWK1"
            || b[18] >= 12
            || b[19] > 3
            || b[20] > 3
            || b[24] > 3
            || b[25] > 1
            || b[26..31].iter().any(|v| *v > 3)
            || b[35] > 1
            || b[36] & !14 != 0
        {
            return None;
        }
        let save = Self(b.try_into().ok()?);
        let run = save.run();
        if run.stage == 0
            || b[22] >= run.floors()
            || b[23] >= run.capacity()
            || run.visited.count_ones() > 3
            || run.visited >= 4096
            || save.angle().unsigned_abs() > 80 * 256
        {
            return None;
        }
        let end = HEADER + ROOM * usize::from(run.floors());
        if b[end..PAYLOAD].iter().any(|&v| v != 0) {
            return None;
        }
        if b[24] == 1 {
            return (run.starts_chapter() && run.stage > 1 && run.visited.count_ones() < 3)
                .then_some(save);
        }
        if run.visited & run.theme.bit() == 0
            || b[24] == 2 && (b[22] + 1 != run.floors() || b[23] != 0)
        {
            return None;
        }
        for i in 0..run.floors() {
            let mut room = Floor::build(&run, i);
            save.apply(&mut room, i.into())?;
            if b[22] == i
                && ((b[24] == 2) != (room.targets() == 0) || (b[24] == 3) != room.crossed(0))
            {
                return None;
            }
        }
        Some(save)
    }

    fn angle(&self) -> i32 {
        let b = &self.0;
        i32::from_le_bytes([b[31], b[32], b[33], b[34]])
    }
}

impl Workshop {
    pub(crate) fn restore(&mut self, save: Checkpoint) {
        self.run = save.run();
        self.start_stage();
        self.checkpoint = save;
        self.level = save.0[22];
        self.camera = offset(self.level.into()).y;
        self.spent = save.0[23];
        self.angle = crate::types::Fixed::from_bits(save.angle());
        self.started = save.0[35] != 0;
        if save.0[24] != 1 {
            for (i, room) in self.rooms[..usize::from(self.run.floors())]
                .iter_mut()
                .enumerate()
            {
                save.apply(room, i).expect("validated marble checkpoint");
                room.fit_rim();
            }
        }
        self.open(match save.0[24] {
            1 => Page::Next,
            2 => Page::Reward,
            3 => Page::Lost,
            _ => Page::Play,
        });
        self.revision = 0;
    }
}
