//! Dynamic module streaming, commit, abort, preview switching, and load status messages.

use super::delta::{ACTIVE_CHUNK_DIGEST_BYTES, ActiveChunkDigest, MAX_ACTIVE_CHUNKS_PER_PAGE};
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

/// Host -> Device request to start a Copy-Literal differential `.mirx` upload
/// anchored on the device's currently resident `.mirx` bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleDeltaBegin<'a> {
    pub transfer: TransferId,
    /// Byte length of the currently resident base `.mirx` bundle.
    pub base_len: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the base `.mirx` bundle.
    pub base_crc32: u32,
    /// Byte length of the reconstructed target `.mirx` bundle.
    pub target_len: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the reconstructed target `.mirx` bundle.
    pub target_crc32: u32,
    /// Byte length of the Copy-Literal delta patch stream.
    pub patch_len: u32,
    /// Standard IEEE CRC-32 (`0xEDB8_8320`) of the raw delta patch stream bytes.
    pub patch_crc32: u32,
    pub token: &'a str,
}

impl<'a> WireMessage<'a> for ModuleDeltaBegin<'a> {
    const ID: u8 = 0x16;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        if self.token.len() > 64 {
            return None;
        }
        w.u32(self.base_len)?;
        w.u32(self.base_crc32)?;
        w.u32(self.target_len)?;
        w.u32(self.target_crc32)?;
        w.u32(self.patch_len)?;
        w.u32(self.patch_crc32)?;
        w.str_u8(self.token, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            base_len: r.u32()?,
            base_crc32: r.u32()?,
            target_len: r.u32()?,
            target_crc32: r.u32()?,
            patch_len: r.u32()?,
            patch_crc32: r.u32()?,
            token: r.str_u8().filter(|s| s.len() <= 64)?,
        })
    }
}

/// Host -> Device paginated query for chunk digests of the device's resident `.mirx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryActiveChunks {
    pub start_index: u16,
}

impl WireMessage<'_> for QueryActiveChunks {
    const ID: u8 = 0x17;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u16(self.start_index)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let start_index = r.u16()?;
        r.remaining().is_empty().then_some(Self { start_index })
    }
}

/// Zero-copy borrowed view of packed [`ActiveChunkDigest`] entries in an [`ActiveChunksPage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveChunkDigestSlice<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> ActiveChunkDigestSlice<'a> {
    pub const fn empty() -> Self {
        Self { raw: &[], count: 0 }
    }

    pub const fn from_raw(raw: &'a [u8], count: usize) -> Option<Self> {
        if count <= MAX_ACTIVE_CHUNKS_PER_PAGE && raw.len() == count * ACTIVE_CHUNK_DIGEST_BYTES {
            Some(Self { raw, count })
        } else {
            None
        }
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize) -> Option<ActiveChunkDigest> {
        if index >= self.count {
            return None;
        }
        let off = index * ACTIVE_CHUNK_DIGEST_BYTES;
        let bytes: [u8; ACTIVE_CHUNK_DIGEST_BYTES] = self
            .raw
            .get(off..off + ACTIVE_CHUNK_DIGEST_BYTES)?
            .try_into()
            .ok()?;
        Some(ActiveChunkDigest::from_le_bytes(bytes))
    }

    pub fn iter(&self) -> impl Iterator<Item = ActiveChunkDigest> + '_ {
        (0..self.count).filter_map(|i| self.get(i))
    }
}

/// Device -> Host paginated chunk digest response for [`QueryActiveChunks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveChunksPage<'a> {
    pub base_len: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the base `.mirx` bundle.
    pub base_crc32: u32,
    pub total_chunks: u16,
    pub start_index: u16,
    pub chunks: ActiveChunkDigestSlice<'a>,
}

impl ActiveChunksPage<'_> {
    /// Wire frame header (3 B) + fixed body fields (`base_len`, `base_crc32`, `total_chunks`, `start_index`, `count`).
    pub const HEADER: usize = 3 + 4 + 4 + 2 + 2 + 1;
}

impl<'a> WireMessage<'a> for ActiveChunksPage<'a> {
    const ID: u8 = 0x8E;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.chunks.len() > MAX_ACTIVE_CHUNKS_PER_PAGE {
            return None;
        }
        w.u32(self.base_len)?;
        w.u32(self.base_crc32)?;
        w.u16(self.total_chunks)?;
        w.u16(self.start_index)?;
        w.u8(self.chunks.len() as u8)?;
        w.bytes(self.chunks.raw)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let base_len = r.u32()?;
        let base_crc32 = r.u32()?;
        let total_chunks = r.u16()?;
        let start_index = r.u16()?;
        let count = usize::from(r.u8()?);
        if count > MAX_ACTIVE_CHUNKS_PER_PAGE {
            return None;
        }
        let raw = r.take(count * ACTIVE_CHUNK_DIGEST_BYTES)?;
        if !r.remaining().is_empty() {
            return None;
        }
        let chunks = ActiveChunkDigestSlice::from_raw(raw, count)?;
        Some(Self {
            base_len,
            base_crc32,
            total_chunks,
            start_index,
            chunks,
        })
    }
}

/// Encode an [`ActiveChunksPage`] directly into `out` without allocating heap memory.
pub fn encode_active_chunks_page(
    seq: u16,
    base_len: u32,
    base_crc32: u32,
    total_chunks: u16,
    start_index: u16,
    digests: &[ActiveChunkDigest],
    out: &mut [u8],
) -> Option<usize> {
    if digests.len() > MAX_ACTIVE_CHUNKS_PER_PAGE {
        return None;
    }
    let mut w = WireWriter::new(out);
    w.u8(ActiveChunksPage::ID)?;
    w.u16(seq)?;
    w.u32(base_len)?;
    w.u32(base_crc32)?;
    w.u16(total_chunks)?;
    w.u16(start_index)?;
    w.u8(digests.len() as u8)?;
    for d in digests {
        w.bytes(&d.to_le_bytes())?;
    }
    Some(w.finish())
}
