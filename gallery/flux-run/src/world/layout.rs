use super::{CELL_SIZE, MAX_SIDE, add, offset};
use mirui::types::Fixed;

const MAX_CELLS: usize = MAX_SIDE * MAX_SIDE;

/// Fixed-size harbor occupancy, bridge orientation, and building height grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Layout {
    pub(super) side: u8,
    pub(super) land: [u32; MAX_SIDE],
    pub(super) deck: [u32; MAX_SIDE],
    pub(super) crossings: [u32; MAX_SIDE],
    pub(super) east_west: [u32; MAX_SIDE],
    pub(super) obstacles: [u32; MAX_SIDE],
    pub(super) heights: [[u8; MAX_SIDE]; MAX_SIDE],
}

impl Layout {
    pub(super) fn empty(side: usize) -> Self {
        Self {
            side: side as u8,
            land: [0; MAX_SIDE],
            deck: [0; MAX_SIDE],
            crossings: [0; MAX_SIDE],
            east_west: [0; MAX_SIDE],
            obstacles: [0; MAX_SIDE],
            heights: [[0; MAX_SIDE]; MAX_SIDE],
        }
    }

    pub(crate) fn side(&self) -> usize {
        usize::from(self.side)
    }

    pub(crate) fn extent(&self) -> i32 {
        i32::from(self.side) * CELL_SIZE
    }

    pub(crate) fn blocked(&self, x: usize, z: usize) -> bool {
        self.obstacles[z] & (1 << x) != 0
    }

    pub(crate) fn building_height(&self, x: usize, z: usize) -> u8 {
        if self.blocked(x, z) {
            self.heights[z][x].max(4)
        } else {
            0
        }
    }

    pub(crate) fn cell(&self, [x, z]: [Fixed; 2]) -> [usize; 2] {
        [x, z]
            .map(|v| (v.to_int().div_euclid(CELL_SIZE)).clamp(0, i32::from(self.side) - 1) as usize)
    }

    pub(crate) fn on_land(&self, x: usize, z: usize) -> bool {
        self.land[z] & (1 << x) != 0
    }

    pub(crate) fn on_bridge(&self, [x, z]: [usize; 2]) -> bool {
        self.crossings[z] & (1 << x) != 0
    }

    pub(super) fn side_crossing(&self, from: [usize; 2], to: [usize; 2]) -> bool {
        let axes = |[x, z]: [usize; 2]| {
            self.on_bridge([x, z])
                .then_some(usize::from(self.east_west[z] & (1 << x) == 0))
        };
        let a = axes(from);
        let b = axes(to);
        a != b && a.or(b).is_some_and(|axis| from[axis] == to[axis])
    }

    pub(crate) fn passable(&self, x: usize, z: usize) -> bool {
        self.deck[z] & (1 << x) != 0 && !self.blocked(x, z)
    }

    pub(crate) fn open(&self, point: [Fixed; 2]) -> bool {
        let radius = Fixed::from_ratio(5, 4);
        let [left, top] = self.cell(point.map(|v| v - radius));
        let [right, bottom] = self.cell(point.map(|v| v + radius));
        (top..=bottom).all(|z| (left..=right).all(|x| self.passable(x, z)))
    }

    pub(crate) fn center(&self, [x, z]: [usize; 2]) -> [Fixed; 2] {
        [x, z].map(|v| {
            Fixed::from_int(v as i32 * CELL_SIZE + CELL_SIZE / 2)
                .clamp(Fixed::from_int(2), Fixed::from_int(self.extent() - 2))
        })
    }

    pub(crate) fn direct(&self, from: [Fixed; 2], to: [Fixed; 2]) -> bool {
        self.clear_segment(from, to, |point| self.open(point))
    }

    pub(crate) fn rope_clear(&self, from: [Fixed; 2], to: [Fixed; 2]) -> bool {
        self.clear_segment(from, to, |point| {
            let [x, z] = self.cell(point);
            self.passable(x, z)
        })
    }

    fn clear_segment(
        &self,
        from: [Fixed; 2],
        to: [Fixed; 2],
        open: impl Fn([Fixed; 2]) -> bool,
    ) -> bool {
        let delta = offset(to, from);
        let steps = delta[0]
            .abs()
            .max(delta[1].abs())
            .ceil()
            .to_int()
            .div_euclid(2)
            + 1;
        let stride = delta.map(|v| v / steps);
        let mut point = from;
        for _ in 0..steps {
            let next = add(point, stride);
            if !open(next) || self.side_crossing(self.cell(point), self.cell(next)) {
                return false;
            }
            point = next;
        }
        open(to) && !self.side_crossing(self.cell(point), self.cell(to))
    }

    pub(crate) fn way_to(&self, from: [Fixed; 2], to: [Fixed; 2]) -> Option<[Fixed; 2]> {
        const UNSEEN: u16 = u16::MAX;
        let side = self.side();
        let idx = |[x, z]: [usize; 2]| x + z * side;
        let pos = |i: usize| [i % side, i / side];
        let start = idx(self.cell(from));
        let end = idx(self.cell(to));
        let mut first = [UNSEEN; MAX_CELLS];
        let mut queue = [0u16; MAX_CELLS];
        first[start] = start as u16;
        queue[0] = start as u16;
        let mut head = 0;
        let mut tail = 1;
        while head < tail {
            let current = usize::from(queue[head]);
            head += 1;
            if current == end {
                return Some(self.center(pos(usize::from(first[end]))));
            }
            let [x, z] = pos(current);
            for [nx, nz] in [
                [(x + 1).min(side - 1), z],
                [x, (z + 1).min(side - 1)],
                [x.saturating_sub(1), z],
                [x, z.saturating_sub(1)],
            ] {
                let next = idx([nx, nz]);
                if first[next] != UNSEEN
                    || !self.passable(nx, nz)
                    || self.side_crossing([x, z], [nx, nz])
                {
                    continue;
                }
                first[next] = if current == start {
                    next as u16
                } else {
                    first[current]
                };
                queue[tail] = next as u16;
                tail += 1;
            }
        }
        None
    }

    pub(super) fn connected_from(&self, start_cell: [usize; 2]) -> [u32; MAX_SIDE] {
        let side = self.side();
        let idx = |[x, z]: [usize; 2]| x + z * side;
        let pos = |i: usize| [i % side, i / side];
        let mut visited = [0u32; MAX_SIDE];
        if !self.passable(start_cell[0], start_cell[1]) {
            return visited;
        }
        let mut queue = [0u16; MAX_CELLS];
        visited[start_cell[1]] |= 1 << start_cell[0];
        queue[0] = idx(start_cell) as u16;
        let mut head = 0;
        let mut tail = 1;
        while head < tail {
            let [x, z] = pos(usize::from(queue[head]));
            head += 1;
            for [nx, nz] in [
                [(x + 1).min(side - 1), z],
                [x, (z + 1).min(side - 1)],
                [x.saturating_sub(1), z],
                [x, z.saturating_sub(1)],
            ] {
                if visited[nz] & (1 << nx) != 0
                    || !self.passable(nx, nz)
                    || self.side_crossing([x, z], [nx, nz])
                {
                    continue;
                }
                visited[nz] |= 1 << nx;
                queue[tail] = idx([nx, nz]) as u16;
                tail += 1;
            }
        }
        visited
    }
}
