//! Dynamic module streaming, commit, abort, preview switching, and load status messages.

use super::io::{WireMessage, WireReader, WireWriter};

/// The device issues a nonzero session on each accepted Hello. The host
/// numbers new uploads monotonically from one within that session. Packet
/// sequences correlate replies, independently of a retry of the same upload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransferId {
    pub session: u32,
    pub number: u32,
}

impl TransferId {
    pub(super) fn encode(self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.session)?;
        w.u32(self.number)
    }

    pub(super) fn decode(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            session: r.u32()?,
            number: r.u32()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleBegin<'a> {
    pub transfer: TransferId,
    pub total_len: u32,
    pub crc32: u32,
    pub token: &'a str,
}

impl<'a> WireMessage<'a> for ModuleBegin<'a> {
    const ID: u8 = 0x03;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        if self.token.len() > 64 {
            return None;
        }
        w.u32(self.total_len)?;
        w.u32(self.crc32)?;
        w.str_u8(self.token, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            total_len: r.u32()?,
            crc32: r.u32()?,
            token: r.str_u8().filter(|s| s.len() <= 64)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleChunk<'a> {
    pub transfer: TransferId,
    pub offset: u32,
    pub data: &'a [u8],
}

impl<'a> WireMessage<'a> for ModuleChunk<'a> {
    const ID: u8 = 0x04;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        w.u32(self.offset)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            offset: r.u32()?,
            data: r.take(r.remaining().len())?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleCommit<'a> {
    pub transfer: TransferId,
    pub preview_idx: u16,
    pub dark: bool,
    pub theme: &'a str,
}

impl<'a> WireMessage<'a> for ModuleCommit<'a> {
    const ID: u8 = 0x05;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        if self.theme.len() > 64 {
            return None;
        }
        w.u16(self.preview_idx)?;
        w.bool(self.dark)?;
        w.str_u8(self.theme, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            preview_idx: r.u16()?,
            dark: r.bool()?,
            theme: r.str_u8().filter(|s| s.len() <= 64)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModuleAbort {
    pub transfer: TransferId,
}

impl WireMessage<'_> for ModuleAbort {
    const ID: u8 = 0x06;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectPreview {
    pub session: u32,
    pub index: u16,
}

impl WireMessage<'_> for SelectPreview {
    const ID: u8 = 0x07;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.session)?;
        w.u16(self.index)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            session: r.u32()?,
            index: r.u16()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleStatus<'a> {
    pub transfer: TransferId,
    pub ok: bool,
    pub load_ms: u16,
    pub free_heap: u32,
    pub preview_count: u16,
    pub msg: &'a str,
}

impl<'a> WireMessage<'a> for ModuleStatus<'a> {
    const ID: u8 = 0x84;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        w.bool(self.ok)?;
        w.u16(self.load_ms)?;
        w.u32(self.free_heap)?;
        w.u16(self.preview_count)?;
        w.str_u8(self.msg, 200)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            ok: r.bool()?,
            load_ms: r.u16()?,
            free_heap: r.u32()?,
            preview_count: r.u16()?,
            msg: r.str_u8()?,
        })
    }
}

/// Host -> Device request to pin the currently active `.mirx` module to
/// non-volatile standalone storage (`pin = true`) or clear the pinned module (`pin = false`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinModule {
    pub pin: bool,
}

impl WireMessage<'_> for PinModule {
    const ID: u8 = 0x15;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.bool(self.pin)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let pin = r.bool()?;
        r.remaining().is_empty().then_some(Self { pin })
    }
}
