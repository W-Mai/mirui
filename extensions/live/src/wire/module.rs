//! Dynamic module streaming, commit, abort, preview switching, and load status messages.

use super::io::{WireMessage, WireReader, WireWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleBegin<'a> {
    pub total_len: u32,
    pub crc32: u32,
    pub token: &'a str,
}

impl<'a> WireMessage<'a> for ModuleBegin<'a> {
    const ID: u8 = 0x03;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.total_len)?;
        w.u32(self.crc32)?;
        w.str_u8(self.token, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            total_len: r.u32()?,
            crc32: r.u32()?,
            token: r.str_u8()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleChunk<'a> {
    pub offset: u32,
    pub data: &'a [u8],
}

impl<'a> WireMessage<'a> for ModuleChunk<'a> {
    const ID: u8 = 0x04;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.offset)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            offset: r.u32()?,
            data: r.remaining(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleCommit<'a> {
    pub preview_idx: u8,
    pub dark: bool,
    pub theme: &'a str,
}

impl<'a> WireMessage<'a> for ModuleCommit<'a> {
    const ID: u8 = 0x05;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.preview_idx)?;
        w.bool(self.dark)?;
        w.str_u8(self.theme, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            preview_idx: r.u8()?,
            dark: r.bool()?,
            theme: r.str_u8()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModuleAbort;

impl WireMessage<'_> for ModuleAbort {
    const ID: u8 = 0x06;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(_r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectPreview {
    pub index: u8,
}

impl WireMessage<'_> for SelectPreview {
    const ID: u8 = 0x07;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.index)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self { index: r.u8()? })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleStatus<'a> {
    pub ok: bool,
    pub load_ms: u16,
    pub free_heap: u32,
    pub preview_count: u8,
    pub msg: &'a str,
}

impl<'a> WireMessage<'a> for ModuleStatus<'a> {
    const ID: u8 = 0x84;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.bool(self.ok)?;
        w.u16(self.load_ms)?;
        w.u32(self.free_heap)?;
        w.u8(self.preview_count)?;
        w.str_u8(self.msg, 200)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            ok: r.bool()?,
            load_ms: r.u16()?,
            free_heap: r.u32()?,
            preview_count: r.u8()?,
            msg: r.str_u8()?,
        })
    }
}
