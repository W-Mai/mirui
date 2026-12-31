//! Runtime diagnostics service (Tiers 1, 2, and 3) with zero `mirvm` dependency.

mod framebuffer;
mod node;
mod trace;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::app::{App, RendererFactory};
use mirui::core::cache::{CacheRegistry, MaxSize};
use mirui::ecs::{Entity, FramePhase, FrameStats, FrameTimings};
use mirui::render::texture::Texture;
use mirui::surface::Surface;
use mirui::ui::ComputedRect;

use self::framebuffer::FramebufferService;
use self::node::inspect_node;
use self::trace::TraceService;
use super::LiveLimits;
use super::channel::DeviceTx;
use crate::wire::{
    ClearCrash, CrashPage, FrameHeader, LiveLink, MAX_PERF_CACHES, PerfCacheEntry, PerfSnapshot,
    QueryCrash, QueryFramebuffer, QueryNode, QueryPerf, QueryTracePage, StatusCode, TraceStart,
    TraceStop, WireMessage, WireReader, crc32c, encode_message,
};

/// Non-volatile or RTC-RAM persisted panic/crash summary store for `mirui-live`.
pub trait CrashStore: 'static {
    /// Returns `true` if a persisted crash/panic report is present.
    fn has_crash(&self) -> bool;
    /// Read crash UTF-8 bytes starting at `offset` into `out`, returning `(written, total_len)`.
    fn read_crash(&self, offset: u32, out: &mut [u8]) -> Result<(usize, u32), StatusCode>;
    /// Clear the persisted crash record.
    fn clear_crash(&mut self) -> Result<(), StatusCode>;
}

pub(crate) struct DiagService {
    trace: TraceService,
    fb: FramebufferService,
    crash_store: Option<Box<dyn CrashStore>>,
    screenshot_override: Option<bool>,
    fb_hook_seen: bool,
    node_text_scratch: String,
    node_walk_scratch: Vec<Entity>,
}

impl DiagService {
    pub(crate) fn new() -> Self {
        Self {
            trace: TraceService::new(),
            fb: FramebufferService::new(),
            crash_store: None,
            screenshot_override: None,
            fb_hook_seen: false,
            node_text_scratch: String::with_capacity(crate::wire::MAX_NODE_TEXT_BYTES),
            node_walk_scratch: Vec::with_capacity(32),
        }
    }

    pub(crate) fn set_crash_store(&mut self, store: impl CrashStore) {
        self.crash_store = Some(Box::new(store));
    }

    pub(crate) fn has_crash_store(&self) -> bool {
        self.crash_store.is_some()
    }

    pub(crate) fn set_screenshot_enabled(&mut self, enabled: bool) {
        self.screenshot_override = Some(enabled);
    }

    pub(crate) fn note_fb_hook_available(&mut self) {
        self.fb_hook_seen = true;
    }

    pub(crate) fn screenshot_enabled(&self) -> bool {
        self.screenshot_override.unwrap_or(self.fb_hook_seen)
    }

    pub(crate) fn is_screenshot_active(&self, now_ms: u64) -> bool {
        self.fb.is_capture_active(now_ms)
    }

    pub(crate) fn reset_session(&mut self) {
        self.trace.reset();
        self.fb.reset();
    }

    pub(crate) fn handle_framebuffer<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        fb_tex: Option<&Texture<'_>>,
        now_ms: u64,
    ) {
        let mut r = WireReader::new(hdr.body);
        let Some(query) = QueryFramebuffer::decode_body(&mut r) else {
            tx.ack(hdr.seq, QueryFramebuffer::ID, StatusCode::InvalidPayload, 0);
            return;
        };
        if !self.screenshot_enabled() {
            tx.ack(hdr.seq, QueryFramebuffer::ID, StatusCode::Unsupported, 0);
            return;
        }
        if let Some(tex) = fb_tex {
            self.fb.reply_from_texture(tx, hdr.seq, query, tex, now_ms);
        } else {
            tx.ack(hdr.seq, QueryFramebuffer::ID, StatusCode::Unsupported, 0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        limits: &LiveLimits,
        free_heap: u32,
        has_render_error: bool,
    ) -> bool {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            QueryPerf::ID => {
                let Some(msg) = QueryPerf::decode_body(&mut r) else {
                    tx.ack(hdr.seq, QueryPerf::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                // Ensure timing capture remains active (also enabled on attach).
                app.request_timings(true);
                let mut snap = collect_perf_snapshot(app, free_heap, has_render_error);
                let res = tx.send_encoded(|buf| {
                    // Trim cache entries dynamically so `PerfSnapshot` always fits within
                    // the negotiated `page_limit` (never silently dropped).
                    loop {
                        if let Some(n) = encode_message(hdr.seq, &snap, buf) {
                            return Ok(n);
                        }
                        if snap.cache_count == 0 {
                            return Err(StatusCode::TooLarge);
                        }
                        snap.cache_count -= 1;
                    }
                });
                if let Err(status) = res {
                    tx.ack(hdr.seq, QueryPerf::ID, status, 0);
                }
                if msg.reset
                    && let Some(stats) = app.world.resource_mut::<FrameStats>()
                {
                    stats.clear();
                }
                true
            }
            TraceStart::ID => {
                let status = match TraceStart::decode_body(&mut r) {
                    Some(msg) => self.trace.start(msg, limits.max_trace_budget),
                    None => StatusCode::InvalidPayload,
                };
                tx.ack(hdr.seq, TraceStart::ID, status, 0);
                true
            }
            TraceStop::ID => {
                if TraceStop::decode_body(&mut r).is_some() {
                    self.trace.handle_stop(tx, hdr.seq);
                } else {
                    tx.ack(hdr.seq, TraceStop::ID, StatusCode::InvalidPayload, 0);
                }
                true
            }
            QueryTracePage::ID => {
                match QueryTracePage::decode_body(&mut r) {
                    Some(query) => self.trace.send_page(tx, hdr.seq, query),
                    None => tx.ack(hdr.seq, QueryTracePage::ID, StatusCode::InvalidPayload, 0),
                }
                true
            }
            QueryNode::ID => {
                let Some(query) = QueryNode::decode_body(&mut r) else {
                    tx.ack(hdr.seq, QueryNode::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                if let Some(mut detail) = inspect_node(
                    app,
                    query.entity_id,
                    &mut self.node_text_scratch,
                    &mut self.node_walk_scratch,
                ) {
                    let res = tx.send_encoded(|buf| {
                        // Trim text snippet (and named_id if extreme) on UTF-8 char boundaries
                        // so `NodeDetail` always respects negotiated `page_limit`.
                        loop {
                            if let Some(n) = encode_message(hdr.seq, &detail, buf) {
                                return Ok(n);
                            }
                            if !detail.text_snippet.is_empty() {
                                let next_len = detail.text_snippet.len() / 2;
                                detail.text_snippet =
                                    crate::device::logs::prefix(detail.text_snippet, next_len);
                            } else if !detail.named_id.is_empty() {
                                let next_len = detail.named_id.len() / 2;
                                detail.named_id =
                                    crate::device::logs::prefix(detail.named_id, next_len);
                            } else {
                                return Err(StatusCode::TooLarge);
                            }
                        }
                    });
                    if let Err(status) = res {
                        tx.ack(hdr.seq, QueryNode::ID, status, query.entity_id);
                    }
                } else {
                    tx.ack(
                        hdr.seq,
                        QueryNode::ID,
                        StatusCode::NotFound,
                        query.entity_id,
                    );
                }
                true
            }
            QueryCrash::ID => {
                let Some(query) = QueryCrash::decode_body(&mut r) else {
                    tx.ack(hdr.seq, QueryCrash::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                let Some(store) = self.crash_store.as_ref() else {
                    tx.ack(hdr.seq, QueryCrash::ID, StatusCode::Unsupported, 0);
                    return true;
                };
                if !store.has_crash() {
                    tx.ack(hdr.seq, QueryCrash::ID, StatusCode::NotFound, 0);
                    return true;
                }
                let mut page_buf = [0u8; 256];
                let res = tx.send_encoded(|buf| {
                    let max_data = buf
                        .len()
                        .saturating_sub(CrashPage::HEADER)
                        .min(page_buf.len());
                    let (written, total) =
                        store.read_crash(query.offset, &mut page_buf[..max_data])?;
                    // Compute CRC-32C over this page's bytes (or full record when single page).
                    let checksum = crc32c(&page_buf[..written]);
                    let page = CrashPage {
                        offset: query.offset,
                        total,
                        crc32c: checksum,
                        data: &page_buf[..written],
                    };
                    encode_message(hdr.seq, &page, buf).ok_or(StatusCode::TooLarge)
                });
                if let Err(status) = res {
                    tx.ack(hdr.seq, QueryCrash::ID, status, 0);
                }
                true
            }
            ClearCrash::ID => {
                if ClearCrash::decode_body(&mut r).is_none() {
                    tx.ack(hdr.seq, ClearCrash::ID, StatusCode::InvalidPayload, 0);
                    return true;
                }
                let status = match self.crash_store.as_mut() {
                    Some(store) => match store.clear_crash() {
                        Ok(()) => StatusCode::Ok,
                        Err(e) => e,
                    },
                    None => StatusCode::Unsupported,
                };
                tx.ack(hdr.seq, ClearCrash::ID, status, 0);
                true
            }
            _ => false,
        }
    }
}

fn ns_to_us_u32(ns: u64) -> u32 {
    u32::try_from(ns / 1_000).unwrap_or(u32::MAX)
}

fn collect_perf_snapshot<B: Surface, F: RendererFactory<B>>(
    app: &App<B, F>,
    free_heap: u32,
    has_render_error: bool,
) -> PerfSnapshot<'_> {
    let mut snap = PerfSnapshot {
        free_heap,
        has_render_error,
        ..PerfSnapshot::default()
    };

    let layout_nodes = app
        .world
        .component_entities(core::any::TypeId::of::<ComputedRect>())
        .len();
    snap.layout_nodes = u16::try_from(layout_nodes).unwrap_or(u16::MAX);
    snap.entity_count = u32::try_from(app.world.live_entity_count()).unwrap_or(u32::MAX);

    let mut current_op_phases = None;
    if let Some(timings) = app.world.resource::<FrameTimings>() {
        current_op_phases = Some((timings.operation(), timings.phases()));
        const PHASES: [FramePhase; 6] = [
            FramePhase::Input,
            FramePhase::Systems,
            FramePhase::Layout,
            FramePhase::Render,
            FramePhase::Flush,
            FramePhase::SeedPrev,
        ];
        for (i, phase) in PHASES.iter().enumerate() {
            if let Some(ns) = timings.phase_ns(*phase) {
                snap.phase_mask |= 1 << i;
                snap.phase_us[i] = ns_to_us_u32(ns);
            }
        }
    }
    if let Some(stats) = app.world.resource::<FrameStats>()
        && let Some(summary) = current_op_phases
            .and_then(|(op, phases)| stats.summary(op, phases))
            .or_else(|| stats.latest_summary())
    {
        snap.stats_count = u16::try_from(summary.count).unwrap_or(u16::MAX);
        snap.avg_us = ns_to_us_u32(summary.avg_ns);
        snap.min_us = ns_to_us_u32(summary.min_ns);
        snap.max_us = ns_to_us_u32(summary.max_ns);
        snap.p99_us = ns_to_us_u32(summary.p99_ns);
        snap.jitter_us = ns_to_us_u32(summary.jitter_ns());
    }

    if let Some(registry) = app.world.resource::<CacheRegistry>() {
        let mut count = 0usize;
        for entry in registry.snapshots().iter().take(MAX_PERF_CACHES) {
            let max_size = match entry.max_size {
                MaxSize::Count(n) | MaxSize::Bytes(n) => u32::try_from(n).unwrap_or(u32::MAX),
                MaxSize::Unbound | MaxSize::Disabled => 0,
            };
            snap.caches[count] = PerfCacheEntry {
                name: entry.name,
                len: u32::try_from(entry.len).unwrap_or(u32::MAX),
                max_size,
                hits: u32::try_from(entry.stats.hit_count).unwrap_or(u32::MAX),
                misses: u32::try_from(entry.stats.miss_count).unwrap_or(u32::MAX),
            };
            count += 1;
        }
        snap.cache_count = count as u8;
    }

    snap
}
