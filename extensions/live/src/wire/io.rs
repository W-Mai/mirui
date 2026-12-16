//! Zero-allocation binary reader/writer and the [`WireMessage`] codec trait.
//!
//! Every frame carries a 3-byte header `[msg_id: u8, seq_lo: u8, seq_hi: u8]` followed
//! by the message body. Each message type implements [`WireMessage`] directly so neither
//! host nor device needs a monolithic God-enum or giant dispatch match.

use super::geometry::XrayRect;
use super::types::WireVal;

/// Decoded 3-byte frame header plus borrowed payload slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader<'a> {
    pub msg_id: u8,
    pub seq: u16,
    pub body: &'a [u8],
}

/// Self-describing zero-allocation wire message codec.
pub trait WireMessage<'a>: Sized {
    /// Unique wire message ID (`0x01..=0x7F` host->device, `0x81..=0xFF` device->host).
    const ID: u8;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()>;
    fn decode_body(r: &mut WireReader<'a>) -> Option<Self>;
}

/// Encode any [`WireMessage`] with its 3-byte header `[ID, seq_lo, seq_hi]` into `out`.
pub fn encode_message<'a, M: WireMessage<'a>>(seq: u16, msg: &M, out: &mut [u8]) -> Option<usize> {
    let mut w = WireWriter::new(out);
    w.u8(M::ID)?;
    w.u16(seq)?;
    msg.encode_body(&mut w)?;
    Some(w.finish())
}

/// Parse the 3-byte frame header without decoding the body.
pub fn decode_header(frame: &[u8]) -> Option<FrameHeader<'_>> {
    if frame.len() < 3 {
        return None;
    }
    Some(FrameHeader {
        msg_id: frame[0],
        seq: u16::from_le_bytes([frame[1], frame[2]]),
        body: &frame[3..],
    })
}

/// Decode a frame into a specific [`WireMessage`] if its `msg_id` matches `M::ID`.
pub fn decode_message<'a, M: WireMessage<'a>>(frame: &'a [u8]) -> Option<(u16, M)> {
    let hdr = decode_header(frame)?;
    if hdr.msg_id != M::ID {
        return None;
    }
    let mut r = WireReader::new(hdr.body);
    Some((hdr.seq, M::decode_body(&mut r)?))
}

/// Bounds-checked little-endian binary writer over a caller-provided slice.
pub struct WireWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> WireWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn u8(&mut self, v: u8) -> Option<()> {
        *self.buf.get_mut(self.pos)? = v;
        self.pos += 1;
        Some(())
    }

    pub fn bool(&mut self, v: bool) -> Option<()> {
        self.u8(u8::from(v))
    }

    pub fn u16(&mut self, v: u16) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    pub fn i16(&mut self, v: i16) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    pub fn u32(&mut self, v: u32) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    pub fn i32(&mut self, v: i32) -> Option<()> {
        self.bytes(&v.to_le_bytes())
    }

    pub fn bytes(&mut self, data: &[u8]) -> Option<()> {
        let end = self.pos.checked_add(data.len())?;
        self.buf.get_mut(self.pos..end)?.copy_from_slice(data);
        self.pos = end;
        Some(())
    }

    pub fn str_u8(&mut self, s: &str, max_len: usize) -> Option<()> {
        let mut len = s.len().min(max_len).min(255);
        while len > 0 && !s.is_char_boundary(len) {
            len -= 1;
        }
        self.u8(len as u8)?;
        self.bytes(&s.as_bytes()[..len])
    }

    pub fn rect(&mut self, r: XrayRect) -> Option<()> {
        self.i16(r.x)?;
        self.i16(r.y)?;
        self.u16(r.w)?;
        self.u16(r.h)
    }

    pub fn wire_val(&mut self, v: WireVal<'_>) -> Option<()> {
        match v {
            WireVal::Bool(b) => {
                self.u8(1)?;
                self.bool(b)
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

    pub fn finish(self) -> usize {
        self.pos
    }
}

/// Bounds-checked zero-copy little-endian binary reader.
pub struct WireReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    pub fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn u16(&mut self) -> Option<u16> {
        let s = self.take(2)?;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }

    pub fn i16(&mut self) -> Option<i16> {
        let s = self.take(2)?;
        Some(i16::from_le_bytes([s[0], s[1]]))
    }

    pub fn u32(&mut self) -> Option<u32> {
        let s = self.take(4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn i32(&mut self) -> Option<i32> {
        let s = self.take(4)?;
        Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    pub fn str_u8(&mut self) -> Option<&'a str> {
        let len = usize::from(self.u8()?);
        core::str::from_utf8(self.take(len)?).ok()
    }

    pub fn rect(&mut self) -> Option<XrayRect> {
        Some(XrayRect {
            x: self.i16()?,
            y: self.i16()?,
            w: self.u16()?,
            h: self.u16()?,
        })
    }

    pub fn wire_val(&mut self) -> Option<WireVal<'a>> {
        match self.u8()? {
            1 => Some(WireVal::Bool(self.bool()?)),
            2 => Some(WireVal::I32(self.i32()?)),
            3 => Some(WireVal::FixedBits(self.i32()?)),
            4 => Some(WireVal::Str(self.str_u8()?)),
            _ => None,
        }
    }
}
