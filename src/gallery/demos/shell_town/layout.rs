//! Layout in logical pixels. The chart uses the same anchors for drawing,
//! keyboard selection and hit testing. No pixel from an atlas is a hit box.

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub w: i32,
    pub h: i32,
    pub top: i32,
    pub gap: i32,
    pub key: i32,
    pub card: i32,
    pub body: u16,
    pub title: u16,
    pub wide: bool,
}

pub(super) fn layout((w, h): (u16, u16)) -> Layout {
    let w = i32::from(w.max(240));
    let h = i32::from(h.max(240));
    let short = w.min(h);
    let (body, title) = match short {
        0..=279 => (12, 16),
        280..=354 => (14, 18),
        355..=439 => (16, 20),
        440..=559 => (18, 24),
        _ => (20, 28),
    };
    Layout {
        w,
        h,
        body,
        title,
        wide: w * 5 >= h * 6 && w >= 320,
        top: (short / 8).clamp(40, 76),
        gap: (short / 54).clamp(4, 12),
        key: (short / 7).clamp(40, 76),
        card: (short * 26 / 100).clamp(60, 136),
    }
}

#[derive(Debug, Copy, Clone)]
pub(super) struct Spot {
    pub left: i32,
    pub top: i32,
    pub side: i32,
}

impl Layout {
    pub fn line(self) -> i32 {
        i32::from(self.body) + self.gap * 2
    }
    pub fn margin(self) -> i32 {
        self.gap * 2
    }
    pub fn controls(self) -> i32 {
        if self.wide {
            // Leave room for a three-digit price and its unit on either key.
            let pair = i32::from(self.body) * 15 + 8;
            (self.w / 2).clamp(pair, 500)
        } else {
            self.w.min(580)
        }
    }
    pub fn band(self, page: Page) -> i32 {
        let benefit = if page == Page::Fleet {
            self.line() - self.gap
        } else {
            0
        };
        self.card + self.line() + self.key + 4 * self.gap + benefit
    }
    pub fn preview(self, page: Page) -> (i32, i32, i32, i32) {
        let w = if self.wide {
            self.w - self.controls()
        } else {
            self.w
        };
        let h = self.h - self.top - if self.wide { 0 } else { self.band(page) };
        (0, self.top, w, h.max(1))
    }
    pub fn chart(self, i: usize) -> Spot {
        let top = self.top;
        let bottom = self.h - self.key - self.margin() - self.line();
        let height = (bottom - top).max(120);
        let side = (height * 48 / 100).clamp(54, (self.w * 34 / 100).clamp(60, 180));
        let (x, y) = if self.w * 10 > height * 19 {
            [(18, 65), (49, 33), (81, 57)][i]
        } else if height * 10 > self.w * 11 {
            [(30, 82), (35, 18), (70, 50)][i]
        } else {
            [(27, 75), (33, 23), (74, 48)][i]
        };
        let cx = (self.w * x / 100).clamp(side / 2 + 2, self.w - side / 2 - 2);
        let cy = (height * y / 100).clamp(side / 2, height - side / 2);
        Spot {
            left: cx - side / 2,
            top: top + cy - side / 2,
            side,
        }
    }
    pub fn route_at(self, page: Page, x: i32, y: i32) -> Option<u8> {
        let count = if page == Page::Chart { 3 } else { 8 };
        (0..count)
            .find(|&i| {
                let b = if page == Page::Chart {
                    let s = self.chart(i);
                    Panel {
                        x: s.left,
                        y: s.top,
                        width: s.side,
                        height: s.side,
                    }
                } else {
                    self.atlas(i)
                };
                (b.x..b.x + b.width).contains(&x) && (b.y..b.y + b.height).contains(&y)
            })
            .map(|i| i as u8)
    }

    pub fn atlas(self, index: usize) -> Panel {
        let h = self.h - self.top - self.key - self.line() - self.margin() - self.gap - 8;
        let portrait = h > self.w;
        let (cols, rows) = if portrait { (2, 4) } else { (4, 2) };
        let w = (self.w / cols).min(200);
        let hcell = (h / rows).min(184);
        let col = index as i32 % cols;
        let row = index as i32 / cols;
        Panel {
            x: (self.w - w * cols) / 2 + col * w + 2,
            y: self.top + (h - hcell * rows) / 2 + row * hcell + 2,
            width: w - 4,
            height: hcell - 4,
        }
    }
    pub fn hud_size(self) -> i32 {
        (self.w.min(self.h) / 11).clamp(22, 46)
    }
    pub fn nav_slot(self, page: Page) -> i32 {
        self.wallet()
            - if matches!(page, Page::Pastime | Page::Album) {
                12
            } else {
                0
            }
    }
    pub fn rail_gap(self) -> i32 {
        (self.top / 9).max(4)
    }
    pub fn mark(self) -> i32 {
        i32::from(self.body) + 4
    }
    pub fn launch_font(self) -> u16 {
        if self.body == 20 && self.controls() >= 360 {
            self.title
        } else {
            (self.body + 2).min(20)
        }
    }
    // Both ends carry a sprite. Reserve seven em for the longest translation
    // and a clear gap on each side of the play arrow / label group.
    pub fn launch_trim(self, width: i32) -> i32 {
        let center = self.mark() + self.gap + i32::from(self.launch_font()) * 7;
        ((width - center) / 2 - self.gap).clamp(0, self.key * 4 / 5)
    }
    pub fn wallet(self) -> i32 {
        (self.body as i32 * 5 + 4).max(64)
    }
    pub fn dial(self) -> i32 {
        (self.body as i32 * 6 + 1).max(70)
    }
    pub fn modal_width(self) -> i32 {
        (self.w - self.margin() * 2).min(420)
    }
    pub fn modal_height(self, pause: bool) -> i32 {
        let room = self.h - self.margin() * 2;
        if pause {
            // Three label baselines, three touch rows and an even rhythm on tall screens.
            room.min(self.line() * 3 + 24 + 3 * self.key + self.gap * 9)
        } else {
            room.min((self.modal_width() * 9 / 10).clamp(228, 370))
        }
    }
}

use crate::gallery::play::shell_town::{Menu, Page};

pub(super) fn workshop(page: Page) -> bool {
    matches!(page, Page::Forge | Page::Found | Page::Fleet | Page::Pier)
}

pub(super) fn dialog(page: Page) -> bool {
    matches!(
        page,
        Page::Pause | Page::Guide | Page::Retreat | Page::Wreck | Page::Landfall | Page::Prize
    )
}

// The same native controls move between the lower deck, a side rail, and
// the centred dialog. Keep the play area and the hit boxes on one grid.
pub(super) struct Panel {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Layout {
    // The same short-edge sizes apply in the right pane of a landscape
    // screen. The drawing beside the controls never overlaps a hit target.
    pub fn pane(self, page: Page) -> Self {
        if !page.outfitting() {
            return self;
        }
        let w = if self.wide {
            (self.w / 2).max(240)
        } else {
            self.w
        };
        let mut pane = layout((w as u16, self.h as u16));
        let lines = pane.line() * 2 + 4;
        let rows = if matches!(page, Page::Sails | Page::Patterns) {
            2
        } else {
            1
        };
        let available = pane.h - pane.top - 2 * pane.key - 4 * pane.gap - lines;
        pane.card = if rows == 2 {
            ((available + pane.key) / 2).clamp(48, pane.card)
        } else {
            available.clamp(60, pane.card)
        };
        pane
    }
    pub fn panel(self, page: Page) -> Panel {
        if page.outfitting() {
            let p = self.pane(page);
            let detail = (p.line() * 2 + 4).max(54);
            let height = match page {
                Page::Refit => p.card + 2 * p.key + detail + 4 * p.gap,
                Page::Passage => p.card + p.key + detail + 3 * p.gap,
                Page::Patterns | Page::Sails => 2 * p.card + p.key + detail + 4 * p.gap,
                _ => p.h - p.top,
            }
            .min(p.h - p.top);
            return Panel {
                x: self.w - p.w,
                y: p.h - height,
                width: p.w,
                height,
            };
        }
        if page == Page::Album {
            return Panel {
                x: 0,
                y: self.h - self.key,
                width: self.w,
                height: self.key,
            };
        }
        let (width, height) = if page == Page::Sea {
            (
                (self.w - 32).min(366) + 8,
                self.key.max(self.line() + 4) + 8,
            )
        } else if workshop(page) {
            (self.controls(), self.band(page))
        } else if dialog(page) {
            (self.modal_width(), self.modal_height(page == Page::Pause))
        } else {
            (
                self.w.min(516) - self.margin() + 8,
                self.key + self.line() + self.gap + 12,
            )
        };
        let (x, y) = if self.wide && workshop(page) {
            (self.w - width, self.top + (self.h - self.top - height) / 2)
        } else if dialog(page) {
            ((self.w - width) / 2, (self.h - height) / 2)
        } else {
            (
                (self.w - width) / 2,
                self.h - height - if workshop(page) { 0 } else { self.gap - 4 },
            )
        };
        Panel {
            x,
            y,
            width,
            height,
        }
    }
}

// Board coordinates are also the input contract. A square watch has 40px
// per cell in the market. On wide screens the skiff and beacon sit outside
// the board, leaving the whole mirror face available for touch.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grid {
    pub x: i32,
    pub y: i32,
    pub step: i32,
    pub cells: i32,
}

impl Layout {
    /// The pier uses larger live areas than the islands on the water.
    pub fn harbor(self) -> Spot {
        let h = self.h - self.top - self.key - self.margin();
        let size = (self.w - self.margin()).min(h * 112 / 100);
        let side = (size / 4 + 12).max(46);
        Spot {
            left: self.w / 2 - size * 35 / 100 - side / 2,
            top: (self.top + h / 2 + size * 36 / 100 - side / 2).min(self.top + h - side),
            side,
        }
    }

    // Coordinates inside the illustrated strip. The same strip is used
    // by the art and by the tap surface below the dock controls.
    pub fn postcard(self, menu: Menu) -> Panel {
        let panel = self.panel(menu.page);
        // The illustration grows into the space of a hidden detail row.
        let lines = 2 + i32::from(super::words::second(menu));
        Panel {
            x: panel.x + 4,
            y: panel.y + self.line() + 12,
            width: panel.width - 8,
            height: panel.height - lines * self.line() - self.key - 16,
        }
    }
    pub fn fishing_spot(self, spot: i32) -> Spot {
        let short = self.w.min(self.h);
        let side = (short / 5).clamp(43, 85);
        Spot {
            left: self.w / 2 + (spot - 1) * (side + 4) - side / 2,
            top: self.h - short / 7 - side / 2,
            side,
        }
    }

    pub fn spot_at(self, x: i32, y: i32) -> Option<u8> {
        (0..3).find(|&i| {
            let spot = self.fishing_spot(i32::from(i));
            (0..spot.side).contains(&(x - spot.left)) && (0..spot.side).contains(&(y - spot.top))
        })
    }

    pub fn grid(self, n: i32) -> Grid {
        let room = self.h - self.top - if n == 3 { self.key } else { 0 };
        let border = if n == 4 {
            (self.w / 4).clamp(54, 138)
        } else {
            self.margin() * 2
        };
        let inset = if n == 3 { 2 } else { 5 };
        let step = (room - 2 * inset).min(self.w - border).min(540) / n;
        let side = step * n;
        Grid {
            x: (self.w - side) / 2,
            y: self.top + (room - side) / 2,
            step,
            cells: n,
        }
    }
}
impl Grid {
    pub fn side(self) -> i32 {
        self.step * self.cells
    }
    pub fn center(self, index: u8) -> (i32, i32) {
        let i = i32::from(index);
        (
            self.x + i % self.cells * self.step + self.step / 2,
            self.y + i / self.cells * self.step + self.step / 2,
        )
    }
    pub fn hit(self, x: i32, y: i32) -> Option<u8> {
        let (x, y) = (x - self.x, y - self.y);
        ((0..self.side()).contains(&x) && (0..self.side()).contains(&y))
            .then(|| (y / self.step * self.cells + x / self.step) as u8)
    }
}
