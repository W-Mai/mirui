//! Rows below the targets. Place large mechanisms first so the pin lines
//! can break around them without closing the path out of a side track.
use super::{
    Floor, Kind, Run, Theme,
    pins::{EXTRA, feeds, pins},
};

impl Floor {
    pub(super) fn lanes(&mut self, run: &Run, level: u8, seed: u32) {
        use Kind::*;
        use Theme::*;
        let t = run.theme;
        let multi = level + 1 < run.floors();
        let high = run.stage >= 5;
        let late = run.stage >= 9;
        let mirror = seed & 4 != 0;
        let x = if mirror { 79 } else { 177 };

        for x in [50, 206] {
            self.orb(Bend, x, 196, 12);
        }

        // The first row of each rack presents the table's own mechanic.
        // Shooting through the gap, skimming an edge and entering the
        // outside track should all lead to different first contacts.
        match t {
            Candy => {
                self.bar(Pad, 67, 151, 12, 6, 6);
                self.bar(Pad, 189, 151, 12, -6, 6);
                if !high {
                    self.orb(Boost, 128, 142, 9);
                }
            }
            Forge => {
                self.bar(Ramp, 67, 150, 12, 5, 5);
                self.bar(Ramp, 189, 150, 12, -5, 5);
                if !high {
                    self.orb(Boost, 128, 144, 10);
                }
            }
            Pond => {
                self.bar(Pad, 177, 154, 11, -6, 5);
                if !high {
                    self.bar(Pad, 79, 148, 11, 6, 5);
                    self.orb(Boost, 121, 98, 10);
                }
            }
            Theme::Magnet => {
                self.bar(Ramp, 65, 149, 9, 10, 6);
                if !high {
                    self.orb(Kind::Magnet, 195, 148, 13);
                }
                self.orb(Boost, 128, 101, 9);
            }
            Windows => {
                for x in [66, 190] {
                    self.orb(Boost, x, if high { 160 } else { 155 }, 10);
                }
                if !high {
                    for x in [32, 224] {
                        self.orb(Peg, x, 97, 7);
                    }
                }
            }
            Ink => {
                self.bar(Panel, 74, 152, 19, 5, 4);
                self.bar(Panel, 182, 152, 19, -5, 4);
                if !high {
                    self.orb(Boost, 128, 101, 10);
                }
            }
            Pocket => {
                if !high {
                    self.bar(Thread, 176, 144, 27, 6, 2);
                    self.orb(Boost, 82, 159, 9);
                }
                self.orb(Boost, 127, 122, 8);
            }
            Theatre => {
                if !high {
                    self.bar(Kicker, 194, 148, 9, -4, 6);
                }
                self.orb(Boost, 128, 105, 8);
            }
            Hotpot => {
                if !high {
                    self.bar(Roll, 183, 148, 11, 7, 7);
                }
                self.bar(Roll, 73, 155, 11, -7, 7);
                self.orb(Boost, 132, 134, 9);
            }
            Deep => {
                if !high {
                    self.orb(Hoop, 179, 150, 12);
                }
                self.orb(Boost, 71, 154, 9);
            }
            Flats => {
                self.bar(Chute, 183, 150, 21, 7, 3);
                if !high {
                    self.orb(Boost, 68, 147, 9);
                }
            }
            Vinyl => {
                for (x, y) in [
                    (50, 86),
                    (112, 28),
                    (144, 28),
                    (206, 86),
                    (64, 132),
                    (192, 132),
                ] {
                    if self.free(x, y, 11) {
                        self.stud(x, y);
                    }
                }
            }
        }
        if multi {
            // Stagger the launch pads between floors. A banked shot
            // can reach the other side of the next floor through a warp.
            if !matches!(t, Candy | Pond) && self.free(230, 102, 14) && self.free(25, 48, 14) {
                self.orb(Warp, 230, 102, 11);
                self.orb(Warp, 25, 48, 11);
            }
            let at = if t == Vinyl {
                if mirror { 72 } else { 184 }
            } else {
                x
            };
            if self.free(at, 177, 14) {
                self.bar(Kicker, at, 177, 10, if mirror { 3 } else { -3 }, 4);
            }
        }
        if t == Vinyl {
            if late {
                for (x, y) in [
                    (46, 59),
                    (210, 59),
                    (104, 163),
                    (152, 163),
                    (94, 106),
                    (162, 106),
                ] {
                    if self.free(x, y, 12) {
                        self.stud(x, y);
                    }
                }
            }
            return;
        }
        if run.stage >= 3 {
            let at = if multi { 256 - x } else { x };
            if self.free(at, 177, 13) {
                self.bar(Ramp, at, 177, 14, if at < 128 { 5 } else { -5 }, 3);
            }
        }
        if late {
            if !multi && self.free(256 - x, 177, 13) {
                self.bar(Ramp, 256 - x, 177, 14, if x > 128 { 5 } else { -5 }, 3);
            }
            for (u, v) in [(55, 110), (201, 110), (127, 82), (128, 151)] {
                if self.free(u, v, 14) {
                    self.orb(Boost, u, v, 8);
                }
            }
        }
        // On repeat visits, retain the high bank shot from the outer lane.
        if run.stage > 9 {
            let x = if seed & 2 == 0 { 91 } else { 165 };
            let y = if level == 0 { 54 } else { 66 };
            // Reserve both tips as well as the centre of the angled bar.
            if self.free(x, y, 21) {
                self.bar(Ramp, x, y, 14, if x < 128 { 5 } else { -5 }, 3);
            }
        }
        let budget = match run.stage {
            1 => 22,
            2 => 24,
            3 | 4 => 26,
            5 | 6 => 28,
            7 | 8 => 30,
            _ => super::PARTS,
        };
        let shift = if run.stage == 1 {
            0
        } else {
            ((seed >> 6) % 3) as i16 * 5 - 5
        };
        let opening = run.stage < 3;
        if opening {
            for &(x, y) in feeds(t) {
                if self.free(x, y, 10) {
                    self.stud(x, y);
                }
            }
        }
        for &(x, y) in pins(t).iter().chain(EXTRA) {
            if self.parts().len() >= budget {
                break;
            }
            if opening && y >= 166 {
                continue;
            }
            let x = x + if y >= 166 { 0 } else { shift };
            // Leave at least one line past the first rank. In the opening
            // rooms the two lanes follow the launch angles of the targets.
            let lateral = (128 - x).abs();
            if opening && y > 83 && (lateral * 3 - (239 - y)).abs() < 34 {
                continue;
            }
            if y > 145 && lateral < 22 {
                continue;
            }
            if self.free(x, y, 10) {
                self.stud(x, y);
            }
        }
    }
}
