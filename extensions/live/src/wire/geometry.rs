//! X-Ray overlay geometry and zero-copy packed ECS layout node views.

pub const MAX_XRAY_BOXES: usize = 24;
pub const MAX_LAYOUT_NODES_PER_FRAME: usize = 12;
pub const DEVICE_LAYOUT_NODE_BYTES: usize = 21;
pub const XRAY_BOX_BYTES: usize = 9;

pub const XRAY_FLAG_ENABLED: u8 = 1 << 0;
pub const XRAY_FLAG_ALL_BOXES: u8 = 1 << 1;
pub const XRAY_FLAG_SHOW_PADDING: u8 = 1 << 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrayRect {
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
}

impl XrayRect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub const fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrayBox {
    pub rect: XrayRect,
    /// `0` = container, `1` = text, `2` = interactive, `3` = canvas/media, `4` = other.
    pub kind: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayState {
    pub flags: u8,
    pub selected: XrayRect,
    pub hovered: XrayRect,
    pub pad: [u8; 4],
    pub box_count: u8,
    pub boxes: [XrayBox; MAX_XRAY_BOXES],
}

impl Default for XrayState {
    fn default() -> Self {
        Self::empty()
    }
}

impl XrayState {
    pub const fn empty() -> Self {
        Self {
            flags: 0,
            selected: XrayRect::EMPTY,
            hovered: XrayRect::EMPTY,
            pad: [0; 4],
            box_count: 0,
            boxes: [XrayBox {
                rect: XrayRect::EMPTY,
                kind: 0,
            }; MAX_XRAY_BOXES],
        }
    }

    pub const fn enabled(&self) -> bool {
        (self.flags & XRAY_FLAG_ENABLED) != 0
    }

    pub const fn show_all(&self) -> bool {
        (self.flags & XRAY_FLAG_ALL_BOXES) != 0
    }

    pub const fn show_padding(&self) -> bool {
        (self.flags & XRAY_FLAG_SHOW_PADDING) != 0
    }

    pub fn active_boxes(&self) -> &[XrayBox] {
        &self.boxes[..usize::from(self.box_count).min(MAX_XRAY_BOXES)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayBoxSlice<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> XrayBoxSlice<'a> {
    pub const fn from_raw(raw: &'a [u8], count: usize) -> Option<Self> {
        if raw.len() < count * XRAY_BOX_BYTES {
            return None;
        }
        Some(Self {
            raw: raw.split_at(count * XRAY_BOX_BYTES).0,
            count,
        })
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, idx: usize) -> Option<XrayBox> {
        if idx >= self.count {
            return None;
        }
        let b = &self.raw[idx * XRAY_BOX_BYTES..(idx + 1) * XRAY_BOX_BYTES];
        Some(XrayBox {
            rect: XrayRect {
                x: i16::from_le_bytes([b[0], b[1]]),
                y: i16::from_le_bytes([b[2], b[3]]),
                w: u16::from_le_bytes([b[4], b[5]]),
                h: u16::from_le_bytes([b[6], b[7]]),
            },
            kind: b[8],
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum XrayBoxes<'a> {
    Slice(&'a [XrayBox]),
    Packed(XrayBoxSlice<'a>),
}

impl PartialEq for XrayBoxes<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && (0..self.len()).all(|i| self.get(i) == other.get(i))
    }
}

impl Eq for XrayBoxes<'_> {}

impl XrayBoxes<'_> {
    pub const fn len(&self) -> usize {
        match self {
            Self::Slice(s) => s.len(),
            Self::Packed(p) => p.len(),
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, idx: usize) -> Option<XrayBox> {
        match self {
            Self::Slice(s) => s.get(idx).copied(),
            Self::Packed(p) => p.get(idx),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayFrame<'a> {
    pub flags: u8,
    pub selected: XrayRect,
    pub hovered: XrayRect,
    pub pad: [u8; 4],
    pub boxes: XrayBoxes<'a>,
}

impl<'a> XrayFrame<'a> {
    pub fn from_state(state: &'a XrayState) -> Self {
        Self {
            flags: state.flags,
            selected: state.selected,
            hovered: state.hovered,
            pad: state.pad,
            boxes: XrayBoxes::Slice(state.active_boxes()),
        }
    }

    pub fn to_state(&self) -> XrayState {
        let mut state = XrayState::empty();
        state.flags = self.flags;
        state.selected = self.selected;
        state.hovered = self.hovered;
        state.pad = self.pad;
        let count = self.boxes.len().min(MAX_XRAY_BOXES);
        state.box_count = count as u8;
        for (i, slot) in state.boxes.iter_mut().enumerate().take(count) {
            if let Some(b) = self.boxes.get(i) {
                *slot = b;
            }
        }
        state
    }
}

/// Real ECS layout box reported from device to host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceLayoutNode {
    pub entity_id: u32,
    pub parent_id: u32,
    pub rect: XrayRect,
    pub pad: [u8; 4],
    pub kind: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutNodeSlice<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> LayoutNodeSlice<'a> {
    pub const fn from_raw(raw: &'a [u8], count: usize) -> Option<Self> {
        if raw.len() < count * DEVICE_LAYOUT_NODE_BYTES {
            return None;
        }
        Some(Self {
            raw: raw.split_at(count * DEVICE_LAYOUT_NODE_BYTES).0,
            count,
        })
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, idx: usize) -> Option<DeviceLayoutNode> {
        if idx >= self.count {
            return None;
        }
        let b = &self.raw[idx * DEVICE_LAYOUT_NODE_BYTES..(idx + 1) * DEVICE_LAYOUT_NODE_BYTES];
        Some(DeviceLayoutNode {
            entity_id: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            parent_id: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            rect: XrayRect {
                x: i16::from_le_bytes([b[8], b[9]]),
                y: i16::from_le_bytes([b[10], b[11]]),
                w: u16::from_le_bytes([b[12], b[13]]),
                h: u16::from_le_bytes([b[14], b[15]]),
            },
            pad: [b[16], b[17], b[18], b[19]],
            kind: b[20],
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = DeviceLayoutNode> + '_ {
        (0..self.count).filter_map(|i| self.get(i))
    }
}
