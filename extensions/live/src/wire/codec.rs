//! Zero-allocation binary encoders & decoders for [`HostMsg`] and [`DeviceMsg`].
//!
//! Frame envelope: `[msg_type: u8, seq_lo: u8, seq_hi: u8, payload...]`.

use super::types::{
    Caps, DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, DeviceMsg, HostMsg, LayoutNodeSlice,
    MAX_XRAY_BOXES, PointerEventKind, StatusCode, WireVal, XRAY_BOX_BYTES, XrayBoxSlice, XrayBoxes,
    XrayFrame, XrayRect, msg_id,
};

struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> Writer<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn u8(&mut self, v: u8) -> Option<()> {
        if self.pos >= self.buf.len() {
            return None;
        }
        self.buf[self.pos] = v;
        self.pos += 1;
        Some(())
    }

    fn u16(&mut self, v: u16) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    fn i16(&mut self, v: i16) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    fn u32(&mut self, v: u32) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    fn i32(&mut self, v: i32) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    fn bytes(&mut self, data: &[u8]) -> Option<()> {
        let end = self.pos.checked_add(data.len())?;
        if end > self.buf.len() {
            return None;
        }
        self.buf[self.pos..end].copy_from_slice(data);
        self.pos = end;
        Some(())
    }

    fn str_u8(&mut self, s: &str, max_len: usize) -> Option<()> {
        let raw = s.as_bytes();
        let len = raw.len().min(max_len).min(255);
        // Never slice mid-UTF-8 codepoint.
        let mut safe_len = len;
        while safe_len > 0 && !s.is_char_boundary(safe_len) {
            safe_len -= 1;
        }
        self.u8(safe_len as u8)?;
        self.bytes(&raw[..safe_len])
    }

    fn rect(&mut self, r: XrayRect) -> Option<()> {
        self.i16(r.x)?;
        self.i16(r.y)?;
        self.u16(r.w)?;
        self.u16(r.h)
    }

    fn wire_val(&mut self, v: WireVal<'_>) -> Option<()> {
        match v {
            WireVal::Bool(b) => {
                self.u8(1)?;
                self.u8(u8::from(b))
            }
            WireVal::I32(n) => {
                self.u8(2)?;
                self.i32(n)
            }
            WireVal::FixedBits(bits) => {
                self.u8(3)?;
                self.i32(bits)
            }
            WireVal::Str(s) => {
                self.u8(4)?;
                self.str_u8(s, 128)
            }
        }
    }

    fn finish(self) -> usize {
        self.pos
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        let s = self.take(2)?;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }

    fn i16(&mut self) -> Option<i16> {
        let s = self.take(2)?;
        Some(i16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let s = self.take(4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn i32(&mut self) -> Option<i32> {
        let s = self.take(4)?;
        Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn str_u8(&mut self) -> Option<&'a str> {
        let len = usize::from(self.u8()?);
        let raw = self.take(len)?;
        core::str::from_utf8(raw).ok()
    }

    fn rect(&mut self) -> Option<XrayRect> {
        Some(XrayRect {
            x: self.i16()?,
            y: self.i16()?,
            w: self.u16()?,
            h: self.u16()?,
        })
    }

    fn wire_val(&mut self) -> Option<WireVal<'a>> {
        match self.u8()? {
            1 => Some(WireVal::Bool(self.u8()? != 0)),
            2 => Some(WireVal::I32(self.i32()?)),
            3 => Some(WireVal::FixedBits(self.i32()?)),
            4 => Some(WireVal::Str(self.str_u8()?)),
            _ => None,
        }
    }
}

/// Encode a [`HostMsg`] with sequence number `seq` into `out`.
pub fn encode_host_msg(seq: u16, msg: &HostMsg<'_>, out: &mut [u8]) -> Option<usize> {
    let mut w = Writer::new(out);
    w.u8(msg.msg_type())?;
    w.u16(seq)?;
    match msg {
        HostMsg::Hello {
            proto_version,
            max_frame,
            window_size,
        } => {
            w.u8(*proto_version)?;
            w.u16(*max_frame)?;
            w.u8(*window_size)?;
        }
        HostMsg::Ping { timestamp_ms } => {
            w.u32(*timestamp_ms)?;
        }
        HostMsg::ModuleBegin {
            total_len,
            crc32,
            token,
        } => {
            w.u32(*total_len)?;
            w.u32(*crc32)?;
            w.str_u8(token, 64)?;
        }
        HostMsg::ModuleChunk { offset, data } => {
            w.u32(*offset)?;
            w.bytes(data)?;
        }
        HostMsg::ModuleCommit {
            preview_idx,
            dark,
            theme,
        } => {
            w.u8(*preview_idx)?;
            w.u8(u8::from(*dark))?;
            w.str_u8(theme, 64)?;
        }
        HostMsg::ModuleAbort
        | HostMsg::ResetColorTokens
        | HostMsg::QueryLayout
        | HostMsg::QueryModels => {}
        HostMsg::SelectPreview { index } => {
            w.u8(*index)?;
        }
        HostMsg::SetTheme { dark, theme } => {
            w.u8(u8::from(*dark))?;
            w.str_u8(theme, 64)?;
        }
        HostMsg::SetColorToken { name, rgba } => {
            w.bytes(rgba)?;
            w.str_u8(name, 64)?;
        }
        HostMsg::SetLocale { tag } => {
            w.str_u8(tag, 32)?;
        }
        HostMsg::SetXray(frame) => {
            let count = frame.boxes.len().min(MAX_XRAY_BOXES);
            w.u8(frame.flags)?;
            w.rect(frame.selected)?;
            w.rect(frame.hovered)?;
            w.bytes(&frame.pad)?;
            w.u8(count as u8)?;
            for i in 0..count {
                let b = frame.boxes.get(i)?;
                w.rect(b.rect)?;
                w.u8(b.kind)?;
            }
        }
        HostMsg::Pointer { kind, x, y } => {
            w.u8(*kind as u8)?;
            w.i16(*x)?;
            w.i16(*y)?;
        }
        HostMsg::SetModelField {
            slot,
            field_idx,
            value,
        } => {
            w.u32(*slot)?;
            w.u16(*field_idx)?;
            w.wire_val(*value)?;
        }
        HostMsg::SetPlayback {
            paused,
            time_scale_x100,
        } => {
            w.u8(u8::from(*paused))?;
            w.u16(*time_scale_x100)?;
        }
    }
    Some(w.finish())
}

/// Decode a Host -> Device frame into `(seq, HostMsg)`.
pub fn decode_host_msg(frame: &[u8]) -> Option<(u16, HostMsg<'_>)> {
    let mut r = Reader::new(frame);
    let msg_type = r.u8()?;
    let seq = r.u16()?;
    let msg = match msg_type {
        msg_id::HELLO => HostMsg::Hello {
            proto_version: r.u8()?,
            max_frame: r.u16()?,
            window_size: r.u8()?,
        },
        msg_id::PING => HostMsg::Ping {
            timestamp_ms: r.u32()?,
        },
        msg_id::MODULE_BEGIN => HostMsg::ModuleBegin {
            total_len: r.u32()?,
            crc32: r.u32()?,
            token: r.str_u8()?,
        },
        msg_id::MODULE_CHUNK => HostMsg::ModuleChunk {
            offset: r.u32()?,
            data: r.remaining(),
        },
        msg_id::MODULE_COMMIT => HostMsg::ModuleCommit {
            preview_idx: r.u8()?,
            dark: r.u8()? != 0,
            theme: r.str_u8()?,
        },
        msg_id::MODULE_ABORT => HostMsg::ModuleAbort,
        msg_id::SELECT_PREVIEW => HostMsg::SelectPreview { index: r.u8()? },
        msg_id::SET_THEME => HostMsg::SetTheme {
            dark: r.u8()? != 0,
            theme: r.str_u8()?,
        },
        msg_id::SET_COLOR_TOKEN => {
            let rgba_slice = r.take(4)?;
            let rgba = [rgba_slice[0], rgba_slice[1], rgba_slice[2], rgba_slice[3]];
            let name = r.str_u8()?;
            if name.is_empty() {
                return None;
            }
            HostMsg::SetColorToken { name, rgba }
        }
        msg_id::RESET_COLOR_TOKENS => HostMsg::ResetColorTokens,
        msg_id::SET_LOCALE => HostMsg::SetLocale { tag: r.str_u8()? },
        msg_id::SET_XRAY => {
            let flags = r.u8()?;
            let selected = r.rect()?;
            let hovered = r.rect()?;
            let pad_slice = r.take(4)?;
            let mut pad = [0u8; 4];
            pad.copy_from_slice(pad_slice);
            let count = usize::from(r.u8()?).min(MAX_XRAY_BOXES);
            let raw = r.take(count.checked_mul(XRAY_BOX_BYTES)?)?;
            let boxes = XrayBoxSlice::from_raw(raw, count)?;
            HostMsg::SetXray(XrayFrame {
                flags,
                selected,
                hovered,
                pad,
                boxes: XrayBoxes::Packed(boxes),
            })
        }
        msg_id::POINTER => HostMsg::Pointer {
            kind: PointerEventKind::from_u8(r.u8()?)?,
            x: r.i16()?,
            y: r.i16()?,
        },
        msg_id::SET_MODEL_FIELD => HostMsg::SetModelField {
            slot: r.u32()?,
            field_idx: r.u16()?,
            value: r.wire_val()?,
        },
        msg_id::SET_PLAYBACK => HostMsg::SetPlayback {
            paused: r.u8()? != 0,
            time_scale_x100: r.u16()?,
        },
        msg_id::QUERY_LAYOUT => HostMsg::QueryLayout,
        msg_id::QUERY_MODELS => HostMsg::QueryModels,
        _ => return None,
    };
    Some((seq, msg))
}

/// Encode a [`DeviceMsg`] (except `LayoutSnapshot`, see [`encode_layout_snapshot`]) with `seq` into `out`.
pub fn encode_device_msg(seq: u16, msg: &DeviceMsg<'_>, out: &mut [u8]) -> Option<usize> {
    let mut w = Writer::new(out);
    w.u8(msg.msg_type())?;
    w.u16(seq)?;
    match msg {
        DeviceMsg::Welcome {
            proto_version,
            viewport_w,
            viewport_h,
            max_frame,
            max_chunk,
            max_module_bytes,
            window_size,
            caps,
            free_heap,
            device_name,
        } => {
            w.u8(*proto_version)?;
            w.u16(*viewport_w)?;
            w.u16(*viewport_h)?;
            w.u16(*max_frame)?;
            w.u16(*max_chunk)?;
            w.u32(*max_module_bytes)?;
            w.u8(*window_size)?;
            w.u32(caps.0)?;
            w.u32(*free_heap)?;
            w.str_u8(device_name, 48)?;
        }
        DeviceMsg::Pong {
            timestamp_ms,
            viewport_w,
            viewport_h,
            free_heap,
            fps_x10,
            reloads,
            xray_on,
        } => {
            w.u32(*timestamp_ms)?;
            w.u16(*viewport_w)?;
            w.u16(*viewport_h)?;
            w.u32(*free_heap)?;
            w.u16(*fps_x10)?;
            w.u16(*reloads)?;
            w.u8(u8::from(*xray_on))?;
        }
        DeviceMsg::Ack {
            req_seq,
            req_type,
            status,
            arg,
        } => {
            w.u16(*req_seq)?;
            w.u8(*req_type)?;
            w.u8(*status as u8)?;
            w.u32(*arg)?;
        }
        DeviceMsg::ModuleStatus {
            ok,
            load_ms,
            free_heap,
            preview_count,
            msg,
        } => {
            w.u8(u8::from(*ok))?;
            w.u16(*load_ms)?;
            w.u32(*free_heap)?;
            w.u8(*preview_count)?;
            w.str_u8(msg, 200)?;
        }
        DeviceMsg::Telemetry {
            free_heap,
            fps_x10,
            reloads,
            last_frame_us,
            mirx_bytes,
            xray_on,
        } => {
            w.u32(*free_heap)?;
            w.u16(*fps_x10)?;
            w.u16(*reloads)?;
            w.u32(*last_frame_us)?;
            w.u32(*mirx_bytes)?;
            w.u8(u8::from(*xray_on))?;
        }
        DeviceMsg::Log { level, msg } => {
            w.u8(*level)?;
            w.str_u8(msg, 180)?;
        }
        DeviceMsg::LayoutSnapshot {
            viewport_w,
            viewport_h,
            total_nodes,
            chunk_offset,
            nodes,
        } => {
            w.u16(*viewport_w)?;
            w.u16(*viewport_h)?;
            w.u16(*total_nodes)?;
            w.u16(*chunk_offset)?;
            w.u8(nodes.len() as u8)?;
            for node in nodes.iter() {
                write_layout_node(&mut w, node)?;
            }
        }
        DeviceMsg::ModelDelta {
            slot,
            field_idx,
            value,
        } => {
            w.u32(*slot)?;
            w.u16(*field_idx)?;
            w.wire_val(*value)?;
        }
        DeviceMsg::DevicePointer { kind, x, y } => {
            w.u8(*kind as u8)?;
            w.i16(*x)?;
            w.i16(*y)?;
        }
    }
    Some(w.finish())
}

fn write_layout_node(w: &mut Writer<'_>, node: DeviceLayoutNode) -> Option<()> {
    w.u32(node.entity_id)?;
    w.u32(node.parent_id)?;
    w.rect(node.rect)?;
    w.bytes(&node.pad)?;
    w.u8(node.kind)
}

/// Encode a paginated `DeviceMsg::LayoutSnapshot` frame directly from a slice of [`DeviceLayoutNode`]s.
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
    let mut w = Writer::new(out);
    w.u8(msg_id::LAYOUT_SNAPSHOT)?;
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

/// Decode a Device -> Host frame into `(seq, DeviceMsg)`.
pub fn decode_device_msg(frame: &[u8]) -> Option<(u16, DeviceMsg<'_>)> {
    let mut r = Reader::new(frame);
    let msg_type = r.u8()?;
    let seq = r.u16()?;
    let msg = match msg_type {
        msg_id::WELCOME => DeviceMsg::Welcome {
            proto_version: r.u8()?,
            viewport_w: r.u16()?,
            viewport_h: r.u16()?,
            max_frame: r.u16()?,
            max_chunk: r.u16()?,
            max_module_bytes: r.u32()?,
            window_size: r.u8()?,
            caps: Caps(r.u32()?),
            free_heap: r.u32()?,
            device_name: r.str_u8()?,
        },
        msg_id::PONG => DeviceMsg::Pong {
            timestamp_ms: r.u32()?,
            viewport_w: r.u16()?,
            viewport_h: r.u16()?,
            free_heap: r.u32()?,
            fps_x10: r.u16()?,
            reloads: r.u16()?,
            xray_on: r.u8()? != 0,
        },
        msg_id::ACK => DeviceMsg::Ack {
            req_seq: r.u16()?,
            req_type: r.u8()?,
            status: StatusCode::from_u8(r.u8()?),
            arg: r.u32()?,
        },
        msg_id::MODULE_STATUS => DeviceMsg::ModuleStatus {
            ok: r.u8()? != 0,
            load_ms: r.u16()?,
            free_heap: r.u32()?,
            preview_count: r.u8()?,
            msg: r.str_u8()?,
        },
        msg_id::TELEMETRY => DeviceMsg::Telemetry {
            free_heap: r.u32()?,
            fps_x10: r.u16()?,
            reloads: r.u16()?,
            last_frame_us: r.u32()?,
            mirx_bytes: r.u32()?,
            xray_on: r.u8()? != 0,
        },
        msg_id::LOG => DeviceMsg::Log {
            level: r.u8()?,
            msg: r.str_u8()?,
        },
        msg_id::LAYOUT_SNAPSHOT => {
            let viewport_w = r.u16()?;
            let viewport_h = r.u16()?;
            let total_nodes = r.u16()?;
            let chunk_offset = r.u16()?;
            let count = usize::from(r.u8()?);
            let raw = r.take(count.checked_mul(DEVICE_LAYOUT_NODE_BYTES)?)?;
            let nodes = LayoutNodeSlice::from_raw(raw, count)?;
            DeviceMsg::LayoutSnapshot {
                viewport_w,
                viewport_h,
                total_nodes,
                chunk_offset,
                nodes,
            }
        }
        msg_id::MODEL_DELTA => DeviceMsg::ModelDelta {
            slot: r.u32()?,
            field_idx: r.u16()?,
            value: r.wire_val()?,
        },
        msg_id::DEVICE_POINTER => DeviceMsg::DevicePointer {
            kind: PointerEventKind::from_u8(r.u8()?)?,
            x: r.i16()?,
            y: r.i16()?,
        },
        _ => return None,
    };
    Some((seq, msg))
}
