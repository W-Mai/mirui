//! Bidirectional mirroring messages: X-Ray overlay, ECS layout snapshots, VM Model sync, and pointers.

use super::geometry::{
    DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, LayoutNodeSlice, MAX_XRAY_BOXES, XRAY_BOX_BYTES,
    XrayBoxSlice, XrayBoxes, XrayFrame,
};
use super::io::{WireMessage, WireReader, WireWriter};
use super::types::{PointerEventKind, WireVal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetXray<'a>(pub XrayFrame<'a>);

impl<'a> WireMessage<'a> for SetXray<'a> {
    const ID: u8 = 0x0C;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        let f = &self.0;
        let count = f.boxes.len().min(MAX_XRAY_BOXES);
        w.u8(f.flags)?;
        w.rect(f.selected)?;
        w.rect(f.hovered)?;
        w.bytes(&f.pad)?;
        w.u8(count as u8)?;
        for i in 0..count {
            let b = f.boxes.get(i)?;
            w.rect(b.rect)?;
            w.u8(b.kind)?;
        }
        Some(())
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let flags = r.u8()?;
        let selected = r.rect()?;
        let hovered = r.rect()?;
        let pad_slice = r.take(4)?;
        let mut pad = [0u8; 4];
        pad.copy_from_slice(pad_slice);
        let count = usize::from(r.u8()?).min(MAX_XRAY_BOXES);
        let raw = r.take(count.checked_mul(XRAY_BOX_BYTES)?)?;
        let boxes = XrayBoxSlice::from_raw(raw, count)?;
        Some(Self(XrayFrame {
            flags,
            selected,
            hovered,
            pad,
            boxes: XrayBoxes::Packed(boxes),
        }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pointer {
    pub kind: PointerEventKind,
    pub x: i16,
    pub y: i16,
}

impl WireMessage<'_> for Pointer {
    const ID: u8 = 0x0D;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.kind as u8)?;
        w.i16(self.x)?;
        w.i16(self.y)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            kind: PointerEventKind::from_u8(r.u8()?)?,
            x: r.i16()?,
            y: r.i16()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetModelField<'a> {
    pub slot: u32,
    pub field_idx: u16,
    pub value: WireVal<'a>,
}

impl<'a> WireMessage<'a> for SetModelField<'a> {
    const ID: u8 = 0x0E;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.slot)?;
        w.u16(self.field_idx)?;
        w.wire_val(self.value)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            slot: r.u32()?,
            field_idx: r.u16()?,
            value: r.wire_val()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryLayout;

impl WireMessage<'_> for QueryLayout {
    const ID: u8 = 0x10;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(_r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryModels;

impl WireMessage<'_> for QueryModels {
    const ID: u8 = 0x11;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(_r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutSnapshot<'a> {
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub total_nodes: u16,
    pub chunk_offset: u16,
    pub nodes: LayoutNodeSlice<'a>,
}

impl LayoutSnapshot<'_> {
    /// Message ID, sequence, viewport dimensions, total, offset and node count.
    pub const HEADER: usize = 1 + 2 + 2 * 4 + 1;
}

impl<'a> WireMessage<'a> for LayoutSnapshot<'a> {
    const ID: u8 = 0x87;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u16(self.viewport_w)?;
        w.u16(self.viewport_h)?;
        w.u16(self.total_nodes)?;
        w.u16(self.chunk_offset)?;
        w.u8(self.nodes.len() as u8)?;
        for node in self.nodes.iter() {
            write_layout_node(w, node)?;
        }
        Some(())
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let viewport_w = r.u16()?;
        let viewport_h = r.u16()?;
        let total_nodes = r.u16()?;
        let chunk_offset = r.u16()?;
        let count = usize::from(r.u8()?);
        if usize::from(chunk_offset) + count > usize::from(total_nodes)
            || (count == 0 && total_nodes != 0)
        {
            return None;
        }
        let raw = r.take(count.checked_mul(DEVICE_LAYOUT_NODE_BYTES)?)?;
        let nodes = LayoutNodeSlice::from_raw(raw, count)?;
        Some(Self {
            viewport_w,
            viewport_h,
            total_nodes,
            chunk_offset,
            nodes,
        })
    }
}

fn write_layout_node(w: &mut WireWriter<'_>, node: DeviceLayoutNode) -> Option<()> {
    w.u32(node.entity_id)?;
    w.u32(node.parent_id)?;
    w.rect(node.rect)?;
    w.bytes(&node.pad)?;
    w.u8(node.kind)
}

/// Encode a paginated [`LayoutSnapshot`] frame directly from a slice of [`DeviceLayoutNode`]s.
pub fn encode_layout_snapshot(
    seq: u16,
    viewport_w: u16,
    viewport_h: u16,
    total_nodes: u16,
    chunk_offset: u16,
    nodes: &[DeviceLayoutNode],
    out: &mut [u8],
) -> Option<usize> {
    if nodes.len() > 255 {
        return None;
    }
    let mut w = WireWriter::new(out);
    w.u8(LayoutSnapshot::ID)?;
    w.u16(seq)?;
    w.u16(viewport_w)?;
    w.u16(viewport_h)?;
    w.u16(total_nodes)?;
    w.u16(chunk_offset)?;
    w.u8(nodes.len() as u8)?;
    for &node in nodes {
        write_layout_node(&mut w, node)?;
    }
    Some(w.finish())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelDelta<'a> {
    pub slot: u32,
    pub field_idx: u16,
    pub value: WireVal<'a>,
}

impl<'a> WireMessage<'a> for ModelDelta<'a> {
    const ID: u8 = 0x88;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.slot)?;
        w.u16(self.field_idx)?;
        w.wire_val(self.value)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            slot: r.u32()?,
            field_idx: r.u16()?,
            value: r.wire_val()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevicePointer {
    pub kind: PointerEventKind,
    pub x: i16,
    pub y: i16,
}

impl WireMessage<'_> for DevicePointer {
    const ID: u8 = 0x89;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.kind as u8)?;
        w.i16(self.x)?;
        w.i16(self.y)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            kind: PointerEventKind::from_u8(r.u8()?)?,
            x: r.i16()?,
            y: r.i16()?,
        })
    }
}
