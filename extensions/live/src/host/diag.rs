//! Host-side Tier 1/2/3 diagnostic queries (`PerfSnapshot`, Perfetto trace,
//! log history, node detail, RLE/raw framebuffer readback, AOT model schemas,
//! and persisted crash reports).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use std::time::{Duration, Instant};

use super::client::{HostClient, HostError};
use crate::wire::{
    Ack, ClearCrash, CrashPage, FrameEncoding, FramebufferPage, LiveLink, Log, ModelSchemaPage,
    NodeDetail, PerfSnapshot, QueryCrash, QueryFramebuffer, QueryLogHistory, QueryModelSchema,
    QueryNode, QueryPerf, QueryTracePage, StatusCode, TracePage, TraceStart, TraceStop,
    WireColorFormat, WireMessage, WireReader, XrayRect, crc32c, decode_rle_pixels, wire_format_bpp,
};

/// Owned cache stats row returned by [`HostClient::query_perf`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedPerfCacheEntry {
    pub name: String,
    pub len: u32,
    pub max_size: u32,
    pub hits: u32,
    pub misses: u32,
}

/// Owned performance & cache snapshot returned by [`HostClient::query_perf`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnedPerfSnapshot {
    pub phase_mask: u8,
    pub phase_us: [u32; 6],
    pub stats_count: u16,
    pub avg_us: u32,
    pub min_us: u32,
    pub max_us: u32,
    pub p99_us: u32,
    pub jitter_us: u32,
    pub entity_count: u32,
    pub layout_nodes: u16,
    pub free_heap: u32,
    pub has_render_error: bool,
    pub caches: Vec<OwnedPerfCacheEntry>,
}

/// Owned per-entity inspection detail returned by [`HostClient::query_node`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedNodeDetail {
    pub entity_id: u32,
    pub parent_id: u32,
    pub kind: u8,
    pub named_id: String,
    pub rect: XrayRect,
    pub pad: [u8; 4],
    pub border_radius: u16,
    pub bg_rgba: [u8; 4],
    pub opacity: u8,
    pub flags: u16,
    pub scroll_x: i16,
    pub scroll_y: i16,
    pub text_snippet: String,
}

/// Decoded framebuffer capture returned by [`HostClient::query_framebuffer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedFramebuffer {
    pub width: u16,
    pub height: u16,
    pub color_format: WireColorFormat,
    /// Tightly-packed RGBA8888 physical pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
    /// Wire bytes transferred over the link (useful for reporting RLE compression ratio).
    pub wire_bytes: usize,
    pub encoding: FrameEncoding,
}

/// One field descriptor inside an AOT [`ModelSchemaEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSchemaField {
    pub name: String,
    pub kind: u8,
    pub writable: bool,
}

/// Self-describing AOT model schema returned by [`HostClient::query_model_schema`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSchemaEntry {
    pub slot: u32,
    pub name: String,
    pub fields: Vec<ModelSchemaField>,
}

/// One log record replayed by [`HostClient::query_log_history`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogHistoryEntry {
    pub level: u8,
    pub msg: String,
}

impl<L: LiveLink> HostClient<L> {
    /// Query live frame timings, rolling `FrameStats`, ECS counts, and cache hit rates.
    pub fn query_perf(
        &mut self,
        reset: bool,
        timeout: Duration,
    ) -> Result<OwnedPerfSnapshot, HostError<L::Error>> {
        let seq = self.send(&QueryPerf { reset })?;
        let deadline = Instant::now() + timeout;
        let mut result: Option<OwnedPerfSnapshot> = None;
        let mut rejected: Option<StatusCode> = None;
        loop {
            self.poll_filtered(|hdr| {
                if hdr.seq != seq {
                    return false;
                }
                let mut r = WireReader::new(hdr.body);
                if hdr.msg_id == PerfSnapshot::ID {
                    if let Some(m) = PerfSnapshot::decode_body(&mut r) {
                        let caches = m.caches[..usize::from(m.cache_count)]
                            .iter()
                            .map(|c| OwnedPerfCacheEntry {
                                name: c.name.to_string(),
                                len: c.len,
                                max_size: c.max_size,
                                hits: c.hits,
                                misses: c.misses,
                            })
                            .collect();
                        result = Some(OwnedPerfSnapshot {
                            phase_mask: m.phase_mask,
                            phase_us: m.phase_us,
                            stats_count: m.stats_count,
                            avg_us: m.avg_us,
                            min_us: m.min_us,
                            max_us: m.max_us,
                            p99_us: m.p99_us,
                            jitter_us: m.jitter_us,
                            entity_count: m.entity_count,
                            layout_nodes: m.layout_nodes,
                            free_heap: m.free_heap,
                            has_render_error: m.has_render_error,
                            caches,
                        });
                    }
                    return true;
                }
                if hdr.msg_id == Ack::ID
                    && let Some(ack) = Ack::decode_body(&mut r)
                    && ack.req_type == QueryPerf::ID
                {
                    rejected = Some(ack.status);
                    return true;
                }
                false
            })?;
            if let Some(snap) = result {
                return Ok(snap);
            }
            if let Some(status) = rejected {
                return Err(HostError::Rejected {
                    status,
                    msg: "QueryPerf rejected".to_string(),
                });
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout("waiting for PerfSnapshot".to_string()));
            }
            if !self.poll_sleep().is_zero() {
                std::thread::sleep(self.poll_sleep());
            }
        }
    }

    /// Start an on-demand bounded Perfetto trace capture on the device.
    pub fn trace_start(
        &mut self,
        budget_bytes: u32,
        cpu_time: bool,
        timeout: Duration,
    ) -> Result<(), HostError<L::Error>> {
        let seq = self.send(&TraceStart {
            budget_bytes,
            cpu_time,
        })?;
        let (status, _) = self.wait_ack(seq, TraceStart::ID, timeout)?;
        if status.is_ok() {
            Ok(())
        } else {
            Err(HostError::Rejected {
                status,
                msg: "TraceStart rejected".to_string(),
            })
        }
    }

    /// Stop an active trace capture and return the total buffered NDJSON byte length.
    pub fn trace_stop(&mut self, timeout: Duration) -> Result<u32, HostError<L::Error>> {
        let seq = self.send(&TraceStop)?;
        let (status, bytes) = self.wait_ack(seq, TraceStop::ID, timeout)?;
        if status.is_ok() {
            Ok(bytes)
        } else {
            Err(HostError::Rejected {
                status,
                msg: "TraceStop rejected".to_string(),
            })
        }
    }

    /// Download the complete frozen Perfetto / Chrome-trace NDJSON stream via [`QueryTracePage`].
    pub fn query_trace(&mut self, timeout: Duration) -> Result<Vec<u8>, HostError<L::Error>> {
        let mut out = Vec::new();
        let mut offset = 0u32;
        let mut expected_total: Option<u32> = None;
        let deadline = Instant::now() + timeout;
        loop {
            let seq = self.send(&QueryTracePage { offset })?;
            let mut page_data: Option<(u32, bool, Vec<u8>)> = None;
            let mut rejected: Option<StatusCode> = None;
            loop {
                self.poll_filtered(|hdr| {
                    if hdr.seq != seq {
                        return false;
                    }
                    let mut r = WireReader::new(hdr.body);
                    if hdr.msg_id == TracePage::ID {
                        if let Some(p) = TracePage::decode_body(&mut r)
                            && p.offset == offset
                        {
                            page_data = Some((p.total, p.eof, p.data.to_vec()));
                        }
                        return true;
                    }
                    if hdr.msg_id == Ack::ID
                        && let Some(ack) = Ack::decode_body(&mut r)
                        && ack.req_type == QueryTracePage::ID
                    {
                        rejected = Some(ack.status);
                        return true;
                    }
                    false
                })?;
                if let Some((total, eof, data)) = page_data {
                    if let Some(prev) = expected_total {
                        if total != prev {
                            return Err(HostError::Rejected {
                                status: StatusCode::OutOfOrder,
                                msg: format!(
                                    "trace length changed mid-transfer ({prev} -> {total})"
                                ),
                            });
                        }
                    } else {
                        if total > 4 * 1024 * 1024 {
                            return Err(HostError::Rejected {
                                status: StatusCode::TooLarge,
                                msg: "trace payload exceeds 4 MiB limit".to_string(),
                            });
                        }
                        out.reserve(total as usize);
                        expected_total = Some(total);
                    }
                    let n = data.len();
                    if n == 0 && offset < total {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!("empty TracePage at offset {offset} of {total}"),
                        });
                    }
                    out.extend_from_slice(&data);
                    offset = offset.saturating_add(n as u32);
                    if offset >= total {
                        if out.len() != total as usize {
                            return Err(HostError::Rejected {
                                status: StatusCode::Incomplete,
                                msg: format!(
                                    "trace incomplete: got {} of {total} bytes",
                                    out.len()
                                ),
                            });
                        }
                        return Ok(out);
                    }
                    if eof {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!("premature TracePage EOF at {offset} of {total} bytes"),
                        });
                    }
                    break;
                }
                if let Some(status) = rejected {
                    return Err(HostError::Rejected {
                        status,
                        msg: "QueryTracePage rejected".to_string(),
                    });
                }
                if Instant::now() >= deadline {
                    return Err(HostError::Timeout(format!(
                        "waiting for TracePage at offset {offset}"
                    )));
                }
                if !self.poll_sleep().is_zero() {
                    std::thread::sleep(self.poll_sleep());
                }
            }
        }
    }

    /// Replay retained pre-connect and recent runtime log records via [`QueryLogHistory`].
    pub fn query_log_history(
        &mut self,
        timeout: Duration,
    ) -> Result<Vec<LogHistoryEntry>, HostError<L::Error>> {
        let seq = self.send(&QueryLogHistory)?;
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        let mut done: Option<StatusCode> = None;
        loop {
            self.poll_filtered(|hdr| {
                let mut r = WireReader::new(hdr.body);
                if hdr.msg_id == Log::ID {
                    if let Some(log) = Log::decode_body(&mut r) {
                        out.push(LogHistoryEntry {
                            level: log.level,
                            msg: log.msg.to_string(),
                        });
                    }
                    return true;
                }
                if hdr.msg_id == Ack::ID
                    && hdr.seq == seq
                    && let Some(ack) = Ack::decode_body(&mut r)
                    && ack.req_type == QueryLogHistory::ID
                {
                    done = Some(ack.status);
                    return true;
                }
                false
            })?;
            if let Some(status) = done {
                return if status.is_ok() {
                    Ok(out)
                } else {
                    Err(HostError::Rejected {
                        status,
                        msg: "QueryLogHistory rejected".to_string(),
                    })
                };
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(
                    "waiting for QueryLogHistory Ack".to_string(),
                ));
            }
            if !self.poll_sleep().is_zero() {
                std::thread::sleep(self.poll_sleep());
            }
        }
    }

    /// Query rich style, layout, scroll, and text details for one ECS entity.
    pub fn query_node(
        &mut self,
        entity_id: u32,
        timeout: Duration,
    ) -> Result<OwnedNodeDetail, HostError<L::Error>> {
        let seq = self.send(&QueryNode { entity_id })?;
        let deadline = Instant::now() + timeout;
        let mut result: Option<OwnedNodeDetail> = None;
        let mut rejected: Option<StatusCode> = None;
        loop {
            self.poll_filtered(|hdr| {
                if hdr.seq != seq {
                    return false;
                }
                let mut r = WireReader::new(hdr.body);
                if hdr.msg_id == NodeDetail::ID {
                    if let Some(m) = NodeDetail::decode_body(&mut r) {
                        result = Some(OwnedNodeDetail {
                            entity_id: m.entity_id,
                            parent_id: m.parent_id,
                            kind: m.kind,
                            named_id: m.named_id.to_string(),
                            rect: m.rect,
                            pad: m.pad,
                            border_radius: m.border_radius,
                            bg_rgba: m.bg_rgba,
                            opacity: m.opacity,
                            flags: m.flags,
                            scroll_x: m.scroll_x,
                            scroll_y: m.scroll_y,
                            text_snippet: m.text_snippet.to_string(),
                        });
                    }
                    return true;
                }
                if hdr.msg_id == Ack::ID
                    && let Some(ack) = Ack::decode_body(&mut r)
                    && ack.req_type == QueryNode::ID
                {
                    rejected = Some(ack.status);
                    return true;
                }
                false
            })?;
            if let Some(detail) = result {
                return Ok(detail);
            }
            if let Some(status) = rejected {
                return Err(HostError::Rejected {
                    status,
                    msg: format!("QueryNode({entity_id}) rejected"),
                });
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(format!(
                    "waiting for NodeDetail({entity_id})"
                )));
            }
            if !self.poll_sleep().is_zero() {
                std::thread::sleep(self.poll_sleep());
            }
        }
    }

    /// Capture the device's live framebuffer via paged [`QueryFramebuffer`], validate CRC-32C,
    /// decode RLE if used, and unpack to tightly-packed RGBA8888.
    pub fn query_framebuffer(
        &mut self,
        encoding: FrameEncoding,
        timeout: Duration,
    ) -> Result<CapturedFramebuffer, HostError<L::Error>> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        struct FbMeta {
            width: u16,
            height: u16,
            color_format: WireColorFormat,
            encoding: FrameEncoding,
            total: u32,
            crc32c: u32,
        }
        let token = self.next_fb_token();
        let deadline = Instant::now() + timeout;
        let mut encoded = Vec::new();
        let mut offset = 0u32;
        let mut meta: Option<FbMeta> = None;

        loop {
            let seq = self.send(&QueryFramebuffer {
                token,
                offset,
                encoding,
            })?;
            let mut got_page: Option<(FbMeta, Vec<u8>)> = None;
            let mut rejected: Option<StatusCode> = None;
            loop {
                self.poll_filtered(|hdr| {
                    if hdr.seq != seq {
                        return false;
                    }
                    let mut r = WireReader::new(hdr.body);
                    if hdr.msg_id == FramebufferPage::ID {
                        if let Some(p) = FramebufferPage::decode_body(&mut r)
                            && p.token == token
                            && p.offset == offset
                        {
                            got_page = Some((
                                FbMeta {
                                    width: p.width,
                                    height: p.height,
                                    color_format: p.color_format,
                                    encoding: p.encoding,
                                    total: p.total,
                                    crc32c: p.crc32c,
                                },
                                p.data.to_vec(),
                            ));
                        }
                        return true;
                    }
                    if hdr.msg_id == Ack::ID
                        && let Some(ack) = Ack::decode_body(&mut r)
                        && ack.req_type == QueryFramebuffer::ID
                    {
                        rejected = Some(ack.status);
                        return true;
                    }
                    false
                })?;
                if let Some((page_meta, data)) = got_page {
                    if let Some(prev) = meta {
                        if page_meta != prev {
                            return Err(HostError::Rejected {
                                status: StatusCode::OutOfOrder,
                                msg: "framebuffer metadata changed mid-capture".to_string(),
                            });
                        }
                    } else {
                        if page_meta.total > 16 * 1024 * 1024 {
                            return Err(HostError::Rejected {
                                status: StatusCode::TooLarge,
                                msg: "framebuffer capture exceeds 16 MiB limit".to_string(),
                            });
                        }
                        encoded.reserve(page_meta.total as usize);
                        meta = Some(page_meta);
                    }
                    let n = data.len();
                    if n == 0 && offset < page_meta.total {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!(
                                "empty FramebufferPage at offset {offset} of {}",
                                page_meta.total
                            ),
                        });
                    }
                    encoded.extend_from_slice(&data);
                    offset = offset.saturating_add(n as u32);
                    break;
                }
                if let Some(status) = rejected {
                    return Err(HostError::Rejected {
                        status,
                        msg: "QueryFramebuffer rejected".to_string(),
                    });
                }
                if Instant::now() >= deadline {
                    return Err(HostError::Timeout(format!(
                        "waiting for FramebufferPage at offset {offset}"
                    )));
                }
                if !self.poll_sleep().is_zero() {
                    std::thread::sleep(self.poll_sleep());
                }
            }
            if let Some(m) = meta
                && offset >= m.total
            {
                break;
            }
        }

        let FbMeta {
            width,
            height,
            color_format,
            encoding: actual_enc,
            total,
            crc32c: expected_crc,
        } = meta.ok_or_else(|| HostError::Timeout("empty framebuffer capture".to_string()))?;
        if encoded.len() != total as usize {
            return Err(HostError::Rejected {
                status: StatusCode::Incomplete,
                msg: format!(
                    "framebuffer incomplete: got {} of {} bytes",
                    encoded.len(),
                    total
                ),
            });
        }
        let actual_crc = crc32c(&encoded);
        if actual_crc != expected_crc {
            return Err(HostError::Rejected {
                status: StatusCode::CrcMismatch,
                msg: format!(
                    "framebuffer CRC-32C mismatch (expected 0x{expected_crc:08x}, got 0x{actual_crc:08x})"
                ),
            });
        }

        let bpp = wire_format_bpp(color_format);
        let expected_raw = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| HostError::Rejected {
                status: StatusCode::TooLarge,
                msg: "framebuffer pixel dimensions overflow".to_string(),
            })?;
        let wire_bytes = encoded.len();
        let raw_pixels = match actual_enc {
            FrameEncoding::Raw => {
                if encoded.len() != expected_raw {
                    return Err(HostError::Rejected {
                        status: StatusCode::InvalidPayload,
                        msg: format!(
                            "raw framebuffer size mismatch: got {}, expected {expected_raw}",
                            encoded.len()
                        ),
                    });
                }
                encoded
            }
            FrameEncoding::Rle => {
                let mut decoded = vec![0u8; expected_raw];
                let written = decode_rle_pixels(&encoded, bpp, &mut decoded).ok_or_else(|| {
                    HostError::Rejected {
                        status: StatusCode::InvalidPayload,
                        msg: "malformed RLE framebuffer stream".to_string(),
                    }
                })?;
                if written != expected_raw {
                    return Err(HostError::Rejected {
                        status: StatusCode::InvalidPayload,
                        msg: format!("RLE decoded {written} bytes, expected {expected_raw}"),
                    });
                }
                decoded
            }
        };

        let rgba = unpack_wire_pixels_to_rgba(&raw_pixels, color_format);
        Ok(CapturedFramebuffer {
            width,
            height,
            color_format,
            rgba,
            wire_bytes,
            encoding: actual_enc,
        })
    }

    /// Query self-describing AOT model schemas (`QueryModelSchema` / `ModelSchemaPage`).
    pub fn query_model_schema(
        &mut self,
        timeout: Duration,
    ) -> Result<Vec<ModelSchemaEntry>, HostError<L::Error>> {
        let mut raw = Vec::new();
        let mut offset = 0u32;
        let mut expected_total: Option<u32> = None;
        let deadline = Instant::now() + timeout;
        loop {
            let seq = self.send(&QueryModelSchema { offset })?;
            let mut page_data: Option<(u32, bool, Vec<u8>)> = None;
            let mut rejected: Option<StatusCode> = None;
            loop {
                self.poll_filtered(|hdr| {
                    if hdr.seq != seq {
                        return false;
                    }
                    let mut r = WireReader::new(hdr.body);
                    if hdr.msg_id == ModelSchemaPage::ID {
                        if let Some(p) = ModelSchemaPage::decode_body(&mut r)
                            && p.offset == offset
                        {
                            page_data = Some((p.total, p.eof, p.data.to_vec()));
                        }
                        return true;
                    }
                    if hdr.msg_id == Ack::ID
                        && let Some(ack) = Ack::decode_body(&mut r)
                        && ack.req_type == QueryModelSchema::ID
                    {
                        rejected = Some(ack.status);
                        return true;
                    }
                    false
                })?;
                if let Some((total, eof, data)) = page_data {
                    if let Some(prev) = expected_total {
                        if total != prev {
                            return Err(HostError::Rejected {
                                status: StatusCode::OutOfOrder,
                                msg: format!("model schema length changed ({prev} -> {total})"),
                            });
                        }
                    } else {
                        expected_total = Some(total);
                    }
                    let n = data.len();
                    if n == 0 && offset < total {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!("empty ModelSchemaPage at offset {offset} of {total}"),
                        });
                    }
                    raw.extend_from_slice(&data);
                    offset = offset.saturating_add(n as u32);
                    if offset >= total {
                        return parse_model_schema(&raw).ok_or_else(|| HostError::Rejected {
                            status: StatusCode::InvalidPayload,
                            msg: "malformed ModelSchema payload".to_string(),
                        });
                    }
                    if eof {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!("premature ModelSchemaPage EOF at {offset} of {total}"),
                        });
                    }
                    break;
                }
                if let Some(status) = rejected {
                    return Err(HostError::Rejected {
                        status,
                        msg: "QueryModelSchema rejected".to_string(),
                    });
                }
                if Instant::now() >= deadline {
                    return Err(HostError::Timeout(
                        "waiting for ModelSchemaPage".to_string(),
                    ));
                }
                if !self.poll_sleep().is_zero() {
                    std::thread::sleep(self.poll_sleep());
                }
            }
        }
    }

    /// Query persisted crash/panic log text via [`QueryCrash`]. Returns `Ok(None)` when no crash is stored.
    pub fn query_crash(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<String>, HostError<L::Error>> {
        let mut raw = Vec::new();
        let mut offset = 0u32;
        let mut expected_total: Option<u32> = None;
        let deadline = Instant::now() + timeout;
        loop {
            let seq = self.send(&QueryCrash { offset })?;
            let mut got_page: Option<(u32, u32, Vec<u8>)> = None;
            let mut rejected: Option<StatusCode> = None;
            loop {
                self.poll_filtered(|hdr| {
                    if hdr.seq != seq {
                        return false;
                    }
                    let mut r = WireReader::new(hdr.body);
                    if hdr.msg_id == CrashPage::ID {
                        if let Some(p) = CrashPage::decode_body(&mut r)
                            && p.offset == offset
                        {
                            got_page = Some((p.total, p.crc32c, p.data.to_vec()));
                        }
                        return true;
                    }
                    if hdr.msg_id == Ack::ID
                        && let Some(ack) = Ack::decode_body(&mut r)
                        && ack.req_type == QueryCrash::ID
                    {
                        rejected = Some(ack.status);
                        return true;
                    }
                    false
                })?;
                if let Some((total, crc, data)) = got_page {
                    if let Some(prev) = expected_total {
                        if total != prev {
                            return Err(HostError::Rejected {
                                status: StatusCode::OutOfOrder,
                                msg: format!(
                                    "crash length changed mid-transfer ({prev} -> {total})"
                                ),
                            });
                        }
                    } else {
                        expected_total = Some(total);
                    }
                    if crc32c(&data) != crc {
                        return Err(HostError::Rejected {
                            status: StatusCode::CrcMismatch,
                            msg: "CrashPage CRC-32C mismatch".to_string(),
                        });
                    }
                    let n = data.len();
                    if n == 0 && offset < total {
                        return Err(HostError::Rejected {
                            status: StatusCode::Incomplete,
                            msg: format!("empty CrashPage at offset {offset} of {total}"),
                        });
                    }
                    raw.extend_from_slice(&data);
                    offset = offset.saturating_add(n as u32);
                    if offset >= total {
                        if raw.len() != total as usize {
                            return Err(HostError::Rejected {
                                status: StatusCode::Incomplete,
                                msg: format!(
                                    "crash report incomplete: got {} of {total}",
                                    raw.len()
                                ),
                            });
                        }
                        let text = String::from_utf8_lossy(&raw).into_owned();
                        return Ok(Some(text));
                    }
                    break;
                }
                if let Some(status) = rejected {
                    if status == StatusCode::NotFound {
                        return Ok(None);
                    }
                    return Err(HostError::Rejected {
                        status,
                        msg: "QueryCrash rejected".to_string(),
                    });
                }
                if Instant::now() >= deadline {
                    return Err(HostError::Timeout("waiting for CrashPage".to_string()));
                }
                if !self.poll_sleep().is_zero() {
                    std::thread::sleep(self.poll_sleep());
                }
            }
        }
    }

    /// Clear the persisted crash/panic record on the device via [`ClearCrash`].
    pub fn clear_crash(&mut self, timeout: Duration) -> Result<(), HostError<L::Error>> {
        let seq = self.send(&ClearCrash)?;
        let (status, _) = self.wait_ack(seq, ClearCrash::ID, timeout)?;
        if status.is_ok() {
            Ok(())
        } else {
            Err(HostError::Rejected {
                status,
                msg: "ClearCrash rejected".to_string(),
            })
        }
    }
}

fn parse_model_schema(bytes: &[u8]) -> Option<Vec<ModelSchemaEntry>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut r = WireReader::new(bytes);
    let model_count = usize::from(r.u16()?);
    let mut entries = Vec::with_capacity(model_count);
    for _ in 0..model_count {
        let slot = r.u32()?;
        let name = r.str_u8()?.to_string();
        let field_count = usize::from(r.u16()?);
        let mut fields = Vec::with_capacity(field_count);
        for _ in 0..field_count {
            let fname = r.str_u8()?.to_string();
            let kind = r.u8()?;
            let writable = r.bool()?;
            fields.push(ModelSchemaField {
                name: fname,
                kind,
                writable,
            });
        }
        entries.push(ModelSchemaEntry { slot, name, fields });
    }
    r.remaining().is_empty().then_some(entries)
}

/// Unpack tightly-packed pixels of any [`WireColorFormat`] into tightly-packed RGBA8888.
pub fn unpack_wire_pixels_to_rgba(raw: &[u8], fmt: WireColorFormat) -> Vec<u8> {
    match fmt {
        WireColorFormat::Rgba8888 => raw.to_vec(),
        WireColorFormat::Bgra8888 => {
            let mut out = Vec::with_capacity(raw.len());
            for px in raw.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            out
        }
        WireColorFormat::Rgb888 => {
            let mut out = Vec::with_capacity((raw.len() / 3) * 4);
            for px in raw.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        WireColorFormat::Rgb565 | WireColorFormat::Rgb565Swapped => {
            let swapped = fmt == WireColorFormat::Rgb565Swapped;
            let mut out = Vec::with_capacity((raw.len() / 2) * 4);
            for px in raw.chunks_exact(2) {
                let v = if swapped {
                    u16::from_be_bytes([px[0], px[1]])
                } else {
                    u16::from_le_bytes([px[0], px[1]])
                };
                let r5 = ((v >> 11) & 0x1F) as u8;
                let g6 = ((v >> 5) & 0x3F) as u8;
                let b5 = (v & 0x1F) as u8;
                let r = (r5 << 3) | (r5 >> 2);
                let g = (g6 << 2) | (g6 >> 4);
                let b = (b5 << 3) | (b5 >> 2);
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
    }
}
