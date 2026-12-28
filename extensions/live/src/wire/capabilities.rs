//! Session-bound, read-only access to the installed native API manifest.

use super::{WireMessage, WireReader, WireWriter};

/// First byte of the reassembled native capability manifest.
pub const MANIFEST_VERSION: u8 = 2;
/// Entry flag indicating the device can stream the full `.mrapi` description
/// for this namespace via [`QueryApiDesc`] / [`ApiDescPage`].
pub const API_FLAG_HAS_DESC: u8 = 1 << 0;
/// Bound reception before allocating from the reported length.
pub const MAX_MANIFEST_BYTES: u32 = 1 << 20;
/// Maximum serialized `.mrapi` description streamed over [`QueryApiDesc`].
pub const MAX_API_DESC_BYTES: u32 = 128 * 1024;

/// Read one page. Echo the latest Hello sequence and use a fresh token per
/// manifest. Retry a lost page with the same token and byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryCaps {
    pub hello_seq: u16,
    pub token: u32,
    pub offset: u32,
}

impl WireMessage<'_> for QueryCaps {
    const ID: u8 = 0x12;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u16(self.hello_seq)?;
        w.u32(self.token)?;
        w.u32(self.offset)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let page = Self {
            hello_seq: r.u16()?,
            token: r.u32()?,
            offset: r.u32()?,
        };
        r.remaining().is_empty().then_some(page)
    }
}

/// One nonempty page. The length and CRC cover the entire serialized manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapsManifest<'a> {
    pub token: u32,
    pub offset: u32,
    pub total: u32,
    pub crc32: u32,
    pub data: &'a [u8],
}

impl CapsManifest<'_> {
    /// Includes the frame ID and sequence.
    pub const HEADER: usize = 3 + 4 * 4;

    fn valid(&self) -> bool {
        self.total <= MAX_MANIFEST_BYTES
            && !self.data.is_empty()
            && self.offset < self.total
            && self.data.len() <= (self.total - self.offset) as usize
    }

    pub(crate) fn write_header(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.valid().then_some(())?;
        w.u32(self.token)?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.u32(self.crc32)
    }
}

impl<'a> WireMessage<'a> for CapsManifest<'a> {
    const ID: u8 = 0x8a;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.write_header(w)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let page = Self {
            token: r.u32()?,
            offset: r.u32()?,
            total: r.u32()?,
            crc32: r.u32()?,
            data: r.take(r.remaining().len())?,
        };
        page.valid().then_some(page)
    }
}

/// Request one page of an exported extension's serialized `.mrapi` wire
/// description. Echo the latest Hello sequence and use a fresh token per fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryApiDesc<'a> {
    pub hello_seq: u16,
    pub token: u32,
    pub offset: u32,
    pub namespace: &'a str,
}

impl<'a> WireMessage<'a> for QueryApiDesc<'a> {
    const ID: u8 = 0x13;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.namespace.is_empty() || self.namespace.len() > 64 {
            return None;
        }
        w.u16(self.hello_seq)?;
        w.u32(self.token)?;
        w.u32(self.offset)?;
        w.str_u8(self.namespace, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let hello_seq = r.u16()?;
        let token = r.u32()?;
        let offset = r.u32()?;
        let namespace = r.str_u8()?;
        if namespace.is_empty() || namespace.len() > 64 || !r.remaining().is_empty() {
            return None;
        }
        Some(Self {
            hello_seq,
            token,
            offset,
            namespace,
        })
    }
}

/// One nonempty page of a streamed `.mrapi` wire description. Length and CRC
/// cover the complete serialized description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApiDescPage<'a> {
    pub token: u32,
    pub offset: u32,
    pub total: u32,
    pub crc32: u32,
    pub data: &'a [u8],
}

impl ApiDescPage<'_> {
    /// Includes the frame ID and sequence.
    pub const HEADER: usize = 3 + 4 * 4;

    fn valid(&self) -> bool {
        self.total <= MAX_API_DESC_BYTES
            && !self.data.is_empty()
            && self.offset < self.total
            && self.data.len() <= (self.total - self.offset) as usize
    }

    pub(crate) fn write_header(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.valid().then_some(())?;
        w.u32(self.token)?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.u32(self.crc32)
    }
}

impl<'a> WireMessage<'a> for ApiDescPage<'a> {
    const ID: u8 = 0x8c;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.write_header(w)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let page = Self {
            token: r.u32()?,
            offset: r.u32()?,
            total: r.u32()?,
            crc32: r.u32()?,
            data: r.take(r.remaining().len())?,
        };
        page.valid().then_some(page)
    }
}
