//! Zero-allocation `#![no_std]` diagnostic protocol messages (Tiers 1, 2, and 3).
//!
//! Host -> Device IDs: `0x18..=0x21`.
//! Device -> Host IDs: `0x8F..=0x94`.

use super::geometry::XrayRect;
use super::io::{WireMessage, WireReader, WireWriter};
use super::session::WireColorFormat;

/// Maximum cache rows carried inside one [`PerfSnapshot`] frame.
pub const MAX_PERF_CACHES: usize = 8;

/// Maximum UTF-8 bytes of a `NamedId` in [`NodeDetail`].
pub const MAX_NODE_NAME_BYTES: usize = 48;

/// Maximum UTF-8 bytes of a text snippet in [`NodeDetail`].
pub const MAX_NODE_TEXT_BYTES: usize = 96;

/// Deterministic slot-ID base for opt-in zero-VM AOT [`InspectModel`] instances.
pub const AOT_MODEL_SLOT_BASE: u32 = 0x4000_0000;

/// Bitflags on [`NodeDetail::flags`].
pub const NODE_FLAG_CLIP: u16 = 1 << 0;
pub const NODE_FLAG_IGNORE_SAFE_AREA: u16 = 1 << 1;
pub const NODE_FLAG_FOLLOW_CONTOUR: u16 = 1 << 2;
pub const NODE_FLAG_HOVERED: u16 = 1 << 3;
pub const NODE_FLAG_PRESSED: u16 = 1 << 4;
pub const NODE_FLAG_DISABLED: u16 = 1 << 5;
pub const NODE_FLAG_FOCUSED: u16 = 1 << 6;

// ---------------------------------------------------------------------------
// Tier 1: PerfSnapshot (`0x18` / `0x8F`)
// ---------------------------------------------------------------------------

/// Host -> Device request for a live performance & cache snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryPerf {
    /// When `true`, clears the rolling `FrameStats` window after reading.
    pub reset: bool,
}

impl WireMessage<'_> for QueryPerf {
    const ID: u8 = 0x18;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.bool(self.reset)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let reset = r.bool()?;
        r.remaining().is_empty().then_some(Self { reset })
    }
}

/// One cache snapshot entry inside [`PerfSnapshot`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PerfCacheEntry<'a> {
    pub name: &'a str,
    pub len: u32,
    pub max_size: u32,
    pub hits: u32,
    pub misses: u32,
}

/// Device -> Host performance, frame-phase timing, ECS, and cache snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerfSnapshot<'a> {
    /// Bitmask of valid phases in `phase_us` (`bit 0..5`: Input, Systems, Layout, Render, Flush, SeedPrev).
    pub phase_mask: u8,
    /// Last operation phase wall times in microseconds.
    pub phase_us: [u32; 6],
    /// Rolling `FrameStats` sample count.
    pub stats_count: u16,
    pub avg_us: u32,
    pub min_us: u32,
    pub max_us: u32,
    pub p99_us: u32,
    pub jitter_us: u32,
    /// ECS live entity count and measured layout node count.
    pub entity_count: u32,
    pub layout_nodes: u16,
    /// Free heap bytes (`0` if no heap probe is installed).
    pub free_heap: u32,
    /// Whether the last render attempt reported an error.
    pub has_render_error: bool,
    /// Number of populated entries in `caches[..cache_count]`.
    pub cache_count: u8,
    pub caches: [PerfCacheEntry<'a>; MAX_PERF_CACHES],
}

impl Default for PerfSnapshot<'_> {
    fn default() -> Self {
        Self {
            phase_mask: 0,
            phase_us: [0; 6],
            stats_count: 0,
            avg_us: 0,
            min_us: 0,
            max_us: 0,
            p99_us: 0,
            jitter_us: 0,
            entity_count: 0,
            layout_nodes: 0,
            free_heap: 0,
            has_render_error: false,
            cache_count: 0,
            caches: [PerfCacheEntry::default(); MAX_PERF_CACHES],
        }
    }
}

impl<'a> WireMessage<'a> for PerfSnapshot<'a> {
    const ID: u8 = 0x8F;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.phase_mask)?;
        for us in self.phase_us {
            w.u32(us)?;
        }
        w.u16(self.stats_count)?;
        w.u32(self.avg_us)?;
        w.u32(self.min_us)?;
        w.u32(self.max_us)?;
        w.u32(self.p99_us)?;
        w.u32(self.jitter_us)?;
        w.u32(self.entity_count)?;
        w.u16(self.layout_nodes)?;
        w.u32(self.free_heap)?;
        w.bool(self.has_render_error)?;
        let n = usize::from(self.cache_count).min(MAX_PERF_CACHES);
        w.u8(n as u8)?;
        for entry in &self.caches[..n] {
            w.str_u8(entry.name, 24)?;
            w.u32(entry.len)?;
            w.u32(entry.max_size)?;
            w.u32(entry.hits)?;
            w.u32(entry.misses)?;
        }
        Some(())
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let phase_mask = r.u8()?;
        let phase_us = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let stats_count = r.u16()?;
        let avg_us = r.u32()?;
        let min_us = r.u32()?;
        let max_us = r.u32()?;
        let p99_us = r.u32()?;
        let jitter_us = r.u32()?;
        let entity_count = r.u32()?;
        let layout_nodes = r.u16()?;
        let free_heap = r.u32()?;
        let has_render_error = r.bool()?;
        let cache_count = r.u8()?;
        if usize::from(cache_count) > MAX_PERF_CACHES {
            return None;
        }
        let mut caches = [PerfCacheEntry::default(); MAX_PERF_CACHES];
        for slot in caches.iter_mut().take(usize::from(cache_count)) {
            *slot = PerfCacheEntry {
                name: r.str_u8()?,
                len: r.u32()?,
                max_size: r.u32()?,
                hits: r.u32()?,
                misses: r.u32()?,
            };
        }
        if !r.remaining().is_empty() {
            return None;
        }
        Some(Self {
            phase_mask,
            phase_us,
            stats_count,
            avg_us,
            min_us,
            max_us,
            p99_us,
            jitter_us,
            entity_count,
            layout_nodes,
            free_heap,
            has_render_error,
            cache_count,
            caches,
        })
    }
}

// ---------------------------------------------------------------------------
// Tier 1: Perfetto Trace Capture (`0x19` / `0x1A` / `0x1B` / `0x90`)
// ---------------------------------------------------------------------------

/// Host -> Device command to start a bounded `core::perf::Capture`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceStart {
    pub budget_bytes: u32,
    pub cpu_time: bool,
}

impl WireMessage<'_> for TraceStart {
    const ID: u8 = 0x19;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.budget_bytes)?;
        w.bool(self.cpu_time)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let budget_bytes = r.u32()?;
        let cpu_time = r.bool()?;
        r.remaining().is_empty().then_some(Self {
            budget_bytes,
            cpu_time,
        })
    }
}

/// Host -> Device command to stop an active trace capture and freeze its NDJSON stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceStop;

impl WireMessage<'_> for TraceStop {
    const ID: u8 = 0x1A;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        r.remaining().is_empty().then_some(Self)
    }
}

/// Host -> Device request for one page of frozen Chrome-trace NDJSON bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryTracePage {
    pub offset: u32,
}

impl WireMessage<'_> for QueryTracePage {
    const ID: u8 = 0x1B;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.offset)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let offset = r.u32()?;
        r.remaining().is_empty().then_some(Self { offset })
    }
}

/// Device -> Host trace page chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TracePage<'a> {
    pub offset: u32,
    pub total: u32,
    pub eof: bool,
    pub data: &'a [u8],
}

impl TracePage<'_> {
    pub const HEADER: usize = 3 + 4 + 4 + 1 + 2;
}

impl<'a> WireMessage<'a> for TracePage<'a> {
    const ID: u8 = 0x90;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        let len = u16::try_from(self.data.len()).ok()?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.bool(self.eof)?;
        w.u16(len)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let offset = r.u32()?;
        let total = r.u32()?;
        let eof = r.bool()?;
        let len = usize::from(r.u16()?);
        let data = r.take(len)?;
        r.remaining().is_empty().then_some(Self {
            offset,
            total,
            eof,
            data,
        })
    }
}

// ---------------------------------------------------------------------------
// Tier 1: Boot / Pre-Connect Log Ring History (`0x1C`)
// ---------------------------------------------------------------------------

/// Host -> Device request to replay retained boot/runtime log records from `LogRelay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryLogHistory;

impl WireMessage<'_> for QueryLogHistory {
    const ID: u8 = 0x1C;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        r.remaining().is_empty().then_some(Self)
    }
}

// ---------------------------------------------------------------------------
// Tier 1: On-Demand Node Detail (`0x1D` / `0x91`)
// ---------------------------------------------------------------------------

/// Host -> Device request for rich details of one ECS entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryNode {
    pub entity_id: u32,
}

impl WireMessage<'_> for QueryNode {
    const ID: u8 = 0x1D;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.entity_id)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let entity_id = r.u32()?;
        r.remaining().is_empty().then_some(Self { entity_id })
    }
}

/// Device -> Host rich inspection record for one widget entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeDetail<'a> {
    pub entity_id: u32,
    pub parent_id: u32,
    pub kind: u8,
    pub named_id: &'a str,
    pub rect: XrayRect,
    pub pad: [u8; 4],
    pub border_radius: u16,
    pub bg_rgba: [u8; 4],
    pub opacity: u8,
    pub flags: u16,
    pub scroll_x: i16,
    pub scroll_y: i16,
    pub text_snippet: &'a str,
}

impl<'a> WireMessage<'a> for NodeDetail<'a> {
    const ID: u8 = 0x91;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.entity_id)?;
        w.u32(self.parent_id)?;
        w.u8(self.kind)?;
        w.str_u8(self.named_id, MAX_NODE_NAME_BYTES)?;
        w.rect(self.rect)?;
        w.bytes(&self.pad)?;
        w.u16(self.border_radius)?;
        w.bytes(&self.bg_rgba)?;
        w.u8(self.opacity)?;
        w.u16(self.flags)?;
        w.i16(self.scroll_x)?;
        w.i16(self.scroll_y)?;
        w.str_u8(self.text_snippet, MAX_NODE_TEXT_BYTES)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let entity_id = r.u32()?;
        let parent_id = r.u32()?;
        let kind = r.u8()?;
        let named_id = r.str_u8()?;
        let rect = r.rect()?;
        let pad_slice = r.take(4)?;
        let pad = [pad_slice[0], pad_slice[1], pad_slice[2], pad_slice[3]];
        let border_radius = r.u16()?;
        let bg_slice = r.take(4)?;
        let bg_rgba = [bg_slice[0], bg_slice[1], bg_slice[2], bg_slice[3]];
        let opacity = r.u8()?;
        let flags = r.u16()?;
        let scroll_x = r.i16()?;
        let scroll_y = r.i16()?;
        let text_snippet = r.str_u8()?;
        r.remaining().is_empty().then_some(Self {
            entity_id,
            parent_id,
            kind,
            named_id,
            rect,
            pad,
            border_radius,
            bg_rgba,
            opacity,
            flags,
            scroll_x,
            scroll_y,
            text_snippet,
        })
    }
}

// ---------------------------------------------------------------------------
// Tier 2: Framebuffer Screenshot Readback (`0x1E` / `0x92`)
// ---------------------------------------------------------------------------

/// Pixel payload compression used in [`FramebufferPage`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameEncoding {
    Raw = 0,
    #[default]
    Rle = 1,
}

impl FrameEncoding {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Raw),
            1 => Some(Self::Rle),
            _ => None,
        }
    }
}

/// Host -> Device request for one page of the live framebuffer capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFramebuffer {
    /// Non-zero capture token; changing `token` with `offset == 0` snapshots a fresh frame.
    pub token: u16,
    pub offset: u32,
    pub encoding: FrameEncoding,
}

impl WireMessage<'_> for QueryFramebuffer {
    const ID: u8 = 0x1E;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u16(self.token)?;
        w.u32(self.offset)?;
        w.u8(self.encoding as u8)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let token = r.u16()?;
        let offset = r.u32()?;
        let encoding = FrameEncoding::from_u8(r.u8()?)?;
        r.remaining().is_empty().then_some(Self {
            token,
            offset,
            encoding,
        })
    }
}

/// Device -> Host paged framebuffer screenshot payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramebufferPage<'a> {
    pub token: u16,
    pub width: u16,
    pub height: u16,
    pub color_format: WireColorFormat,
    pub encoding: FrameEncoding,
    pub offset: u32,
    pub total: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the complete encoded stream `[0..total]`.
    pub crc32c: u32,
    pub data: &'a [u8],
}

impl FramebufferPage<'_> {
    pub const HEADER: usize = 3 + 2 + 2 + 2 + 1 + 1 + 4 + 4 + 4 + 2;
}

impl<'a> WireMessage<'a> for FramebufferPage<'a> {
    const ID: u8 = 0x92;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        let len = u16::try_from(self.data.len()).ok()?;
        w.u16(self.token)?;
        w.u16(self.width)?;
        w.u16(self.height)?;
        w.u8(self.color_format as u8)?;
        w.u8(self.encoding as u8)?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.u32(self.crc32c)?;
        w.u16(len)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let token = r.u16()?;
        let width = r.u16()?;
        let height = r.u16()?;
        let color_format = WireColorFormat::from_u8(r.u8()?)?;
        let encoding = FrameEncoding::from_u8(r.u8()?)?;
        let offset = r.u32()?;
        let total = r.u32()?;
        let crc32c = r.u32()?;
        let len = usize::from(r.u16()?);
        let data = r.take(len)?;
        r.remaining().is_empty().then_some(Self {
            token,
            width,
            height,
            color_format,
            encoding,
            offset,
            total,
            crc32c,
            data,
        })
    }
}

/// Bytes per pixel for a [`WireColorFormat`].
pub const fn wire_format_bpp(fmt: WireColorFormat) -> usize {
    match fmt {
        WireColorFormat::Rgba8888 | WireColorFormat::Bgra8888 => 4,
        WireColorFormat::Rgb888 => 3,
        WireColorFormat::Rgb565 | WireColorFormat::Rgb565Swapped => 2,
    }
}

/// Internal packet-boundary variant of [`stream_rle_pixels`] reporting `(src_start_byte, src_end_byte)`
/// per RLE packet so sequential paged readers can resume in O(N) without extra memory.
pub(crate) fn stream_rle_pixels_with_pos(
    pixels: &[u8],
    bpp: usize,
    mut on_packet: impl FnMut(usize, usize, &[u8], &[u8]) -> bool,
) {
    if bpp == 0 || pixels.len() < bpp {
        return;
    }
    let pixel_count = pixels.len() / bpp;
    let mut i = 0usize;
    while i < pixel_count {
        let start_byte = i * bpp;
        let p0 = &pixels[start_byte..start_byte + bpp];
        let mut run = 1usize;
        while run < 128 && i + run < pixel_count {
            let pn = &pixels[(i + run) * bpp..(i + run + 1) * bpp];
            if pn == p0 {
                run += 1;
            } else {
                break;
            }
        }
        if run >= 2 {
            let hdr = [0x80 | ((run - 1) as u8)];
            let end_byte = (i + run) * bpp;
            if !on_packet(start_byte, end_byte, &hdr, p0) {
                return;
            }
            i += run;
        } else {
            let start = i;
            let mut lit = 1usize;
            while lit < 128 && start + lit < pixel_count {
                if start + lit + 1 < pixel_count {
                    let a = &pixels[(start + lit) * bpp..(start + lit + 1) * bpp];
                    let b = &pixels[(start + lit + 1) * bpp..(start + lit + 2) * bpp];
                    if a == b {
                        break;
                    }
                }
                lit += 1;
            }
            let hdr = [(lit - 1) as u8];
            let end_byte = (start + lit) * bpp;
            if !on_packet(start_byte, end_byte, &hdr, &pixels[start_byte..end_byte]) {
                return;
            }
            i += lit;
        }
    }
}

/// Stream pixel-width RLE encoding of tightly-packed `pixels` (`bpp` bytes per pixel)
/// into a consumer closure without allocating a full-frame buffer.
///
/// The consumer returns `true` to continue streaming or `false` to stop early (for
/// example once a paged transfer window is full).
///
/// Packet format (PackBits-style over whole pixels):
/// - `hdr & 0x80 != 0`: repeat the following single `bpp`-byte pixel `((hdr & 0x7F) + 1)` times (`1..=128`).
/// - `hdr & 0x80 == 0`: copy `((hdr & 0x7F) + 1)` literal `bpp`-byte pixels (`1..=128`).
pub fn stream_rle_pixels(pixels: &[u8], bpp: usize, mut emit: impl FnMut(&[u8]) -> bool) {
    stream_rle_pixels_with_pos(pixels, bpp, |_, _, hdr, body| emit(hdr) && emit(body));
}

/// Decode pixel-width RLE `encoded` into `out` (returns `Some(written_bytes)` or `None` on malformed/overflow).
pub fn decode_rle_pixels(encoded: &[u8], bpp: usize, out: &mut [u8]) -> Option<usize> {
    if bpp == 0 || bpp > 4 {
        return None;
    }
    let mut src = 0usize;
    let mut dst = 0usize;
    while src < encoded.len() {
        let hdr = encoded[src];
        src += 1;
        let count = usize::from(hdr & 0x7F) + 1;
        let bytes_needed = count.checked_mul(bpp)?;
        if dst.checked_add(bytes_needed)? > out.len() {
            return None;
        }
        if (hdr & 0x80) != 0 {
            let px = encoded.get(src..src + bpp)?;
            src += bpp;
            for _ in 0..count {
                out[dst..dst + bpp].copy_from_slice(px);
                dst += bpp;
            }
        } else {
            let lit = encoded.get(src..src + bytes_needed)?;
            src += bytes_needed;
            out[dst..dst + bytes_needed].copy_from_slice(lit);
            dst += bytes_needed;
        }
    }
    Some(dst)
}

// ---------------------------------------------------------------------------
// Tier 3: Zero-VM AOT Model Schema (`0x1F` / `0x93`)
// ---------------------------------------------------------------------------

/// Host -> Device request for one page of self-describing AOT model schemas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryModelSchema {
    pub offset: u32,
}

impl WireMessage<'_> for QueryModelSchema {
    const ID: u8 = 0x1F;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.offset)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let offset = r.u32()?;
        r.remaining().is_empty().then_some(Self { offset })
    }
}

/// Device -> Host page of serialized AOT model/field schema records.
///
/// Record layout inside the reassembled stream:
/// `[model_count: u16]`, followed by `model_count` records of:
/// `[slot: u32, name: str_u8, field_count: u16, (field_name: str_u8, kind: u8, writable: u8)*]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelSchemaPage<'a> {
    pub offset: u32,
    pub total: u32,
    pub eof: bool,
    pub data: &'a [u8],
}

impl ModelSchemaPage<'_> {
    pub const HEADER: usize = 3 + 4 + 4 + 1 + 2;
}

impl<'a> WireMessage<'a> for ModelSchemaPage<'a> {
    const ID: u8 = 0x93;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        let len = u16::try_from(self.data.len()).ok()?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.bool(self.eof)?;
        w.u16(len)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let offset = r.u32()?;
        let total = r.u32()?;
        let eof = r.bool()?;
        let len = usize::from(r.u16()?);
        let data = r.take(len)?;
        r.remaining().is_empty().then_some(Self {
            offset,
            total,
            eof,
            data,
        })
    }
}

// ---------------------------------------------------------------------------
// Tier 3: Persisted Crash / Panic Store (`0x20` / `0x21` / `0x94`)
// ---------------------------------------------------------------------------

/// Host -> Device request for one page of persisted crash/panic text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryCrash {
    pub offset: u32,
}

impl WireMessage<'_> for QueryCrash {
    const ID: u8 = 0x20;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.offset)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let offset = r.u32()?;
        r.remaining().is_empty().then_some(Self { offset })
    }
}

/// Host -> Device command to clear the persisted crash/panic record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearCrash;

impl WireMessage<'_> for ClearCrash {
    const ID: u8 = 0x21;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        r.remaining().is_empty().then_some(Self)
    }
}

/// Device -> Host paged persisted crash summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashPage<'a> {
    pub offset: u32,
    pub total: u32,
    pub crc32c: u32,
    pub data: &'a [u8],
}

impl CrashPage<'_> {
    pub const HEADER: usize = 3 + 4 + 4 + 4 + 2;
}

impl<'a> WireMessage<'a> for CrashPage<'a> {
    const ID: u8 = 0x94;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        let len = u16::try_from(self.data.len()).ok()?;
        w.u32(self.offset)?;
        w.u32(self.total)?;
        w.u32(self.crc32c)?;
        w.u16(len)?;
        w.bytes(self.data)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let offset = r.u32()?;
        let total = r.u32()?;
        let crc32c = r.u32()?;
        let len = usize::from(r.u16()?);
        let data = r.take(len)?;
        r.remaining().is_empty().then_some(Self {
            offset,
            total,
            crc32c,
            data,
        })
    }
}
