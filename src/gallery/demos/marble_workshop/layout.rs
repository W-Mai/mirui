use crate::gallery::play::marble_workshop::Page;

pub(super) struct Size {
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) key: i32,
    pub(super) head: i32,
    pub(super) gap: i32,
    pub(super) small: i32,
    pub(super) body: i32,
    pub(super) title: i32,
}

impl Size {
    pub(super) fn rack(&self, n: u8) -> i32 {
        6 + self.small * i32::from(n)
    }
    pub(super) fn counter(&self, stage: u32) -> i32 {
        let columns = if stage <= 9 {
            4
        } else {
            (stage.ilog10() as i32 + 1).max(3)
        };
        (columns * self.small * 2 / 3) + 6
    }
}

pub(super) fn size(viewport: (u16, u16), page: Page) -> Size {
    let w = i32::from(viewport.0).max(2);
    let h = i32::from(viewport.1).max(2);
    let scale = w.min(h).clamp(240, 480);
    let gap = scale / 60;
    let head = scale * 30 / 240;
    let key = scale * 40 / 240;
    let height = match page {
        Page::Choose => scale - 4,
        Page::Next => scale - key + gap,
        Page::Pause | Page::Reward | Page::Guide | Page::Order => scale - 16,
        _ => scale * 4 / 5,
    };
    let (small, body, title) = match scale {
        ..=301 => (12, 14, 16),
        302..=368 => (14, 16, 20),
        369..=430 => (16, 18, 24),
        _ => (18, 20, 28),
    };
    Size {
        width: (w - 6).min(scale * 5 / 4),
        height: height.min(h),
        key,
        head,
        gap,
        small,
        body,
        title,
    }
}
