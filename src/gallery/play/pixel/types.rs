use crate::core::i18n::Phrase;
use crate::tr;

pub(crate) const GRID_WIDTH: u8 = 12;
pub(crate) const GRID_HEIGHT: u8 = 12;
pub(crate) const FRAME_COUNT: u8 = 4;
pub(crate) const COLOR_COUNT: u8 = 12;
pub(crate) const TEMPLATE_COUNT: u8 = 4;
pub(crate) const KITTEN: u8 = 3;
const PIXELS_PER_FRAME: usize = GRID_WIDTH as usize * GRID_HEIGHT as usize;
pub(super) const PACKED_BYTES: usize = PIXELS_PER_FRAME * FRAME_COUNT as usize / 2;
pub(super) const HISTORY_CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PixelClipboardStatus {
    Ready,
    Copied,
    Cut,
    Pasted,
    Changed,
    Unavailable,
}

impl PixelClipboardStatus {
    /// What the last clipboard action did; empty once something is edited.
    pub(crate) const fn label(self) -> Phrase {
        match self {
            Self::Ready => tr!(en: "", zh: ""),
            Self::Copied => tr!(en: "COPIED", zh: "已复制"),
            Self::Cut => tr!(en: "CUT", zh: "已剪切"),
            Self::Pasted => tr!(en: "PASTED", zh: "已粘贴"),
            Self::Changed => tr!(en: "COPIED, NOT CUT", zh: "已复制，未剪切"),
            Self::Unavailable => tr!(en: "NO CLIPBOARD", zh: "剪贴板不可用"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PixelFrame([u8; PIXELS_PER_FRAME / 2]);

impl PixelFrame {
    pub(crate) const EMPTY: Self = Self([0; PIXELS_PER_FRAME / 2]);

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; PIXELS_PER_FRAME / 2] = bytes.try_into().ok()?;
        if bytes
            .iter()
            .any(|byte| byte & 0x0f > COLOR_COUNT || byte >> 4 > COLOR_COUNT)
        {
            return None;
        }
        Some(Self(bytes))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PixelFrames {
    bytes: [u8; PACKED_BYTES],
}

impl PixelFrames {
    pub(super) const EMPTY: Self = Self {
        bytes: [0; PACKED_BYTES],
    };

    /// Frames read back from [`Self::bytes`], or `None` when a pixel names a
    /// colour outside the palette.
    #[cfg(any(feature = "persistence", test))]
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; PACKED_BYTES] = bytes.try_into().ok()?;
        if bytes
            .iter()
            .any(|byte| byte & 0x0f > COLOR_COUNT || byte >> 4 > COLOR_COUNT)
        {
            return None;
        }
        Some(Self { bytes })
    }

    #[cfg(any(feature = "persistence", test))]
    pub(super) const fn bytes(&self) -> &[u8; PACKED_BYTES] {
        &self.bytes
    }

    const fn index(frame: u8, x: u8, y: u8) -> Option<usize> {
        if frame >= FRAME_COUNT || x >= GRID_WIDTH || y >= GRID_HEIGHT {
            return None;
        }
        Some(frame as usize * PIXELS_PER_FRAME + y as usize * GRID_WIDTH as usize + x as usize)
    }

    pub(crate) fn get(&self, frame: u8, x: u8, y: u8) -> u8 {
        let Some(index) = Self::index(frame, x, y) else {
            return 0;
        };
        let packed = self.bytes[index / 2];
        if index & 1 == 0 {
            packed & 0x0f
        } else {
            packed >> 4
        }
    }

    pub(super) const fn set(&mut self, frame: u8, x: u8, y: u8, color: u8) -> bool {
        let Some(index) = Self::index(frame, x, y) else {
            return false;
        };
        let color = if color <= COLOR_COUNT {
            color
        } else {
            COLOR_COUNT
        };
        let byte = &mut self.bytes[index / 2];
        let previous = *byte;
        if index & 1 == 0 {
            *byte = (*byte & 0xf0) | color;
        } else {
            *byte = (*byte & 0x0f) | (color << 4);
        }
        *byte != previous
    }

    pub(super) fn clear_frame(&mut self, frame: u8) {
        let start = usize::from(frame) * PIXELS_PER_FRAME / 2;
        self.bytes[start..start + PIXELS_PER_FRAME / 2].fill(0);
    }

    pub(super) fn frame(&self, frame: u8) -> PixelFrame {
        let start = usize::from(frame) * PIXELS_PER_FRAME / 2;
        let mut result = PixelFrame::EMPTY;
        result
            .0
            .copy_from_slice(&self.bytes[start..start + PIXELS_PER_FRAME / 2]);
        result
    }

    pub(super) fn replace_frame(&mut self, frame: u8, pixels: PixelFrame) {
        let start = usize::from(frame) * PIXELS_PER_FRAME / 2;
        self.bytes[start..start + PIXELS_PER_FRAME / 2].copy_from_slice(pixels.bytes());
    }

    pub(super) fn copy_frame(&mut self, destination: u8, source: u8) {
        const FRAME_BYTES: usize = PIXELS_PER_FRAME / 2;
        let source_start = usize::from(source) * PIXELS_PER_FRAME / 2;
        let destination_start = usize::from(destination) * PIXELS_PER_FRAME / 2;
        let mut copy = [0_u8; FRAME_BYTES];
        copy.copy_from_slice(&self.bytes[source_start..source_start + FRAME_BYTES]);
        self.bytes[destination_start..destination_start + FRAME_BYTES].copy_from_slice(&copy);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Snapshot {
    pub(super) frames: PixelFrames,
    pub(super) frame: u8,
    pub(super) template_id: u8,
}

impl Snapshot {
    pub(super) const EMPTY: Self = Self {
        frames: PixelFrames::EMPTY,
        frame: 0,
        template_id: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PixelTool {
    Brush,
    Erase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PixelModal {
    None,
    Templates,
    Clear,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PaintTransaction {
    pub(super) snapshot: Snapshot,
    pub(super) last_x: u8,
    pub(super) last_y: u8,
}
