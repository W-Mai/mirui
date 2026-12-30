//! Additional kickers and pins for non-square viewports.
use super::{Floor, Kind, f, point};

impl Floor {
    // Fixed launch lanes should not become a long unbroken approach on
    // portrait screens. Keep an open middle through the extra banks and
    // put their spring faces in line with the two outside feeds.
    pub(in super::super) fn fit_rim(&mut self) {
        self.len = self.fixed;
        if self.fixed == 0 {
            return;
        }
        let extra = self.loft.to_int();
        let wide = self.edge.to_int() - 128;
        if self.record_travel != 0 {
            let lip = 199 + self.record_shift().to_int();
            let span = 178 - lip;
            // The lower row retracts with the disc as the needle descends.
            if span >= 45 {
                for side in [-1, 1] {
                    let n = if span > 130 {
                        3
                    } else if span > 76 {
                        2
                    } else {
                        1
                    };
                    for j in 0..n {
                        let y = lip + (span * (2 * j + 1)) / (2 * n);
                        let dx = if j == 1 { 48 } else { 78 };
                        self.post(128 + side * dx, y, 9);
                        self.post(128 + side * (dx - 23), y + 14, 5);
                    }
                }
            }
        } else if extra >= 70 {
            for side in [-1, 1] {
                let front = if side < 0 { 102 } else { 104 };
                self.post(128 + side * front, 116 - extra / 10, 8);
                self.post(128 + side * 70, 157 - extra / 12, 5);
                if extra >= 142 {
                    self.post(128 + side * 97, 102 - extra * 2 / 5, 9);
                    self.post(128 + side * 67, 80 - extra * 2 / 5, 5);
                }
                if extra >= 218 {
                    self.post(128 + side * 63, 64 - extra * 3 / 4, 9);
                    self.post(128 + side * 94, 39 - extra * 3 / 4, 5);
                }
            }
        }
        if wide >= 36 {
            for side in [-1, 1] {
                // A wide window has an entire second bank outside the
                // record. Stagger its studs to put rebounds across the disc.
                let wall = 128 + side * (128 + wide);
                let gap = if self.record_travel != 0 {
                    wide / 2 + 4
                } else {
                    15
                };
                let line = wall - side * gap;
                for (inset, y, r) in [(0, 65, 9), (14, 87, 5), (0, 107, 5)] {
                    self.post(line - side * inset, y, r);
                }
                if wide >= 94 {
                    self.post(wall - side * 58, 125, 8);
                    self.post(wall - side * 81, 151, 5);
                }
                // Follow the outside rail as it moves outward. A pin
                // anchored to the middle blocks direct shots at the ramps.
                let bank = wall - side * 77;
                self.post(bank, 182, 8);
                if wide < 94 {
                    self.post(bank + side * 21, 167, 5);
                    self.post(bank, 124, 8);
                }
            }
        }
    }

    fn post(&mut self, x: i32, y: i32, r: u8) {
        let spot = point(x, y);
        // The tonearm is scenery. Keep the top of its needle and the
        // moving red stylus clear when the side banks expand.
        if self.record_travel != 0
            && (x - 228).abs() <= 16 + i32::from(r)
            && (y - 78 - self.record_shift().to_int()).abs() <= 44 + i32::from(r)
        {
            return;
        }
        for &p in self.parts() {
            // The fitted banks have no entries in the save. Reserve
            // broken pieces' spaces too, so a reload cannot move a pin.
            let d = spot - self.center(p, 0);
            let gap =
                i32::from(r + p.r) + i32::from(p.dx) + if p.kind == Kind::Hoop { 13 } else { 6 };
            if d.dot(d) < f(gap * gap) {
                return;
            }
        }
        self.orb(Kind::Rebound, x as i16, y as i16, r);
    }
}
