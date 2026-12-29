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
            (self.w / 2).clamp(188, 500)
        } else {
            self.w.min(580)
        }
    }
    pub fn band(self) -> i32 {
        self.card + self.line() + self.key + 4 * self.gap
    }
    pub fn preview(self) -> (i32, i32, i32, i32) {
        let w = if self.wide {
            self.w - self.controls()
        } else {
            self.w
        };
        let h = self.h - self.top - if self.wide { 0 } else { self.band() };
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
    pub fn hud_size(self) -> i32 {
        (self.w.min(self.h) / 11).clamp(22, 46)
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

use crate::gallery::play::shell_town::Page;

pub(super) fn workshop(page: Page) -> bool {
    matches!(page, Page::Forge | Page::Found | Page::Fleet)
}

pub(super) fn dialog(page: Page) -> bool {
    matches!(
        page,
        Page::Pause | Page::Guide | Page::Retreat | Page::Wreck | Page::Landfall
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
    pub fn panel(self, page: Page) -> Panel {
        let (width, height) = if page == Page::Sea {
            (
                (self.w - 32).min(366) + 8,
                self.key.max(self.line() + 4) + 8,
            )
        } else if workshop(page) {
            (self.controls(), self.band())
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
