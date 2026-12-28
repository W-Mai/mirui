//! Logical pixels for the controls. The field has a separate uniform scale.
use crate::gallery::play::marble::{Field, Page};
use crate::prelude::{StylePreset, style};

// The bars share one row at 480 px. On smaller displays the same
// controls grow to fill two rows, one on either side of the field.
pub(super) const GAP: i32 = 3;
pub(super) const TITLE: i32 = 48;
pub(super) const PLAY: i32 = 40;
pub(super) const EDIT: i32 = 40;
pub(super) const SCENES: i32 = 52;
pub(super) const SETTINGS: i32 = 62;
pub(super) const AUDIO: i32 = 34;
pub(super) const PAUSE: i32 = 34;
pub(super) const RECORD: i32 = 44;
pub(super) const DROP: i32 = 78;
pub(super) const ADJUST: i32 = 52;
pub(super) const ADD: i32 = 46;
pub(super) const REMOVE: i32 = 58;

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub width: i32,
    pub height: i32,
    pub bar: i32,
    pub status: i32,
    pub compact: bool,
}

const WIDE: u16 = 480;

pub(super) fn settings_inset(width: i32) -> i32 {
    if width < i32::from(WIDE) { 8 } else { 16 }
}

pub(super) fn layout((width, height): (u16, u16)) -> Layout {
    // A host can briefly report zero during a window transition. Keep
    // geometry valid until it publishes the final content size.
    let (width, height) = (width.max(240), height.max(240));
    let compact = width < WIDE;
    let bar = if !compact {
        28
    } else if height >= 300 {
        36
    } else {
        32
    };
    Layout {
        width: i32::from(width),
        height: i32::from(height),
        bar,
        status: if compact { 24 } else { 28 },
        compact,
    }
}

impl Layout {
    pub fn actions(self, page: Page) -> bool {
        !self.compact || matches!(page, Page::Play | Page::Edit)
    }

    pub fn page_height(self, page: Page) -> i32 {
        let dock = if self.compact && self.actions(page) {
            self.bar
        } else {
            0
        };
        (self.height - self.bar - dock - self.status).max(1)
    }

    pub fn field(self) -> Field {
        Field::fit(self.width, self.page_height(Page::Play))
    }

    pub fn header(self, sound: bool) -> StylePreset {
        let tabs = TITLE + PLAY + EDIT + SCENES + SETTINGS + GAP * 4 + 8;
        let width = if self.compact {
            self.width
        } else if sound {
            tabs + 6
        } else {
            tabs + 48
        };
        let mut padding = super::style::symmetric_padding(2, 4);
        if !self.compact {
            padding.left = crate::prelude::Dimension::px(TITLE + GAP + 4);
        }
        style!(width: width, height: self.bar,padding: padding)
    }

    pub fn dock(self, page: Page, audio: bool) -> StylePreset {
        let (x, y, width) = if self.compact {
            (4, self.height - self.bar, self.width - 8)
        } else {
            let edit = page == Page::Edit;
            let buttons = if edit {
                ADJUST + ADD + REMOVE + 2 * GAP
            } else {
                PAUSE + DROP + GAP
            };
            let sound = match (audio, edit) {
                (false, _) => 0,
                (true, true) => AUDIO + GAP,
                (true, false) => AUDIO + RECORD + 2 * GAP,
            };
            let width = buttons + sound;
            (self.width - width - 6, 0, width)
        };
        style!(left: x, top: y, width: width, height: self.bar)
    }

    pub fn inspector(self) -> StylePreset {
        let width = (self.width - 12).min(253);
        let height = (self.height - 8).min(252);
        let left = if self.compact {
            (self.width - width) / 2
        } else {
            self.width - width - 14
        };
        let top = (self.height - height) / 2;
        style!(left: left, top: top, frame: (width, height))
    }
}
